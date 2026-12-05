/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Experimental pure-Rust XPC transport for Apple's container API server.
//!
//! This is a hybrid experiment on top of the portable runtime seam: the
//! validated lifecycle and provisioning-exec subset uses XPC directly, while
//! the rest of the full runtime surface delegates to the Apple CLI reference
//! implementation. The wire schema remains upstream's implementation detail,
//! so payload conversion is isolated in `wire`.

mod sys;
mod wire;

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::apple::AppleContainerRuntime;
use super::{
    ContainerRuntime, ExecRequest, RuntimeBackend, RuntimeCapabilities, RuntimeContainerSpec,
};
use crate::container::{ContainerInfo, ImageListEntry};
use sys::{Connection, Object};

/// Pure-Rust XPC transport with CLI fallback for unconverted operations.
#[derive(Debug, Default)]
pub(crate) struct AppleXpcRuntime;

fn route_message(route: &CStr) -> Result<Object> {
    let message = Object::dictionary()?;
    sys::set_string(&message, c"com.apple.container.xpc.route", route.to_str()?)?;
    Ok(message)
}

fn send(connection: &Connection, message: &Object, what: &str) -> Result<Object> {
    connection
        .request(message)
        .with_context(|| format!("{what} failed"))
}

fn start_process(connection: &Connection, container_id: &str, process_id: &str) -> Result<()> {
    let message = route_message(c"containerStartProcess")?;
    sys::set_string(&message, c"id", container_id)?;
    sys::set_string(&message, c"processIdentifier", process_id)?;
    send(connection, &message, "start process")?;
    Ok(())
}

fn numeric_user(user: &str) -> Option<(u32, u32)> {
    let (uid, gid) = user.split_once(':')?;
    Some((uid.parse().ok()?, gid.parse().ok()?))
}

/// Whether the XPC proof of concept can reproduce this exec shape. Anything
/// interactive, ambiguously named, or dependent on env-file/bare-key CLI
/// semantics falls back to the Apple CLI implementation instead.
fn direct_exec_parts(request: &ExecRequest) -> Option<(u32, u32, Vec<String>)> {
    if request.interactive
        || request.tty
        || request.command.is_empty()
        || !request.environment.files.is_empty()
        || request
            .environment
            .vars
            .iter()
            .any(|entry| !entry.contains('='))
    {
        return None;
    }
    let (uid, gid) = numeric_user(request.user.as_deref()?)?;
    Some((uid, gid, request.environment.vars.clone()))
}

impl AppleXpcRuntime {
    fn cli(&self) -> AppleContainerRuntime {
        AppleContainerRuntime
    }

    fn list_wire(&self, filters: &Value) -> Result<Vec<Value>> {
        let connection = Connection::apiserver()?;
        let message = route_message(c"containerList")?;
        sys::set_json(&message, c"listFilters", filters)?;
        let reply = send(&connection, &message, "list containers")?;
        let Some(data) = sys::get_data(&reply, c"containers") else {
            return Ok(Vec::new());
        };
        serde_json::from_slice(&data).context("failed to parse XPC container list payload")
    }

    fn get_wire(&self, id: &str) -> Result<Value> {
        self.list_wire(&wire::list_id_filters(id))?
            .into_iter()
            .next()
            .with_context(|| format!("container `{id}` not found over XPC"))
    }

    fn delete_wire(&self, id: &str, force: bool) -> Result<()> {
        let connection = Connection::apiserver()?;
        let message = route_message(c"containerDelete")?;
        sys::set_string(&message, c"id", id)?;
        sys::set_bool(&message, c"forceDelete", force);
        send(&connection, &message, "delete container")?;
        Ok(())
    }

    fn exec_direct(
        &self,
        request: &ExecRequest,
        uid: u32,
        gid: u32,
        environment: &[String],
    ) -> Result<i32> {
        let snapshot = self.get_wire(&request.container_id)?;
        if snapshot.get("status").and_then(Value::as_str) != Some("running") {
            bail!("container `{}` is not running", request.container_id);
        }
        let init_process = snapshot
            .pointer("/configuration/initProcess")
            .cloned()
            .filter(Value::is_object)
            .context("container snapshot carried no initProcess object")?;
        let process_config =
            wire::exec_process_config(&init_process, request, uid, gid, environment)?;
        let process_id = wire::random_process_id();
        let connection = Connection::apiserver()?;

        let create = route_message(c"containerCreateProcess")?;
        sys::set_string(&create, c"id", &request.container_id)?;
        sys::set_string(&create, c"processIdentifier", &process_id)?;
        sys::set_json(&create, c"processConfig", &process_config)?;
        // The proof of concept passes the host descriptors directly instead
        // of reproducing upstream's pipe-copying ProcessIO. stdin stays closed.
        sys::set_fd(&create, c"stdout", libc::STDOUT_FILENO);
        sys::set_fd(&create, c"stderr", libc::STDERR_FILENO);
        send(&connection, &create, "create process")?;

        start_process(&connection, &request.container_id, &process_id)?;

        let wait = route_message(c"containerWait")?;
        sys::set_string(&wait, c"id", &request.container_id)?;
        sys::set_string(&wait, c"processIdentifier", &process_id)?;
        let reply = send(&connection, &wait, "wait for process")?;
        let code = sys::get_int64(&reply, c"exitCode");
        i32::try_from(code).context("process exit code did not fit in i32")
    }
}

impl ContainerRuntime for AppleXpcRuntime {
    fn backend(&self) -> RuntimeBackend {
        RuntimeBackend::AppleXpc
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        self.cli().capabilities()
    }

    fn ensure_ready(&self) -> Result<()> {
        self.cli().ensure_ready()
    }

    fn list_containers(&self) -> Result<Vec<ContainerInfo>> {
        self.list_wire(&wire::list_all_filters())?
            .iter()
            .map(wire::snapshot_to_info)
            .collect()
    }

    fn create_distro_container(&self, spec: &RuntimeContainerSpec) -> Result<()> {
        self.cli().create_distro_container(spec)
    }

    fn start_container(&self, id: &str) -> Result<()> {
        let connection = Connection::apiserver()?;
        let bootstrap = route_message(c"containerBootstrap")?;
        sys::set_string(&bootstrap, c"id", id)?;
        let mut dynamic_env = BTreeMap::new();
        if let Ok(sock) = std::env::var("SSH_AUTH_SOCK") {
            dynamic_env.insert("SSH_AUTH_SOCK".to_string(), sock);
        }
        sys::set_json(&bootstrap, c"dynamicEnv", &dynamic_env)?;
        send(&connection, &bootstrap, "bootstrap container")?;
        if let Err(error) = start_process(&connection, id, id) {
            let _ = self.stop_container(id);
            return Err(error);
        }
        Ok(())
    }

    fn stop_container(&self, id: &str) -> Result<()> {
        let connection = Connection::apiserver()?;
        let message = route_message(c"containerStop")?;
        sys::set_string(&message, c"id", id)?;
        sys::set_json(&message, c"stopOptions", &wire::stop_options())?;
        send(&connection, &message, "stop container")?;
        Ok(())
    }

    fn remove_container(&self, id: &str) -> Result<()> {
        self.delete_wire(id, false)
    }

    fn inspect_container(&self, id: &str) -> Result<()> {
        self.cli().inspect_container(id)
    }

    fn exec_command(&self, request: &ExecRequest) -> Result<Command> {
        self.cli().exec_command(request)
    }

    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32> {
        if let Some((uid, gid, environment)) = direct_exec_parts(request) {
            self.exec_direct(request, uid, gid, &environment)
        } else {
            self.cli().exec_noninteractive(request)
        }
    }

    fn copy_out(&self, id: &str, guest_path: &str, destination: &Path) -> Result<()> {
        self.cli().copy_out(id, guest_path, destination)
    }

    fn export_container(&self, id: &str, output: Option<&Path>) -> Result<()> {
        self.cli().export_container(id, output)
    }

    fn list_images(&self) -> Option<Vec<ImageListEntry>> {
        self.cli().list_images()
    }

    fn tag_image(&self, source: &str, target: &str) -> Result<()> {
        self.cli().tag_image(source, target)
    }

    fn untag_image(&self, reference: &str) {
        self.cli().untag_image(reference)
    }

    fn load_image_archive(&self, archive: &Path) -> Result<()> {
        self.cli().load_image_archive(archive)
    }
}

#[cfg(test)]
mod tests {
    use crate::container::GuestEnv;

    use super::*;

    #[test]
    fn direct_exec_requires_precise_noninteractive_shape() {
        let request = ExecRequest::noninteractive("c", Some("0:0"), ["/init", "-u"]);
        assert!(direct_exec_parts(&request).is_some());

        let mut interactive = request.clone();
        interactive.interactive = true;
        assert!(direct_exec_parts(&interactive).is_none());

        let mut bare_env = request.clone();
        bare_env.environment = GuestEnv::vars(["PATH"]);
        assert!(direct_exec_parts(&bare_env).is_none());

        let mut named_user = request.clone();
        named_user.user = Some("root".into());
        assert!(direct_exec_parts(&named_user).is_none());
    }

    #[test]
    fn numeric_user_requires_uid_and_gid() {
        assert_eq!(numeric_user("0:0"), Some((0, 0)));
        assert_eq!(numeric_user("501:20"), Some((501, 20)));
        assert_eq!(numeric_user("0"), None);
        assert_eq!(numeric_user("root"), None);
    }
}
