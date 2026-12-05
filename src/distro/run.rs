/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! `run`: `container exec` into a distro.

use super::adopt::ensure_journal;
use super::create::ensure_running;
use super::host::host_home;
use super::journal::read_journal;
use super::resolve;
use super::secrets::{self, SecretRequest};
use crate::container::{self, GuestEnv};
use crate::distro::spec::{INIT_DIR, ResolvedSpec};
use anyhow::Result;
use std::env;
use std::io::{self, IsTerminal};
use std::process::Command;

/// Default working directory: the host cwd's guest path if it is shared
/// (via the home mount or an extra mount), else the guest home.
fn default_workdir(r: &ResolvedSpec, home: &str) -> String {
    env::current_dir()
        .ok()
        .and_then(|cwd| r.guest_path(&cwd, home))
        .unwrap_or_else(|| r.user.guest_home())
}

#[derive(Debug, Clone, Default)]
pub struct RunOpts {
    pub name: Option<String>,
    pub user: Option<String>,
    pub root: bool,
    pub workdir: Option<String>,
    pub env: GuestEnv,
    pub shell: bool,
    pub no_login: bool,
    pub command: Vec<String>,
    /// `--secret` requests for this session (see [`super::secrets`]).
    pub secrets: Vec<SecretRequest>,
    /// Skip the distro's `auto`/`terminal` secrets this session.
    pub no_auto_secrets: bool,
    /// Launched from the distro's Terminal profile: its `terminal`
    /// secrets are delivered too.
    pub profile_launch: bool,
}

/// Build the `container exec` command that runs `o` in its distro,
/// booting the distro first if needed. The caller execs it.
///
/// Unlike `container machine run`, `container exec` takes an argv vector,
/// so commands arrive exactly as given (no shell re-evaluation).
pub fn run_command(o: RunOpts) -> Result<Command> {
    super::ensure_runtime_ready()?;
    if let Some(u) = &o.user {
        container::validate_user(u)?;
    }
    let name = resolve(o.name)?;
    // Read every secret before booting: a missing variable or a
    // declined Keychain prompt fails fast, with nothing in the guest.
    ensure_journal(&name)?;
    let planned = secrets::plan(
        &o.secrets,
        &read_journal(&name)?.secrets,
        o.profile_launch,
        o.no_auto_secrets,
    );
    let secret_values = secrets::resolve_planned(&planned, "container-distro")?;
    let info = ensure_running(&name)?;
    let home = host_home()?;
    let spec = read_journal(&name)?;
    let me = &spec.user;

    let mut environment = GuestEnv {
        vars: Vec::new(),
        files: o.env.files.clone(),
    };
    let user = if o.root {
        Some("0:0".to_string())
    } else if let Some(u) = &o.user {
        Some(u.clone())
    } else {
        for (k, v) in [
            ("HOME", me.guest_home()),
            ("USER", me.name.clone()),
            ("LOGNAME", me.name.clone()),
        ] {
            environment.vars.push(format!("{k}={v}"));
        }
        Some(format!("{}:{}", me.uid, me.gid))
    };
    let r = spec.resolve().0;
    // `~`/`~/x` name the *effective* user's guest home: the default
    // user's and root's (`/root`) are known without asking, anything
    // else is looked up in the guest's /etc/passwd — `www`'s home is
    // `/etc/www`, not `/home/www` — with conventional fallbacks if the
    // lookup can't run.
    let workdir = match o.workdir.as_deref() {
        Some(w) if w == "~" || w.starts_with("~/") => {
            let u = o.user.as_deref().map(|u| u.split(':').next().unwrap_or(u));
            let h = if o.root {
                "/root".to_string()
            } else {
                match u {
                    Some("root") => "/root".into(),
                    Some(u) => container::guest_passwd_home(info.id(), u).unwrap_or_else(|| {
                        match u.parse::<u32>() {
                            Ok(0) => "/root".into(),
                            Ok(uid) if uid == me.uid => r.user.guest_home(),
                            Ok(_) => "/".into(),
                            Err(_) => format!("/home/{u}"),
                        }
                    }),
                    None => r.user.guest_home(),
                }
            };
            match w.strip_prefix("~/") {
                Some(rest) => format!("{}/{rest}", h.trim_end_matches('/')),
                None => h,
            }
        }
        Some(w) => w.to_string(),
        None => default_workdir(&r, &home),
    };
    if let Ok(term) = env::var("TERM") {
        environment.vars.push(format!("TERM={term}"));
    }
    environment.vars.extend(o.env.vars.iter().cloned());
    let init = format!("{INIT_DIR}/init");
    let command = if o.command.is_empty() {
        vec![init, if o.no_login { "-s" } else { "-l" }.to_string()]
    } else if o.shell {
        let mut command = vec![init, "-c".to_string()];
        command.extend(o.command.iter().cloned());
        command
    } else {
        o.command.clone()
    };
    let runtime = crate::runtime::runtime()?;
    let command = if secret_values.is_empty() {
        command
    } else {
        let dir = secrets::deliver(runtime, info.id(), user.as_deref(), &secret_values)?;
        environment
            .vars
            .extend(secrets::file_vars(&dir, &secret_values));
        secrets::wrap_command(&dir, command)
    };
    let request = crate::runtime::ExecRequest {
        container_id: info.id().to_string(),
        user,
        workdir: Some(workdir),
        environment,
        command,
        interactive: true,
        tty: io::stdin().is_terminal() && io::stdout().is_terminal(),
    };
    runtime.exec_command(&request)
}
