/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Experimental engine backed by upstream's Swift `ContainerAPIClient`.
//!
//! Swift owns protocol encoding and schema decoding. Rust crosses a narrow
//! JSON C ABI only, keeping memory ownership and the proof-of-concept surface
//! small.

use std::ffi::{CStr, CString, c_char};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::Value;

use super::{ContainerEngine, EngineBackend, ExecRequest};
use crate::container::ContainerInfo;

unsafe extern "C" {
    fn container_engine_bridge_call(request: *const c_char) -> *mut c_char;
    fn container_engine_bridge_free(pointer: *mut c_char);
}

/// Swift `ContainerAPIClient` engine behind `engine-apple-swift`.
#[derive(Debug)]
pub(crate) struct AppleSwiftEngine;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeRequest<'a> {
    operation: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    force: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exec: Option<BridgeExecRequest<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BridgeExecRequest<'a> {
    container_id: &'a str,
    executable: &'a str,
    arguments: &'a [String],
    uid: u32,
    gid: u32,
    environment: &'a [String],
    working_directory: Option<&'a str>,
}

fn take_c_string(pointer: *mut c_char) -> Result<String> {
    if pointer.is_null() {
        bail!("Swift bridge returned no result");
    }
    // SAFETY: the bridge contract returns a NUL-terminated allocation it
    // owns. Copy it before handing the allocation back to the bridge's free
    // entry point exactly once.
    let text = unsafe { CStr::from_ptr(pointer) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: `pointer` is a live bridge allocation and is released once here.
    unsafe { container_engine_bridge_free(pointer) };
    Ok(text)
}

fn parse_text_result(text: &str) -> Result<Value> {
    let envelope: Value =
        serde_json::from_str(text).context("failed to parse Swift bridge JSON")?;
    if envelope.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = envelope
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("Swift bridge failed without an error message");
        bail!(error.to_string());
    }
    Ok(envelope.get("value").cloned().unwrap_or(Value::Null))
}

fn call_bridge(request: BridgeRequest<'_>) -> Result<Value> {
    let payload = serde_json::to_string(&request).context("failed to encode Swift bridge JSON")?;
    let payload = CString::new(payload).context("Swift bridge argument contains NUL")?;
    // SAFETY: `payload` is a valid NUL-terminated string for the call, and the
    // result ownership contract is handled by `take_c_string`.
    let result = unsafe { container_engine_bridge_call(payload.as_ptr()) };
    let text = take_c_string(result)?;
    parse_text_result(&text)
}

fn simple_call(operation: &str, id: &str, force: Option<bool>) -> Result<()> {
    call_bridge(BridgeRequest {
        operation,
        id: Some(id),
        force,
        exec: None,
    })?;
    Ok(())
}

impl ContainerEngine for AppleSwiftEngine {
    fn backend(&self) -> EngineBackend {
        EngineBackend::AppleSwift
    }

    fn list_containers(&self) -> Result<Vec<ContainerInfo>> {
        let value = call_bridge(BridgeRequest {
            operation: "list",
            id: None,
            force: None,
            exec: None,
        })?;
        serde_json::from_value(value).context("failed to decode Swift bridge container list")
    }

    fn start_container(&self, id: &str) -> Result<()> {
        simple_call("start", id, None)
    }

    fn stop_container(&self, id: &str) -> Result<()> {
        simple_call("stop", id, None)
    }

    fn delete_container(&self, id: &str, force: bool) -> Result<()> {
        simple_call("delete", id, Some(force))
    }

    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32> {
        let result = call_bridge(BridgeRequest {
            operation: "exec",
            id: None,
            force: None,
            exec: Some(BridgeExecRequest {
                container_id: &request.container_id,
                executable: &request.executable,
                arguments: &request.arguments,
                uid: request.uid,
                gid: request.gid,
                environment: &request.environment,
                working_directory: request.working_directory.as_deref(),
            }),
        })?;
        let code = result
            .get("exitCode")
            .and_then(Value::as_i64)
            .context("Swift bridge exec result carried no exitCode")?;
        i32::try_from(code).context("process exit code did not fit in i32")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_result_surfaces_bridge_errors() {
        let error = parse_text_result(r#"{"ok":false,"error":"bridge failure"}"#)
            .unwrap_err()
            .to_string();
        assert_eq!(error, "bridge failure");
    }

    #[test]
    fn parse_result_accepts_success_json() {
        assert_eq!(
            parse_text_result(r#"{"ok":true,"value":{"exitCode":7}}"#).unwrap()["exitCode"],
            7
        );
    }

    #[test]
    fn bridge_request_serializes_camel_case_exec() {
        let arguments = vec!["-u".to_string()];
        let environment = vec!["A=1".to_string()];
        let request = BridgeRequest {
            operation: "exec",
            id: None,
            force: None,
            exec: Some(BridgeExecRequest {
                container_id: "container",
                executable: "/init",
                arguments: &arguments,
                uid: 0,
                gid: 0,
                environment: &environment,
                working_directory: Some("/work"),
            }),
        };
        let value = serde_json::to_value(request).unwrap();
        assert_eq!(value["exec"]["containerId"], "container");
        assert_eq!(value["exec"]["workingDirectory"], "/work");
        assert!(value.get("id").is_none());
    }
}
