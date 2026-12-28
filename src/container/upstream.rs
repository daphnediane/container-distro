/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

// cspell:ignore GHSA-pqjf-4j8f-r7vr

//! What we know about Apple's `container` release stream: the version
//! the install offer pins, the minors whose appRoot internals we have
//! verified, and the installed daemon's own version. The pin, the SHA,
//! and the verified list all bump together when a new Apple `container`
//! minor is verified — docs/design/container-internals.md "version gating".

use std::cmp::Ordering;
use std::path::PathBuf;

use crate::util::version::cmp_version;

/// The `container` release the interactive install offer downloads and
/// opens — pinned to a release whose appRoot internals we have
/// verified, so bump it together with `VERIFIED_CONTAINER_MINOR` (and
/// `PKG_SHA256`) once the new release's layout checks out —
/// docs/design/container-internals.md "version gating".
pub const PINNED_CONTAINER_VERSION: &str = "1.8.0";

/// SHA-256 of `container-<PINNED_CONTAINER_VERSION>-installer-signed.pkg`
/// — the `digest` GitHub reports for the release asset. Pinned so the
/// download can't be swapped en route; bump together with
/// `PINNED_CONTAINER_VERSION` (docs/design/container-internals.md).
pub(crate) const PKG_SHA256: &str =
    "bfa054108ad09e93d338d5a1c3e78eb36b7520893e38650aad47ffefa984fe45";

/// `container` `major.minor` versions whose internal storage layout we
/// have verified: `containers/<id>/rootfs.ext4`,
/// `containers/<id>/runtime-configuration.json` and its
/// `options.rootFsOverride`. Extended as new `container` minors are
/// verified — a release-checklist step (docs/design/release.md).
pub const VERIFIED_CONTAINER_MINOR: &[&str] = &["1.5", "1.6", "1.7", "1.8"];

/// The `container` release fixing the public EXT4 export-parser
/// vulnerabilities, including host memory disclosure through
/// `container export` (apple/container GHSA-pqjf-4j8f-r7vr).
const EXPORT_SECURITY_FIX_VERSION: &str = "1.8.0";

/// Whether `version` includes the EXT4 export-parser security fixes.
fn export_security_fixed(version: &str) -> bool {
    cmp_version(version, EXPORT_SECURITY_FIX_VERSION) != Ordering::Less
}

/// `container system status --format json`, or `None` when the daemon
/// isn't answering.
fn system_status() -> Option<serde_json::Value> {
    let out = super::container_cmd()
        .args(["system", "status", "--format", "json"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// Whether `container` services are currently running.
pub fn system_running() -> bool {
    system_status().is_some_and(|s| s.get("status").and_then(|v| v.as_str()) == Some("running"))
}

/// `container`'s data directory (`paths.appRoot` in `container system status`).
pub fn app_root() -> Option<PathBuf> {
    system_status()?
        .pointer("/paths/appRoot")?
        .as_str()
        .map(PathBuf::from)
}

/// The `container` daemon version (`server.version` in `system status`).
/// `None` while services are down — the daemon writes it.
pub fn container_version() -> Option<String> {
    system_status()?
        .pointer("/server/version")?
        .as_str()
        .map(String::from)
}

/// The installed `container` CLI's version (`container --version`),
/// daemon or not — `None` when no binary resolves.
pub fn installed_version() -> Option<String> {
    let out = super::container_cmd().arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    cli_version(&String::from_utf8_lossy(&out.stdout))
}

/// The version in `container --version` output —
/// `container CLI version 1.6.1 (build: release, commit: …)`.
fn cli_version(text: &str) -> Option<String> {
    let v = text.split("version ").nth(1)?.split([' ', '(']).next()?;
    let v = v.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// The installed `container` version when it's behind the pinned
/// release — `None` when nothing is installed (the install offer owns
/// that case), or when it is current or newer than the pin.
pub fn behind_pin() -> Option<String> {
    let installed = installed_version()?;
    (cmp_version(&installed, PINNED_CONTAINER_VERSION) == Ordering::Less).then_some(installed)
}

/// A quiet one-line nudge that `container` is behind the newest
/// verified release — `update` and the version surfaces (`cm -v`,
/// `container distro version`) all show it. Never blocks; a
/// newer-than-pinned install is ahead of the verified range and
/// `warn_unverified_version` covers that on the paths that touch
/// internals.
pub fn note_behind_pin() {
    if let Some(installed) = behind_pin() {
        eprintln!(
            "note: `container` {installed} is installed; {PINNED_CONTAINER_VERSION} is the newest verified release — https://github.com/apple/container/releases/latest"
        );
    }
}

/// Warn (once per process) when `container export` would parse a
/// guest-controlled ext4 with a pre-1.8.0 daemon. Exporting remains
/// allowed — the rootfs may be trusted — but the memory-disclosure fix
/// makes 1.8.0 the version to upgrade to before exporting untrusted
/// distros or machines.
pub fn warn_export_security() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Some(v) = container_version()
            && !export_security_fixed(&v)
        {
            eprintln!(
                "warning: `container` {v} can expose host memory when exporting a malicious rootfs (fixed in {EXPORT_SECURITY_FIX_VERSION}) — upgrade `container`"
            );
        }
    });
}

/// Warn (once per process) when the `container` daemon is not a version
/// whose appRoot internals we have verified. Code paths that read or
/// write `appRoot` contents directly should call this first — the layout
/// is not a public interface and may change without notice.
pub fn warn_unverified_version() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if crate::runtime::runtime()
            .ok()
            .is_none_or(|r| r.backend() != crate::runtime::RuntimeBackend::AppleContainer)
        {
            return;
        }
        if let Some(v) = container_version()
            && !VERIFIED_CONTAINER_MINOR
                .iter()
                .any(|k| v == *k || v.starts_with(&format!("{k}.")))
        {
            eprintln!(
                "warning: `container` {v} has not been verified — operations using its internal storage layout may break"
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_security_version_gate() {
        assert!(!export_security_fixed("1.7.1"));
        assert!(export_security_fixed("1.8.0"));
        assert!(export_security_fixed("1.8.1"));
        assert!(export_security_fixed("1.9.0"));
    }

    #[test]
    fn parses_cli_version() {
        assert_eq!(
            cli_version("container CLI version 1.6.1 (build: release, commit: aa8d76b)\n"),
            Some("1.6.1".to_string())
        );
        assert_eq!(
            cli_version("container CLI version 1.5.0\n"),
            Some("1.5.0".to_string())
        );
        assert_eq!(cli_version("garbage"), None);
    }
}
