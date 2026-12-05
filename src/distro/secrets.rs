/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! `--secret NAME[=SOURCE]`: per-session secret files in the guest.
//!
//! A secret is read on the host (from cm's environment, a file or FIFO,
//! or the login Keychain), then streamed over a `container exec -i`
//! **stdin** into a `0600` file in a private `0700` directory on the
//! guest's `/dev/shm` tmpfs. The session command gets only the *path*
//! (`NAME_FILE=…`) in its environment, and the guest-side
//! `init --with-secrets` wrapper removes the directory when the command
//! exits. The value never rides any argv or environment (host or
//! guest), never touches host disk, and never lands on the guest's
//! rootfs — so `export` can't capture it. See `docs/design/security.md`
//! (T14).
//!
//! A distro can also **define** secrets (`create`/`set --secret
//! NAME=SOURCE`): the journal stores the *reference*, never a value.
//! A definition is delivered only when a session asks for it by name
//! (`run --secret NAME`), or — opted in per definition — on every
//! session (`auto`) or on Terminal-profile launches (`terminal`).
//! Definitions live only in the `uchg`-locked journal (T6): never in
//! container labels, export archives, or what `adopt` reconstructs, so
//! nothing a guest or an archive controls can plant a reference.

use std::ffi::{CString, OsStr};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::distro::spec::INIT_DIR;
use crate::runtime::{ContainerRuntime, ExecRequest};

/// Largest secret accepted — the guest's `/dev/shm` is a 64 MiB tmpfs,
/// and anything bigger than this is not a credential.
pub const MAX_SECRET_BYTES: u64 = 1024 * 1024;

/// Longest accepted secret name.
const MAX_NAME_LEN: usize = 64;

/// The guest directory prefix `init --secrets-new` creates under.
pub const GUEST_SECRETS_PREFIX: &str = "/dev/shm/container-distro-secrets.";

/// Where a secret's value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretSource {
    /// A variable in this process's environment.
    Env(String),
    /// A host file — FIFOs and `<(…)` work, so nothing need touch disk.
    File(PathBuf),
    /// A generic password in the login Keychain, by service name.
    Keychain(String),
}

/// One parsed `--secret NAME[=SOURCE]` argument (no value yet). In the
/// journal it is stored in its `NAME=SOURCE` text form and re-parsed
/// (re-validated) on read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SecretSpec {
    pub name: String,
    pub source: SecretSource,
}

impl fmt::Display for SecretSpec {
    /// The `NAME=SOURCE` form — a reference, never a value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.source {
            SecretSource::Env(v) => write!(f, "{}=env:{v}", self.name),
            SecretSource::File(p) => write!(f, "{}=file:{}", self.name, p.display()),
            SecretSource::Keychain(s) => write!(f, "{}=keychain:{s}", self.name),
        }
    }
}

impl TryFrom<String> for SecretSpec {
    type Error = anyhow::Error;
    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<SecretSpec> for String {
    fn from(s: SecretSpec) -> String {
        s.to_string()
    }
}

/// A distro's stored secret definition and when it is delivered
/// without being asked for by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretDef {
    pub secret: SecretSpec,
    /// Delivered to every session.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// Delivered to Terminal-profile launches.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

impl fmt::Display for SecretDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.secret)?;
        match (self.auto, self.terminal) {
            (true, true) => write!(f, " [auto, terminal]"),
            (true, false) => write!(f, " [auto]"),
            (false, true) => write!(f, " [terminal]"),
            (false, false) => Ok(()),
        }
    }
}

/// Edits to a distro's secret definitions — what `create`'s and `set`'s
/// secret flags ask for. Definitions arrive already normalized for
/// storage ([`parse_definition`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretEdits {
    /// Define, or redefine the source of (keeping its delivery flags).
    pub define: Vec<SecretSpec>,
    /// Remove a definition (and its delivery flags).
    pub remove: Vec<String>,
    pub auto_on: Vec<String>,
    pub auto_off: Vec<String>,
    pub terminal_on: Vec<String>,
    pub terminal_off: Vec<String>,
}

impl SecretEdits {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Apply to `defs`: removals, then definitions, then flags. Naming
    /// an undefined secret in a removal or a flag is an error — a typo
    /// should not silently do nothing.
    pub fn apply(&self, defs: &mut Vec<SecretDef>) -> Result<()> {
        for n in &self.remove {
            let before = defs.len();
            defs.retain(|d| &d.secret.name != n);
            if defs.len() == before {
                bail!("no secret `{n}` is defined");
            }
        }
        for s in &self.define {
            match defs.iter_mut().find(|d| d.secret.name == s.name) {
                Some(d) => d.secret = s.clone(),
                None => defs.push(SecretDef {
                    secret: s.clone(),
                    auto: false,
                    terminal: false,
                }),
            }
        }
        let mut flag = |names: &[String], on: bool, auto: bool| -> Result<()> {
            for n in names {
                let Some(d) = defs.iter_mut().find(|d| &d.secret.name == n) else {
                    bail!("no secret `{n}` is defined (define it with --secret {n}=SOURCE)");
                };
                if auto {
                    d.auto = on;
                } else {
                    d.terminal = on;
                }
            }
            Ok(())
        };
        flag(&self.auto_on, true, true)?;
        flag(&self.auto_off, false, true)?;
        flag(&self.terminal_on, true, false)?;
        flag(&self.terminal_off, false, false)?;
        Ok(())
    }
}

/// Parse a stored definition (`NAME=SOURCE` — a source is required:
/// a bare `NAME` would mean "whatever `$NAME` is in the shell that
/// runs the session", which is what a session's own `--secret NAME`
/// already does) and normalize it for storage: a `file:` path is
/// resolved to its canonical absolute form *now*, while you are the
/// one naming it, and must be a regular file — at run time it is read
/// without following symlinks, so a later swap can't redirect it.
pub fn parse_definition(arg: &str) -> Result<SecretSpec> {
    if !arg.contains('=') {
        bail!(
            "--secret {}: a definition needs a source (NAME=env:VAR, NAME=file:PATH, or \
             NAME=keychain:SERVICE)",
            printable_name(arg)
        );
    }
    let mut spec: SecretSpec = arg.parse()?;
    if let SecretSource::File(p) = &spec.source {
        let canonical = std::fs::canonicalize(p)
            .with_context(|| format!("--secret {}: cannot resolve {}", spec.name, p.display()))?;
        if !std::fs::metadata(&canonical).is_ok_and(|m| m.is_file()) {
            bail!(
                "--secret {}: a stored file source must be a regular file (use a per-session \
                 --secret for FIFOs and <(…))",
                spec.name
            );
        }
        if canonical.to_str().is_none() {
            bail!("--secret {}: the path is not valid UTF-8", spec.name);
        }
        spec.source = SecretSource::File(canonical);
    }
    Ok(spec)
}

/// Parse a batch of definitions, rejecting repeated names.
pub fn parse_definitions(args: &[String]) -> Result<Vec<SecretSpec>> {
    let specs = args
        .iter()
        .map(|a| parse_definition(a))
        .collect::<Result<Vec<_>>>()?;
    check_unique(&specs)?;
    Ok(specs)
}

impl SecretEdits {
    /// The definitions and turn-on flags `--secret`, `--auto-secret`,
    /// and `--terminal-secret` describe. A flag's argument is either a
    /// bare `NAME` (an existing definition, or one made in the same
    /// command) or a `NAME=SOURCE` shorthand that defines it too. One
    /// name given two different sources is an error; repeating the
    /// same definition is not.
    pub fn from_flags(secret: &[String], auto: &[String], terminal: &[String]) -> Result<Self> {
        let mut define = parse_definitions(secret)?;
        let mut flagged = |args: &[String]| -> Result<Vec<String>> {
            let mut names = Vec::new();
            for a in args {
                if a.contains('=') {
                    let s = parse_definition(a)?;
                    match define.iter().find(|d| d.name == s.name) {
                        Some(d) if *d != s => {
                            bail!("secret {} is given two different sources", s.name)
                        }
                        Some(_) => {}
                        None => define.push(s.clone()),
                    }
                    names.push(s.name);
                } else {
                    check_name(a).with_context(|| format!("--secret {}", printable_name(a)))?;
                    names.push(a.clone());
                }
            }
            Ok(names)
        };
        let auto_on = flagged(auto)?;
        let terminal_on = flagged(terminal)?;
        Ok(Self {
            define,
            auto_on,
            terminal_on,
            ..Self::default()
        })
    }
}

/// What a session asked for with `--secret`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRequest {
    /// Bare `NAME`: the distro's definition of `NAME` if it has one,
    /// else `$NAME` from the caller's environment.
    Named(String),
    /// `NAME=SOURCE`: exactly this source, ignoring any definition.
    Explicit(SecretSpec),
}

impl SecretRequest {
    fn name(&self) -> &str {
        match self {
            Self::Named(n) => n,
            Self::Explicit(s) => &s.name,
        }
    }
}

/// One secret to deliver, and how to treat a failure to read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub spec: SecretSpec,
    /// From the journal: a `file:` source is read without following
    /// symlinks.
    pub stored: bool,
    /// Asked for by name this session: failing to read it fails the
    /// run. Otherwise (an `auto`/`terminal` delivery) it warns and is
    /// skipped, so a missing Keychain item doesn't stop a shell from
    /// opening.
    pub required: bool,
}

/// Decide what a session delivers: everything it asked for, plus the
/// `auto` definitions (and, for a Terminal-profile launch, the
/// `terminal` ones) it didn't already name — unless `no_auto`.
#[must_use]
pub fn plan(
    requests: &[SecretRequest],
    defs: &[SecretDef],
    profile_launch: bool,
    no_auto: bool,
) -> Vec<Planned> {
    let mut out: Vec<Planned> = requests
        .iter()
        .map(|r| match r {
            SecretRequest::Named(n) => match defs.iter().find(|d| &d.secret.name == n) {
                Some(d) => Planned {
                    spec: d.secret.clone(),
                    stored: true,
                    required: true,
                },
                None => Planned {
                    spec: SecretSpec {
                        name: n.clone(),
                        source: SecretSource::Env(n.clone()),
                    },
                    stored: false,
                    required: true,
                },
            },
            SecretRequest::Explicit(s) => Planned {
                spec: s.clone(),
                stored: false,
                required: true,
            },
        })
        .collect();
    if !no_auto {
        for d in defs {
            let wanted = d.auto || (profile_launch && d.terminal);
            if wanted && !requests.iter().any(|r| r.name() == d.secret.name) {
                out.push(Planned {
                    spec: d.secret.clone(),
                    stored: true,
                    required: false,
                });
            }
        }
    }
    out
}

/// Read every planned secret: a required one that fails aborts, an
/// optional one warns (naming it and its reference, never a value) and
/// is skipped.
pub fn resolve_planned(planned: &[Planned], prog: &str) -> Result<Vec<Secret>> {
    let mut out = Vec::new();
    for p in planned {
        match p.spec.resolve_with(p.stored) {
            Ok(s) => out.push(s),
            Err(e) if p.required => return Err(e),
            Err(e) => eprintln!("{prog}: warning: secret not delivered: {e:#}"),
        }
    }
    Ok(out)
}

impl FromStr for SecretSpec {
    type Err = anyhow::Error;

    /// `NAME` (from `$NAME`), `NAME=env:VAR`, `NAME=file:PATH`, or
    /// `NAME=keychain:SERVICE`. Anything else is rejected **without
    /// echoing** what followed `=` — it may be a literal secret.
    fn from_str(s: &str) -> Result<Self> {
        let (name, source) = match s.split_once('=') {
            None => (s, SecretSource::Env(s.to_string())),
            Some((name, rest)) => {
                let source = if let Some(v) = rest.strip_prefix("env:") {
                    check_name(v).with_context(|| format!("--secret {name}=env:"))?;
                    SecretSource::Env(v.to_string())
                } else if let Some(p) = rest.strip_prefix("file:") {
                    if p.is_empty() {
                        bail!("--secret {name}=file: needs a path");
                    }
                    SecretSource::File(PathBuf::from(p))
                } else if let Some(svc) = rest.strip_prefix("keychain:") {
                    if svc.is_empty() {
                        bail!("--secret {name}=keychain: needs a service name");
                    }
                    SecretSource::Keychain(svc.to_string())
                } else {
                    bail!(
                        "--secret {}: unknown source; use NAME, NAME=env:VAR, NAME=file:PATH, or \
                         NAME=keychain:SERVICE (a literal value would be visible on the command line)",
                        printable_name(name)
                    );
                };
                (name, source)
            }
        };
        check_name(name).with_context(|| format!("--secret {}", printable_name(name)))?;
        Ok(Self {
            name: name.to_string(),
            source,
        })
    }
}

/// A name for an error message: shown only if it is a valid name, so a
/// mistyped `--secret ghp_…` (no `=`) is never echoed back verbatim.
fn printable_name(name: &str) -> &str {
    if check_name(name).is_ok() && !crate::container::looks_secret("X", name) {
        name
    } else {
        "<name>"
    }
}

/// Secret names are environment-variable names: `NAME_FILE` must be a
/// valid variable and `NAME` a safe guest file name.
fn check_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let ok = name.len() <= MAX_NAME_LEN
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        bail!("secret names must match [A-Za-z_][A-Za-z0-9_]* (at most {MAX_NAME_LEN} characters)");
    }
    Ok(())
}

/// Parse a session's `--secret` arguments. Clap takes them as plain
/// strings so a rejected argument is never echoed back (clap's own
/// "invalid value" message quotes it, and it may be a pasted secret).
pub fn parse_requests(args: &[String]) -> Result<Vec<SecretRequest>> {
    let requests = args
        .iter()
        .map(|a| -> Result<SecretRequest> {
            let spec: SecretSpec = a.parse()?;
            Ok(if a.contains('=') {
                SecretRequest::Explicit(spec)
            } else {
                SecretRequest::Named(spec.name)
            })
        })
        .collect::<Result<Vec<_>>>()?;
    for (i, r) in requests.iter().enumerate() {
        if requests[..i].iter().any(|q| q.name() == r.name()) {
            bail!("--secret {} given more than once", r.name());
        }
    }
    Ok(requests)
}

/// Reject repeated names — two values for one file is a mistake.
pub fn check_unique(specs: &[SecretSpec]) -> Result<()> {
    for (i, s) in specs.iter().enumerate() {
        if specs[..i].iter().any(|t| t.name == s.name) {
            bail!("--secret {} given more than once", s.name);
        }
    }
    Ok(())
}

/// A resolved secret. The value is wiped from memory on drop and never
/// printed — `Debug` redacts it.
#[derive(Clone)]
pub struct Secret {
    pub name: String,
    value: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secret")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .finish()
    }
}

impl SecretSpec {
    /// Read the value from its source.
    pub fn resolve(&self) -> Result<Secret> {
        self.resolve_with(false)
    }

    /// Read the value; a `stored` file source is read without following
    /// symlinks (see [`read_nofollow`]).
    fn resolve_with(&self, stored: bool) -> Result<Secret> {
        let value = match &self.source {
            SecretSource::File(path) if stored => read_nofollow(path)
                .with_context(|| format!("--secret {}: {}", self.name, path.display()))?,
            SecretSource::Env(var) => {
                let Some(v) = std::env::var_os(var) else {
                    bail!("--secret {}: ${var} is not set", self.name);
                };
                Zeroizing::new(v.as_bytes().to_vec())
            }
            SecretSource::File(path) => {
                let f = File::open(path).with_context(|| {
                    format!("--secret {}: cannot open {}", self.name, path.display())
                })?;
                read_bounded(f).with_context(|| format!("--secret {}", self.name))?
            }
            SecretSource::Keychain(service) => keychain(service)
                .with_context(|| format!("--secret {}: Keychain item `{service}`", self.name))?,
        };
        Ok(Secret {
            name: self.name.clone(),
            value,
        })
    }
}

/// Read a stored `file:` source, opening each path component with
/// `O_NOFOLLOW` relative to the last: the canonical path recorded at
/// definition time can't be redirected by a symlink planted later —
/// say, by a guest with write access to a shared directory on the way
/// — to some other host file. The leaf must still be a regular file.
fn read_nofollow(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    if !path.is_absolute() {
        bail!("a stored file source must be an absolute path");
    }
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            Component::RootDir => {}
            Component::Normal(n) => parts.push(n),
            _ => bail!("a stored file source must be a canonical path"),
        }
    }
    let Some((leaf, dirs)) = parts.split_last() else {
        bail!("a stored file source must name a file");
    };
    let loop_hint = |e: io::Error| -> anyhow::Error {
        if e.raw_os_error() == Some(libc::ELOOP) {
            anyhow::anyhow!(
                "a symlink is now in the path (stored file sources are never followed through \
                 symlinks; redefine it with `set --secret`)"
            )
        } else {
            e.into()
        }
    };
    let mut dir = openat_nofollow(None, OsStr::new("/"), libc::O_DIRECTORY).map_err(loop_hint)?;
    for d in dirs {
        dir = openat_nofollow(Some(&dir), d, libc::O_DIRECTORY).map_err(|e| {
            if e.raw_os_error() == Some(libc::ENOTDIR) {
                loop_hint(io::Error::from_raw_os_error(libc::ELOOP))
            } else {
                loop_hint(e)
            }
        })?;
    }
    let fd = openat_nofollow(Some(&dir), leaf, libc::O_NONBLOCK).map_err(loop_hint)?;
    let file = File::from(fd);
    if !file.metadata()?.is_file() {
        bail!("not a regular file");
    }
    read_bounded(file)
}

/// `openat(dir, name, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | extra)`.
fn openat_nofollow(dir: Option<&OwnedFd>, name: &OsStr, extra: libc::c_int) -> io::Result<OwnedFd> {
    let c =
        CString::new(name.as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let dirfd = dir.map_or(libc::AT_FDCWD, AsRawFd::as_raw_fd);
    // SAFETY: `c` is a valid NUL-terminated string and `dirfd` is either
    // AT_FDCWD or an fd we own for the duration of the call.
    let fd = unsafe {
        libc::openat(
            dirfd,
            c.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | extra,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was just returned by openat and is owned by nobody else.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Read at most [`MAX_SECRET_BYTES`], failing (not truncating) beyond.
fn read_bounded(r: impl Read) -> Result<Zeroizing<Vec<u8>>> {
    let mut buf = Zeroizing::new(Vec::new());
    r.take(MAX_SECRET_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_SECRET_BYTES {
        bail!("value is larger than {MAX_SECRET_BYTES} bytes");
    }
    Ok(buf)
}

/// `security find-generic-password -s SERVICE -w`: only the service
/// name is on argv; the password comes back over a pipe. Using the
/// system tool (rather than linking Security.framework) keeps the item's
/// "always allow" ACL stable across container-distro upgrades.
fn keychain(service: &str) -> Result<Zeroizing<Vec<u8>>> {
    let mut child = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", service, "-w"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to run security(1)")?;
    let mut value = match child.stdout.take() {
        Some(out) => read_bounded(out)?,
        None => bail!("security(1) produced no output"),
    };
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "not found or access denied ({})",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    // `-w` terminates the password with one newline.
    if value.last() == Some(&b'\n') {
        value.pop();
    }
    Ok(value)
}

/// Why `init --secrets-new` failed, for the user. An init without the
/// mode prints its usage line: that's a distro still running assets
/// from before an upgrade. Anything else is the guest's own reason
/// (`/dev/shm is not a tmpfs`, `mktemp` missing), shown as one line of
/// printable ASCII — guest output is guest-controlled, so no terminal
/// escapes reach the host terminal.
fn probe_failure(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    if text.trim_start().starts_with("usage: init") {
        return "the guest could not create a secrets directory — if the distro was already \
                running when container-distro was upgraded, stop it so the next run boots with \
                the current init (a distro created before per-distro init assets also needs a \
                `set`)"
            .to_string();
    }
    let reason: String = text
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(200)
        .collect();
    if reason.is_empty() {
        "the guest could not create a secrets directory".to_string()
    } else {
        format!("the guest could not create a secrets directory: {reason}")
    }
}

/// The secrets directory a guest named, validated before it goes on our
/// argv and into the session environment: guest output is
/// guest-controlled, so only `<prefix><[A-Za-z0-9]+>` is accepted.
fn parse_guest_dir(out: &[u8]) -> Result<String> {
    let s = std::str::from_utf8(out)
        .unwrap_or_default()
        .trim_end_matches('\n');
    match s.strip_prefix(GUEST_SECRETS_PREFIX) {
        Some(rest) if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            Ok(s.to_string())
        }
        _ => bail!("the guest did not create a secrets directory"),
    }
}

fn init_path() -> String {
    format!("{INIT_DIR}/init")
}

fn request(container_id: &str, user: Option<&str>, command: Vec<String>) -> ExecRequest {
    let mut r = ExecRequest::noninteractive(container_id, user, command);
    // `-i` so stdin is forwarded; never `-t` — a pty would echo.
    r.interactive = true;
    r
}

/// Stream each secret into a fresh guest secrets directory owned by
/// `user` (the session's own user, so no chown is needed). Returns the
/// directory; on failure the partial directory is removed.
pub fn deliver(
    runtime: &dyn ContainerRuntime,
    container_id: &str,
    user: Option<&str>,
    secrets: &[Secret],
) -> Result<String> {
    let mut new = runtime.exec_command(&ExecRequest::noninteractive(
        container_id,
        user,
        [init_path(), "--secrets-new".into()],
    ))?;
    // stderr is captured, not inherited: an init that predates
    // `--secret` answers with its usage line, which would only confuse
    // next to our own explanation.
    let out = new
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context("failed to prepare the guest secrets directory")?;
    if !out.status.success() {
        bail!("{}", probe_failure(&out.stderr));
    }
    let dir = parse_guest_dir(&out.stdout)?;
    if let Err(e) = secrets
        .iter()
        .try_for_each(|s| put(runtime, container_id, user, &dir, s))
    {
        drop_dir(runtime, container_id, user, &dir);
        return Err(e);
    }
    Ok(dir)
}

fn put(
    runtime: &dyn ContainerRuntime,
    container_id: &str,
    user: Option<&str>,
    dir: &str,
    secret: &Secret,
) -> Result<()> {
    let mut cmd = runtime.exec_command(&request(
        container_id,
        user,
        vec![
            init_path(),
            "--secret-put".into(),
            dir.into(),
            secret.name.clone(),
        ],
    ))?;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .context("failed to start secret delivery")?;
    let write = match child.stdin.take() {
        // Dropping the pipe after the write is the guest's EOF.
        Some(mut stdin) => stdin.write_all(&secret.value),
        None => Ok(()),
    };
    let status = child.wait()?;
    if write.is_err() || !status.success() {
        bail!("failed to deliver secret {} to the guest", secret.name);
    }
    Ok(())
}

/// Best-effort removal after a failed delivery (the next session's
/// sweep, or a reboot of the tmpfs, catches anything left).
fn drop_dir(runtime: &dyn ContainerRuntime, container_id: &str, user: Option<&str>, dir: &str) {
    if let Ok(mut cmd) = runtime.exec_command(&ExecRequest::noninteractive(
        container_id,
        user,
        [init_path(), "--secrets-drop".into(), dir.to_string()],
    )) {
        let _ = cmd.stdin(Stdio::null()).stdout(Stdio::null()).status();
    }
}

/// `NAME_FILE=<dir>/NAME` for each secret — paths only.
#[must_use]
pub fn file_vars(dir: &str, secrets: &[Secret]) -> Vec<String> {
    secrets
        .iter()
        .map(|s| format!("{}_FILE={dir}/{}", s.name, s.name))
        .collect()
}

/// Wrap the session command so the guest removes `dir` when it exits.
#[must_use]
pub fn wrap_command(dir: &str, command: Vec<String>) -> Vec<String> {
    let mut wrapped = vec![
        init_path(),
        "--with-secrets".into(),
        dir.into(),
        "--".into(),
    ];
    wrapped.extend(command);
    wrapped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(s: &str) -> Result<SecretSpec> {
        s.parse()
    }

    #[test]
    fn test_secret_spec_bare_name_inherits() {
        assert_eq!(
            spec("GITHUB_TOKEN").unwrap(),
            SecretSpec {
                name: "GITHUB_TOKEN".into(),
                source: SecretSource::Env("GITHUB_TOKEN".into()),
            }
        );
    }

    #[test]
    fn test_secret_spec_sources() {
        assert_eq!(
            spec("A=env:B").unwrap().source,
            SecretSource::Env("B".into())
        );
        assert_eq!(
            spec("A=file:/dev/fd/3").unwrap().source,
            SecretSource::File("/dev/fd/3".into())
        );
        assert_eq!(
            spec("A=keychain:my api").unwrap().source,
            SecretSource::Keychain("my api".into())
        );
    }

    #[test]
    fn test_secret_spec_literal_value_rejected_without_echo() {
        let e = format!("{:#}", spec("TOKEN=ghp_abcdef").unwrap_err());
        assert!(e.contains("TOKEN"), "{e}");
        assert!(!e.contains("ghp_abcdef"), "{e}");
        // No `=` at all: a pasted token as the name is not echoed either.
        let e = format!("{:#}", spec("ghp_abcdef-x").unwrap_err());
        assert!(!e.contains("ghp_abcdef"), "{e}");
    }

    #[test]
    fn test_secret_spec_bad_names() {
        for s in ["", "1A", "A-B", "A B", "../x", "A/B=env:C", "A=env:B-C"] {
            assert!(spec(s).is_err(), "{s}");
        }
        assert!(spec(&"A".repeat(MAX_NAME_LEN + 1)).is_err());
        assert!(spec("A=file:").is_err());
        assert!(spec("A=keychain:").is_err());
    }

    #[test]
    fn test_parse_requests() {
        let ok = parse_requests(&["A".into(), "B=env:C".into()]).unwrap();
        assert_eq!(
            ok,
            [
                SecretRequest::Named("A".into()),
                SecretRequest::Explicit(spec("B=env:C").unwrap())
            ]
        );
        assert!(parse_requests(&["A".into(), "A=env:B".into()]).is_err());
        let e = format!("{:#}", parse_requests(&["T=sk-live".into()]).unwrap_err());
        assert!(!e.contains("sk-live"), "{e}");
    }

    #[test]
    fn test_check_unique() {
        let a = spec("A").unwrap();
        let b = spec("B").unwrap();
        assert!(check_unique(&[a.clone(), b]).is_ok());
        assert!(check_unique(&[a.clone(), spec("A=env:C").unwrap()]).is_err());
    }

    #[test]
    fn test_secret_debug_redacts() {
        let s = Secret {
            name: "A".into(),
            value: Zeroizing::new(b"hunter2".to_vec()),
        };
        let d = format!("{s:?}");
        assert!(!d.contains("hunter2"), "{d}");
        assert!(d.contains("redacted"));
    }

    #[test]
    fn test_resolve_env_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s");
        std::fs::write(&p, b"v\x00w\n").unwrap();
        let s = SecretSpec {
            name: "A".into(),
            source: SecretSource::File(p),
        }
        .resolve()
        .unwrap();
        // Files are delivered byte-exact (no newline stripping).
        assert_eq!(&*s.value, b"v\x00w\n");
        let missing = SecretSpec {
            name: "A".into(),
            source: SecretSource::Env("CONTAINER_DISTRO_TEST_SURELY_UNSET".into()),
        };
        assert!(missing.resolve().is_err());
    }

    #[test]
    fn test_read_bounded_rejects_oversize() {
        let big = vec![0u8; usize::try_from(MAX_SECRET_BYTES).unwrap() + 1];
        assert!(read_bounded(&big[..]).is_err());
        assert!(read_bounded(&big[1..]).is_ok());
    }

    #[test]
    fn test_parse_guest_dir() {
        assert_eq!(
            parse_guest_dir(b"/dev/shm/container-distro-secrets.Ab12\n").unwrap(),
            "/dev/shm/container-distro-secrets.Ab12"
        );
        for bad in [
            &b""[..],
            b"/tmp/x",
            b"/dev/shm/container-distro-secrets.",
            b"/dev/shm/container-distro-secrets.a/../../etc",
            b"/dev/shm/container-distro-secrets.a b",
            b"/dev/shm/container-distro-secrets.a\nX=1",
        ] {
            assert!(parse_guest_dir(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn test_file_vars_and_wrap() {
        let s = Secret {
            name: "TOK".into(),
            value: Zeroizing::new(Vec::new()),
        };
        let d = "/dev/shm/container-distro-secrets.x";
        assert_eq!(file_vars(d, &[s]), [format!("TOK_FILE={d}/TOK")]);
        assert_eq!(
            wrap_command(d, vec!["ls".into()]),
            ["/sbin.distro/init", "--with-secrets", d, "--", "ls"]
        );
    }

    fn def(s: &str, auto: bool, terminal: bool) -> SecretDef {
        SecretDef {
            secret: spec(s).unwrap(),
            auto,
            terminal,
        }
    }

    #[test]
    fn test_secret_def_serde_round_trip() {
        let d = def("GH=keychain:gh cli", true, false);
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(json, r#"{"secret":"GH=keychain:gh cli","auto":true}"#);
        assert_eq!(serde_json::from_str::<SecretDef>(&json).unwrap(), d);
        // A tampered or corrupt reference fails to load, not to deliver.
        assert!(serde_json::from_str::<SecretDef>(r#"{"secret":"GH=ghp_x"}"#).is_err());
    }

    #[test]
    fn test_parse_definition_requires_source() {
        let e = format!("{:#}", parse_definition("GH").unwrap_err());
        assert!(e.contains("needs a source"), "{e}");
        assert_eq!(
            parse_definition("GH=keychain:gh").unwrap().source,
            SecretSource::Keychain("gh".into())
        );
    }

    #[test]
    fn test_parse_definition_canonicalizes_files() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(real.join("tok"), b"v").unwrap();
        std::os::unix::fs::symlink(real.join("tok"), real.join("link")).unwrap();
        let arg = format!("T=file:{}", real.join("link").display());
        assert_eq!(
            parse_definition(&arg).unwrap().source,
            SecretSource::File(real.join("tok"))
        );
        // Directories and missing paths are refused at definition time.
        assert!(parse_definition(&format!("T=file:{}", real.display())).is_err());
        assert!(parse_definition(&format!("T=file:{}/nope", real.display())).is_err());
    }

    #[test]
    fn test_secret_edits_apply() {
        let mut defs = vec![def("A=env:A", true, false)];
        // Redefining keeps the delivery flags.
        SecretEdits {
            define: vec![spec("A=keychain:a").unwrap(), spec("B=env:B").unwrap()],
            terminal_on: vec!["B".into()],
            ..SecretEdits::default()
        }
        .apply(&mut defs)
        .unwrap();
        assert_eq!(
            defs,
            [
                def("A=keychain:a", true, false),
                def("B=env:B", false, true)
            ]
        );
        SecretEdits {
            remove: vec!["A".into()],
            terminal_off: vec!["B".into()],
            ..SecretEdits::default()
        }
        .apply(&mut defs)
        .unwrap();
        assert_eq!(defs, [def("B=env:B", false, false)]);
        for bad in [
            SecretEdits {
                remove: vec!["Z".into()],
                ..SecretEdits::default()
            },
            SecretEdits {
                auto_on: vec!["Z".into()],
                ..SecretEdits::default()
            },
        ] {
            assert!(bad.apply(&mut defs.clone()).is_err());
        }
    }

    #[test]
    fn test_plan() {
        let defs = vec![
            def("GH=keychain:gh", false, false),
            def("NPM=keychain:npm", true, false),
            def("AWS=keychain:aws", false, true),
        ];
        let req = |a: &[&str]| {
            parse_requests(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
        };
        let names = |p: &[Planned]| -> Vec<String> {
            p.iter()
                .map(|x| format!("{}:{}:{}", x.spec, x.stored, x.required))
                .collect()
        };
        // A bare name uses the definition; an undefined one falls back
        // to $NAME; auto definitions ride along, optional.
        assert_eq!(
            names(&plan(&req(&["GH", "HOME_TOKEN"]), &defs, false, false)),
            [
                "GH=keychain:gh:true:true",
                "HOME_TOKEN=env:HOME_TOKEN:false:true",
                "NPM=keychain:npm:true:false",
            ]
        );
        // Terminal definitions only on profile launches.
        assert_eq!(
            names(&plan(&[], &defs, true, false)),
            ["NPM=keychain:npm:true:false", "AWS=keychain:aws:true:false"]
        );
        // An explicit source overrides the definition, and naming an
        // auto secret makes it required rather than duplicated.
        assert_eq!(
            names(&plan(&req(&["GH=env:X", "NPM"]), &defs, false, false)),
            ["GH=env:X:false:true", "NPM=keychain:npm:true:true"]
        );
        // --no-auto-secrets drops auto/terminal, not requests.
        assert_eq!(
            names(&plan(&req(&["GH"]), &defs, true, true)),
            ["GH=keychain:gh:true:true"]
        );
    }

    #[test]
    fn test_resolve_planned_skips_optional_failures() {
        let missing = |required| Planned {
            spec: spec("X=env:CONTAINER_DISTRO_TEST_SURELY_UNSET").unwrap(),
            stored: true,
            required,
        };
        assert!(
            resolve_planned(&[missing(false)], "test")
                .unwrap()
                .is_empty()
        );
        assert!(resolve_planned(&[missing(true)], "test").is_err());
    }

    #[test]
    fn test_read_nofollow() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(real.join("d")).unwrap();
        std::fs::write(real.join("d/tok"), b"v").unwrap();
        assert_eq!(&*read_nofollow(&real.join("d/tok")).unwrap(), b"v");
        // A symlinked leaf or directory on the way is refused — the
        // decoy target is never read.
        std::fs::write(real.join("decoy"), b"decoy").unwrap();
        std::os::unix::fs::symlink(real.join("decoy"), real.join("leaf")).unwrap();
        let e = format!("{:#}", read_nofollow(&real.join("leaf")).unwrap_err());
        assert!(e.contains("symlink"), "{e}");
        std::os::unix::fs::symlink(real.join("d"), real.join("dlink")).unwrap();
        let e = format!("{:#}", read_nofollow(&real.join("dlink/tok")).unwrap_err());
        assert!(e.contains("symlink"), "{e}");
        assert!(read_nofollow(Path::new("relative/x")).is_err());
        assert!(read_nofollow(&real.join("d/../d/tok")).is_err());
        assert!(read_nofollow(&real.join("d")).is_err());
    }

    #[test]
    fn test_secret_edits_from_flags_shorthand() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let e = SecretEdits::from_flags(
            &v(&["A=env:A"]),
            &v(&["A", "B=keychain:b"]),
            &v(&["B=keychain:b", "C=env:C"]),
        )
        .unwrap();
        let mut defs = Vec::new();
        e.apply(&mut defs).unwrap();
        assert_eq!(
            defs,
            [
                def("A=env:A", true, false),
                def("B=keychain:b", true, true),
                def("C=env:C", false, true),
            ]
        );
        // One name, two different sources: refused.
        assert!(SecretEdits::from_flags(&v(&["A=env:A"]), &v(&["A=env:X"]), &[]).is_err());
        assert!(SecretEdits::from_flags(&[], &v(&["A=env:A"]), &v(&["A=env:X"])).is_err());
        // Bare names are still validated; undefined ones fail on apply.
        assert!(SecretEdits::from_flags(&[], &v(&["bad-name"]), &[]).is_err());
        let e = SecretEdits::from_flags(&[], &v(&["Z"]), &[]).unwrap();
        assert!(e.apply(&mut Vec::new()).is_err());
    }

    #[test]
    fn test_probe_failure_messages() {
        let old = probe_failure(b"usage: init [-u | -s | -l | -c CMD...]\n");
        assert!(old.contains("stop it"), "{old}");
        assert!(!old.contains("usage"), "{old}");
        assert_eq!(
            probe_failure(b"init: /dev/shm is not a tmpfs; refusing to store secrets on disk\n"),
            "the guest could not create a secrets directory: init: /dev/shm is not a tmpfs; \
             refusing to store secrets on disk"
        );
        // Terminal escapes from the guest are stripped.
        let esc = probe_failure(b"\x1b]0;pwned\x07bad\x1b[2J\n");
        assert!(!esc.contains('\x1b') && !esc.contains('\x07'), "{esc:?}");
        assert_eq!(
            probe_failure(b""),
            "the guest could not create a secrets directory"
        );
    }
}
