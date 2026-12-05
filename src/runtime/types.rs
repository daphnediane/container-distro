/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Neutral runtime request and capability types.
//!
//! These types describe what distro support needs from a container
//! runtime. They deliberately do not mirror one provider's CLI or wire
//! schema. Some fields are still transitional -- most notably the use of
//! the existing mount/publish value types and the transitional container
//! and image output structs -- but the operation boundary is semantic.

use std::fmt;
use std::process::Command;
use std::str::FromStr;

use anyhow::Result;

use crate::container::{ContainerInfo, GuestEnv, ImageListEntry};
use crate::distro::spec::{Arch, MountSpec, PublishSpec};

/// A supported runtime backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeBackend {
    /// Apple's `container` CLI.
    AppleContainer,
    /// Experimental Apple XPC transport with CLI fallback.
    AppleXpc,
    /// The Docker CLI against a Docker-compatible engine.
    DockerCli,
}

impl RuntimeBackend {
    /// Stable backend name for diagnostics and selectors.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppleContainer => "apple",
            Self::AppleXpc => "apple-xpc",
            Self::DockerCli => "docker",
        }
    }

    /// Whether this backend ultimately uses Apple's `container` installation
    /// and private appRoot layout, even when some operations use XPC directly.
    #[must_use]
    pub fn uses_apple_container(self) -> bool {
        matches!(self, Self::AppleContainer | Self::AppleXpc)
    }
}

impl fmt::Display for RuntimeBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RuntimeBackend {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "apple" | "apple-container" | "container" => Ok(Self::AppleContainer),
            "apple-xpc" | "xpc" => Ok(Self::AppleXpc),
            "docker" | "docker-cli" => Ok(Self::DockerCli),
            _ => anyhow::bail!(
                "unknown runtime backend `{s}` (expected `apple`, `apple-xpc`, or `docker`)"
            ),
        }
    }
}

/// What a backend can faithfully provide for distro containers.
///
/// Capabilities describe semantic behavior, not command availability.
/// In particular, `persistent_stopped_containers` and
/// `external_mutable_rootfs` are the difference that decides whether the
/// current journal/materialize model can be used unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeCapabilities {
    /// A stopped container retains its writable state and can restart.
    pub persistent_stopped_containers: bool,
    /// A caller-managed mutable root filesystem can be attached at start.
    pub external_mutable_rootfs: bool,
    /// Broad Linux capabilities are available for an init-like PID 1.
    pub privileged_init: bool,
    /// Host path bind mounts are supported.
    pub bind_mounts: bool,
    /// Host port publishing is supported.
    pub publish_ports: bool,
    /// SSH agent forwarding can be provisioned at create time.
    pub ssh_agent_forwarding: bool,
    /// Interactive terminal exec is supported through a host command.
    pub tty_exec: bool,
    /// Runtime-mediated copying out of a container filesystem.
    pub copy_out: bool,
    /// Exporting a container filesystem as a rootfs archive.
    pub export: bool,
    /// Loading an OCI image layout into the local image store.
    pub image_load: bool,
}

/// How much privilege the container's init process needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerPrivilege {
    /// The runtime's default privilege set.
    Default,
    /// The broad privilege set distro init currently expects.
    Full,
}

/// A semantic container creation request for one distro runtime object.
///
/// `runtime_id` is the provider-visible container name. `logical_name`
/// remains available separately because distro labels and guest identity
/// are semantic data, not a provider naming convention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeContainerSpec {
    pub runtime_id: String,
    pub logical_name: String,
    pub image: String,
    pub arch: Arch,
    pub labels: Vec<(String, String)>,
    pub entrypoint: String,
    pub mounts: Vec<MountSpec>,
    pub publish: Vec<PublishSpec>,
    pub network: Option<String>,
    pub cpus: u64,
    /// Runtime memory size in the user's existing syntax (`4G`, `2048M`).
    pub memory: String,
    pub environment: Vec<(String, String)>,
    pub ssh_agent: bool,
    pub privilege: ContainerPrivilege,
}

/// A semantic exec request. Interactive and terminal behavior are
/// explicit because they are a distinct runtime capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecRequest {
    pub container_id: String,
    pub user: Option<String>,
    pub workdir: Option<String>,
    pub environment: GuestEnv,
    pub command: Vec<String>,
    pub interactive: bool,
    pub tty: bool,
}

impl ExecRequest {
    /// A noninteractive command with inherited standard input/output.
    #[must_use]
    pub fn noninteractive<I, S>(container_id: &str, user: Option<&str>, command: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            container_id: container_id.to_string(),
            user: user.map(str::to_string),
            workdir: None,
            environment: GuestEnv::default(),
            command: command.into_iter().map(Into::into).collect(),
            interactive: false,
            tty: false,
        }
    }
}

/// The portable operations distro support needs from a container runtime.
///
/// This is intentionally synchronous: the first backends are CLI-backed
/// and the call sites are synchronous. Provider-specific host lifecycle
/// operations (`container system`, `container machine`, Docker Desktop,
/// Podman machine, containerd setup) are outside this trait.
pub trait ContainerRuntime: Sync {
    /// The backend implementation.
    fn backend(&self) -> RuntimeBackend;

    /// Semantic backend capabilities.
    fn capabilities(&self) -> RuntimeCapabilities;

    /// Ensure the runtime is ready for user-requested distro operations.
    fn ensure_ready(&self) -> Result<()>;

    /// All containers, running or not.
    fn list_containers(&self) -> Result<Vec<ContainerInfo>>;

    /// Create a distro container. The backend owns all provider-specific
    /// argument or API translation.
    fn create_distro_container(&self, spec: &RuntimeContainerSpec) -> Result<()>;

    /// Start a created or stopped container.
    fn start_container(&self, id: &str) -> Result<()>;

    /// Stop a running container.
    fn stop_container(&self, id: &str) -> Result<()>;

    /// Remove a stopped container.
    fn remove_container(&self, id: &str) -> Result<()>;

    /// Print a provider-native inspect document for `id` on stdout.
    ///
    /// `distro inspect` is intentionally provider-native for now; a fully
    /// neutral human/document format is a separate design question.
    fn inspect_container(&self, id: &str) -> Result<()>;

    /// Build the host command for an exec. Callers `exec()` it for
    /// terminal passthrough so signals and TTY behavior are not proxied
    /// through an extra process.
    fn exec_command(&self, request: &ExecRequest) -> Result<Command>;

    /// Run a noninteractive exec with inherited stdio and return the
    /// guest process exit status. A nonzero status is not itself a
    /// transport error.
    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32>;

    /// Copy one file out of a container filesystem to `destination`.
    fn copy_out(&self, id: &str, guest_path: &str, destination: &std::path::Path) -> Result<()>;

    /// Export a container filesystem using the provider's native output.
    fn export_container(&self, id: &str, output: Option<&std::path::Path>) -> Result<()>;

    /// Images visible in the local image store. The transitional return
    /// type is still Apple-shaped; backends adapt it to the semantic
    /// fields distro code consumes.
    fn list_images(&self) -> Option<Vec<ImageListEntry>>;

    /// Add `target` as another reference for `source`.
    fn tag_image(&self, source: &str, target: &str) -> Result<()>;

    /// Remove one image reference, best-effort.
    fn untag_image(&self, reference: &str);

    /// Load an OCI image-layout tar into the image store.
    fn load_image_archive(&self, archive: &std::path::Path) -> Result<()>;

    /// Whether `reference` names a local image.
    fn image_exists(&self, reference: &str) -> Result<bool> {
        let _ = reference;
        anyhow::bail!("{} does not support image existence checks", self.backend())
    }

    /// Commit a container's current writable rootfs state as an image.
    /// Backends with caller-managed rootfs files do not need this; it is
    /// the persistence primitive for ordinary OCI writable layers.
    fn commit_container(&self, id: &str, reference: &str) -> Result<()> {
        let _ = (id, reference);
        anyhow::bail!("{} does not support container commits", self.backend())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_names_round_trip() {
        assert_eq!(
            "apple".parse::<RuntimeBackend>().unwrap(),
            RuntimeBackend::AppleContainer
        );
        assert_eq!(
            "apple-xpc".parse::<RuntimeBackend>().unwrap(),
            RuntimeBackend::AppleXpc
        );
        assert_eq!(
            "docker".parse::<RuntimeBackend>().unwrap(),
            RuntimeBackend::DockerCli
        );
        assert_eq!(RuntimeBackend::AppleXpc.as_str(), "apple-xpc");
    }

    #[test]
    fn apple_xpc_uses_apple_container_internals() {
        assert!(RuntimeBackend::AppleContainer.uses_apple_container());
        assert!(RuntimeBackend::AppleXpc.uses_apple_container());
        assert!(!RuntimeBackend::DockerCli.uses_apple_container());
    }
}
