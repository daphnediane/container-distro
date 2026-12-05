/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Experimental pure-Rust client for Apple's container API server.
//!
//! This backend deliberately implements only the lifecycle proof-of-concept
//! surface. The wire schema is upstream's implementation detail, so every
//! payload conversion is isolated in `wire` for comparison against the CLI.

mod sys;
mod wire;

use std::collections::BTreeMap;
use std::ffi::CStr;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{ContainerEngine, EngineBackend, ExecRequest};
use crate::container::ContainerInfo;
use sys::{Connection, Object};

/// Pure-Rust XPC engine behind `engine-apple-xpc`.
#[derive(Debug)]
pub(crate) struct AppleXpcEngine;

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

impl AppleXpcEngine {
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
}

impl ContainerEngine for AppleXpcEngine {
    fn backend(&self) -> EngineBackend {
        EngineBackend::AppleXpc
    }

    fn list_containers(&self) -> Result<Vec<ContainerInfo>> {
        self.list_wire(&wire::list_all_filters())?
            .iter()
            .map(wire::snapshot_to_info)
            .collect()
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

    fn delete_container(&self, id: &str, force: bool) -> Result<()> {
        let connection = Connection::apiserver()?;
        let message = route_message(c"containerDelete")?;
        sys::set_string(&message, c"id", id)?;
        sys::set_bool(&message, c"forceDelete", force);
        send(&connection, &message, "delete container")?;
        Ok(())
    }

    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32> {
        let snapshot = self.get_wire(&request.container_id)?;
        if snapshot.get("status").and_then(Value::as_str) != Some("running") {
            bail!("container `{}` is not running", request.container_id);
        }
        let init_process = snapshot
            .pointer("/configuration/initProcess")
            .cloned()
            .filter(Value::is_object)
            .context("container snapshot carried no initProcess object")?;
        let process_config = wire::exec_process_config(&init_process, request)?;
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
