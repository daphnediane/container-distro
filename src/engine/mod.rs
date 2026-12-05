/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Experimental container-engine abstraction.
//!
//! The CLI implementation is the supported backend. The Apple backends are
//! compile-time experiments selected only through a dev-mode override; the
//! trait surface is deliberately limited to the distro lifecycle operations
//! the experiment converts first.

#[cfg(feature = "engine-apple-swift")]
mod apple_swift;
#[cfg(feature = "engine-apple-xpc")]
mod apple_xpc;
mod cli;

use crate::container::ContainerInfo;
use anyhow::{Result, bail};
use std::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, OnceLock};

pub(crate) use cli::CliEngine;

/// The backend implementation carrying container lifecycle traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EngineBackend {
    /// Compose operations from the `container` executable.
    Cli,
    /// Talk directly to Apple's API service over XPC from Rust.
    AppleXpc,
    /// Call upstream's Swift `ContainerAPIClient` through a small bridge.
    AppleSwift,
}

impl EngineBackend {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "cli" => Some(Self::Cli),
            "apple-xpc" => Some(Self::AppleXpc),
            "apple-swift" => Some(Self::AppleSwift),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::AppleXpc => "apple-xpc",
            Self::AppleSwift => "apple-swift",
        }
    }

    fn compiled(self) -> bool {
        match self {
            Self::Cli => true,
            Self::AppleXpc => cfg!(feature = "engine-apple-xpc"),
            Self::AppleSwift => cfg!(feature = "engine-apple-swift"),
        }
    }

    fn experimental(self) -> bool {
        self != Self::Cli
    }
}

/// A noninteractive process to run inside a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExecRequest {
    /// Runtime container identifier.
    pub container_id: String,
    /// Executable path inside the container.
    pub executable: String,
    /// Arguments after the executable.
    pub arguments: Vec<String>,
    /// Numeric user identifier.
    pub uid: u32,
    /// Numeric group identifier.
    pub gid: u32,
    /// Additional `KEY=VALUE` environment entries.
    pub environment: Vec<String>,
    /// Optional working directory inside the container.
    pub working_directory: Option<String>,
}

impl ExecRequest {
    /// A root-owned command with no extra environment or working-directory
    /// override — the shape distro provisioning uses.
    pub(crate) fn root(container_id: &str, executable: String, arguments: Vec<String>) -> Self {
        Self {
            container_id: container_id.to_string(),
            executable,
            arguments,
            uid: 0,
            gid: 0,
            environment: Vec::new(),
            working_directory: None,
        }
    }
}

/// The narrow container lifecycle surface currently abstracted.
pub(crate) trait ContainerEngine: Send + Sync + std::fmt::Debug {
    /// Which implementation is active.
    fn backend(&self) -> EngineBackend;
    /// All containers, running or not, in the same shape the CLI reports.
    fn list_containers(&self) -> Result<Vec<ContainerInfo>>;
    /// Start a stopped container's init process.
    fn start_container(&self, id: &str) -> Result<()>;
    /// Stop a running container using the platform default grace period.
    fn stop_container(&self, id: &str) -> Result<()>;
    /// Delete a container. `force` matches the CLI's delete semantics.
    fn delete_container(&self, id: &str, force: bool) -> Result<()>;
    /// Run a noninteractive process and return the command's exit status.
    /// Spawning or transport failures are errors; a nonzero guest process
    /// status is returned as the code.
    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32>;
}

/// What the environment override asks for, before dev-mode gating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackendSelection {
    /// No override; use the supported default.
    Default,
    /// Honor the override and use this backend.
    Override(EngineBackend),
    /// An experimental override was present but ignored without `--dev`.
    Ignored,
}

fn backend_selection(
    value: Option<&str>,
    dev_mode: bool,
) -> std::result::Result<BackendSelection, String> {
    let Some(value) = value else {
        return Ok(BackendSelection::Default);
    };
    let Some(backend) = EngineBackend::parse(value) else {
        return if dev_mode {
            Err(format!(
                "unknown CONTAINER_DISTRO_ENGINE={value} (expected cli, apple-xpc, or apple-swift)"
            ))
        } else {
            Ok(BackendSelection::Ignored)
        };
    };
    if backend.experimental() && !dev_mode {
        return Ok(BackendSelection::Ignored);
    }
    Ok(BackendSelection::Override(backend))
}

fn requested_backend() -> Result<EngineBackend> {
    let value = env::var("CONTAINER_DISTRO_ENGINE").ok();
    match backend_selection(value.as_deref(), crate::dev_mode()) {
        Ok(BackendSelection::Default) => Ok(EngineBackend::Cli),
        Ok(BackendSelection::Override(backend)) => {
            if backend.compiled() {
                Ok(backend)
            } else {
                bail!(
                    "CONTAINER_DISTRO_ENGINE={} requires rebuilding with `--features {}`",
                    backend.name(),
                    backend.name()
                )
            }
        }
        Ok(BackendSelection::Ignored) => {
            static WARNED: AtomicBool = AtomicBool::new(false);
            if !WARNED.swap(true, Ordering::Relaxed) {
                eprintln!("ignoring CONTAINER_DISTRO_ENGINE (pass --dev to honor it)");
            }
            Ok(EngineBackend::Cli)
        }
        Err(message) => bail!(message),
    }
}

fn implementation(backend: EngineBackend) -> Result<&'static dyn ContainerEngine> {
    static CLI: CliEngine = CliEngine;
    match backend {
        EngineBackend::Cli => Ok(&CLI),
        #[cfg(feature = "engine-apple-xpc")]
        EngineBackend::AppleXpc => {
            static APPLE_XPC: crate::engine::apple_xpc::AppleXpcEngine =
                crate::engine::apple_xpc::AppleXpcEngine;
            Ok(&APPLE_XPC)
        }
        #[cfg(not(feature = "engine-apple-xpc"))]
        EngineBackend::AppleXpc => bail!(
            "CONTAINER_DISTRO_ENGINE=apple-xpc requires rebuilding with `--features engine-apple-xpc`"
        ),
        #[cfg(feature = "engine-apple-swift")]
        EngineBackend::AppleSwift => {
            static APPLE_SWIFT: crate::engine::apple_swift::AppleSwiftEngine =
                crate::engine::apple_swift::AppleSwiftEngine;
            Ok(&APPLE_SWIFT)
        }
        #[cfg(not(feature = "engine-apple-swift"))]
        EngineBackend::AppleSwift => bail!(
            "CONTAINER_DISTRO_ENGINE=apple-swift requires rebuilding with `--features engine-apple-swift`"
        ),
    }
}

/// The selected engine for this process.
///
/// Selection is intentionally process-wide: backend identity is part of the
/// experiment evidence, and mixing transports within one lifecycle operation
/// would make failures hard to attribute.
pub(crate) fn engine() -> Result<&'static dyn ContainerEngine> {
    static SELECTED: OnceLock<EngineBackend> = OnceLock::new();
    static ANNOUNCE: Once = Once::new();
    let backend = match SELECTED.get() {
        Some(backend) => *backend,
        None => {
            let backend = requested_backend()?;
            let _ = SELECTED.set(backend);
            backend
        }
    };
    let implementation = implementation(backend)?;
    if backend.experimental() {
        ANNOUNCE.call_once(|| {
            eprintln!(
                "container-distro: using experimental container engine `{}`",
                implementation.backend().name()
            );
        });
    }
    Ok(implementation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_selection_defaults_to_cli() {
        assert_eq!(
            backend_selection(None, false),
            Ok(BackendSelection::Default)
        );
        assert_eq!(backend_selection(None, true), Ok(BackendSelection::Default));
    }

    #[test]
    fn backend_selection_accepts_explicit_cli() {
        assert_eq!(
            backend_selection(Some("cli"), false),
            Ok(BackendSelection::Override(EngineBackend::Cli))
        );
        assert_eq!(
            backend_selection(Some("cli"), true),
            Ok(BackendSelection::Override(EngineBackend::Cli))
        );
    }

    #[test]
    fn experimental_backends_require_dev_mode() {
        assert_eq!(
            backend_selection(Some("apple-xpc"), false),
            Ok(BackendSelection::Ignored)
        );
        assert_eq!(
            backend_selection(Some("apple-swift"), false),
            Ok(BackendSelection::Ignored)
        );
        assert_eq!(
            backend_selection(Some("apple-xpc"), true),
            Ok(BackendSelection::Override(EngineBackend::AppleXpc))
        );
    }

    #[test]
    fn unknown_backend_is_an_error_only_in_dev_mode() {
        assert_eq!(
            backend_selection(Some("docker"), false),
            Ok(BackendSelection::Ignored)
        );
        assert!(
            backend_selection(Some("docker"), true)
                .unwrap_err()
                .contains("unknown CONTAINER_DISTRO_ENGINE")
        );
    }

    #[test]
    fn backend_names_match_feature_names() {
        assert_eq!(EngineBackend::Cli.name(), "cli");
        assert_eq!(EngineBackend::AppleXpc.name(), &"engine-apple-xpc"[7..]);
        assert_eq!(EngineBackend::AppleSwift.name(), &"engine-apple-swift"[7..]);
    }
}
