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
#[cfg(feature = "runtime-apple-xpc")]
mod apple_xpc;
mod docker;
mod types;

use std::env;

use anyhow::Result;

pub use types::{
    ContainerPrivilege, ContainerRuntime, ExecRequest, RuntimeBackend, RuntimeCapabilities,
    RuntimeContainerSpec,
};

use apple::AppleContainerRuntime;
#[cfg(feature = "runtime-apple-xpc")]
use apple_xpc::AppleXpcRuntime;
use docker::DockerCliRuntime;

pub(crate) use apple::create_args as apple_create_args;

static APPLE_RUNTIME: AppleContainerRuntime = AppleContainerRuntime;
#[cfg(feature = "runtime-apple-xpc")]
static APPLE_XPC_RUNTIME: AppleXpcRuntime = AppleXpcRuntime;
static DOCKER_RUNTIME: DockerCliRuntime = DockerCliRuntime;

#[cfg(feature = "runtime-apple-xpc")]
fn apple_xpc_runtime() -> Result<&'static dyn ContainerRuntime> {
    use std::sync::Once;

    static ANNOUNCE: Once = Once::new();
    ANNOUNCE.call_once(|| {
        eprintln!(
            "container-distro: using experimental Apple XPC runtime (CLI fallback for unconverted operations)"
        );
    });
    Ok(&APPLE_XPC_RUNTIME)
}

#[cfg(not(feature = "runtime-apple-xpc"))]
fn apple_xpc_runtime() -> Result<&'static dyn ContainerRuntime> {
    anyhow::bail!(
        "CONTAINER_DISTRO_RUNTIME=apple-xpc requires rebuilding with `--features runtime-apple-xpc`"
    )
}

/// The selected runtime backend. Non-default backends are experimental
/// and require the per-invocation `--dev` flag; Apple XPC additionally
/// requires its compile-time feature.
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
        RuntimeBackend::AppleXpc => apple_xpc_runtime(),
        RuntimeBackend::DockerCli => Ok(&DOCKER_RUNTIME),
    }
}
