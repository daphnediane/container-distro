/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Portable container-runtime seam used by distro support.
//!
//! The seam models the semantic operations distros need. Apple's
//! `container` CLI is the reference implementation. Provider-specific
//! host lifecycle (`container system`, `container machine`, Docker
//! Desktop startup, Podman machine, and containerd setup) deliberately
//! stays outside this interface.

mod apple;
mod docker;
mod types;

use std::env;

use anyhow::Result;

pub use types::{
    ContainerPrivilege, ContainerRuntime, ExecRequest, RuntimeBackend, RuntimeCapabilities,
    RuntimeContainerSpec,
};

use apple::AppleContainerRuntime;
use docker::DockerCliRuntime;

pub(crate) use apple::create_args as apple_create_args;

static APPLE_RUNTIME: AppleContainerRuntime = AppleContainerRuntime;
static DOCKER_RUNTIME: DockerCliRuntime = DockerCliRuntime;

/// The selected runtime backend. Docker is not selectable yet; the
/// selector exists now so backend choice is explicit and dev-gated when
/// the experimental implementation lands.
fn backend() -> Result<RuntimeBackend> {
    let Ok(value) = env::var("CONTAINER_DISTRO_RUNTIME") else {
        return Ok(RuntimeBackend::AppleContainer);
    };
    if !crate::dev_mode() {
        eprintln!("container-distro: ignoring CONTAINER_DISTRO_RUNTIME without --dev");
        return Ok(RuntimeBackend::AppleContainer);
    }
    value.parse()
}

/// The process-selected runtime implementation.
pub fn runtime() -> Result<&'static dyn ContainerRuntime> {
    match backend()? {
        RuntimeBackend::AppleContainer => Ok(&APPLE_RUNTIME),
        RuntimeBackend::DockerCli => Ok(&DOCKER_RUNTIME),
    }
}
