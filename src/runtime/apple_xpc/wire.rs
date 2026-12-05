/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Wire-schema adapters for Apple's undocumented container XPC payloads.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::container::ContainerInfo;
use crate::runtime::ExecRequest;

/// Seconds between the Unix epoch and Foundation's 2001-01-01 reference date.
const APPLE_REFERENCE_UNIX_SECONDS: i64 = 978_307_200;

/// The filter matching `container list --all`: every status, but not
/// machine or cluster plugin implementation containers.
pub(crate) fn list_all_filters() -> Value {
    json!({
        "ids": [],
        "labels": {
            "com.apple.container.plugin": "^(?!(?:machine|cluster)$)"
        }
    })
}

/// The exact-id filter upstream's `ContainerClient.get` uses.
pub(crate) fn list_id_filters(id: &str) -> Value {
    json!({
        "ids": [id],
        "labels": {}
    })
}

/// `ContainerStopOptions.default` as encoded by Foundation's JSONEncoder.
pub(crate) fn stop_options() -> Value {
    json!({
        "timeoutInSeconds": 5
    })
}

/// Convert one wire `ContainerSnapshot` into the CLI-shaped `ContainerInfo`.
///
/// The XPC payload stores runtime state beside `configuration`, while the
/// CLI's `ManagedContainer` nests it under `status`. Foundation also emits
/// dates as seconds since 2001-01-01 rather than ISO-8601 strings.
pub(crate) fn snapshot_to_info(raw: &Value) -> Result<ContainerInfo> {
    let mut configuration = raw
        .get("configuration")
        .cloned()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if let Some(seconds) = configuration.get("creationDate").and_then(Value::as_f64)
        && let Some(object) = configuration.as_object_mut()
    {
        object.insert(
            "creationDate".into(),
            Value::String(iso_from_apple_reference(seconds)),
        );
    }

    let networks = raw
        .get("networks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|network| {
            let address = network
                .get("ipv4Address")
                .or_else(|| network.get("address"))
                .cloned()
                .unwrap_or(Value::Null);
            json!({ "ipv4Address": address })
        })
        .collect::<Vec<_>>();

    let mut status = json!({
        "state": raw.get("status").cloned().unwrap_or(Value::Null),
        "networks": networks,
    });
    if let Some(seconds) = raw.get("startedDate").and_then(Value::as_f64)
        && let Some(object) = status.as_object_mut()
    {
        object.insert(
            "startedDate".into(),
            Value::String(iso_from_apple_reference(seconds)),
        );
    }

    Ok(serde_json::from_value(json!({
        "configuration": configuration,
        "status": status,
    }))?)
}

/// Clone the container's raw `initProcess` configuration and mutate the
/// fields CLI exec replaces. Unknown fields survive verbatim.
pub(crate) fn exec_process_config(
    init_process: &Value,
    request: &ExecRequest,
    uid: u32,
    gid: u32,
    extra_environment: &[String],
) -> Result<Value> {
    let Some((executable, arguments)) = request.command.split_first() else {
        bail!("exec request carried no command");
    };
    let mut config = init_process.clone();
    let Some(object) = config.as_object_mut() else {
        bail!("container initProcess is not a JSON object");
    };
    object.insert("executable".into(), executable.clone().into());
    object.insert(
        "arguments".into(),
        arguments.iter().map(|s| Value::String(s.clone())).collect(),
    );
    object.insert("terminal".into(), false.into());
    if !extra_environment.is_empty() {
        if !object.contains_key("environment") {
            object.insert("environment".into(), json!([]));
        }
        let Some(environment) = object.get_mut("environment").and_then(Value::as_array_mut) else {
            bail!("container initProcess environment is not a JSON array");
        };
        environment.extend(
            extra_environment
                .iter()
                .map(|entry| Value::String(entry.clone())),
        );
    }
    if let Some(directory) = &request.workdir {
        object.insert("workingDirectory".into(), directory.clone().into());
    }
    object.insert(
        "user".into(),
        json!({
            "id": {
                "uid": uid,
                "gid": gid,
            }
        }),
    );
    Ok(config)
}

/// A lowercase RFC 4122 version-4 UUID, matching upstream's process ids.
pub(crate) fn random_process_id() -> String {
    let mut bytes = [0u8; 16];
    // SAFETY: arc4random_buf fills the buffer and cannot fail.
    unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn iso_from_apple_reference(seconds_since_reference: f64) -> String {
    iso_from_unix(APPLE_REFERENCE_UNIX_SECONDS + seconds_since_reference as i64)
}

fn iso_from_unix(epoch: i64) -> String {
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    // SAFETY: `tm` is a valid out parameter and `epoch` is passed by value.
    unsafe { libc::gmtime_r(&epoch, &mut tm) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_match_cli_and_get_shapes() {
        assert_eq!(
            list_all_filters(),
            json!({
                "ids": [],
                "labels": {
                    "com.apple.container.plugin": "^(?!(?:machine|cluster)$)"
                }
            })
        );
        assert_eq!(
            list_id_filters("abc"),
            json!({"ids": ["abc"], "labels": {}})
        );
    }

    #[test]
    fn stop_options_match_upstream_default() {
        assert_eq!(stop_options(), json!({"timeoutInSeconds": 5}));
    }

    #[test]
    fn snapshot_fixture_converts_to_cli_shape() {
        let raw: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/apple-xpc-snapshot.json"
        ))
        .unwrap();
        let info = snapshot_to_info(&raw).unwrap();
        assert_eq!(info.id(), "fixture-id");
        assert_eq!(info.status.state, "running");
        assert_eq!(info.ipv4(), Some("192.168.64.30"));
        assert_eq!(
            info.configuration.creation_date.as_deref(),
            Some("2026-12-04T03:07:14Z")
        );
    }

    #[test]
    fn apple_reference_date_converts_to_unix_epoch() {
        assert_eq!(iso_from_apple_reference(0.0), "2001-01-01T00:00:00Z");
    }

    #[test]
    fn exec_config_preserves_unknown_fields_and_replaces_cli_fields() {
        let init = json!({
            "executable": "/init",
            "arguments": ["--original"],
            "environment": ["PATH=/bin"],
            "workingDirectory": "/",
            "terminal": true,
            "user": {"raw": {"userString": "root"}},
            "supplementalGroups": [1],
            "futureField": {"keep": true}
        });
        let request = ExecRequest {
            container_id: "c".into(),
            user: Some("501:20".into()),
            workdir: Some("/work".into()),
            environment: crate::container::GuestEnv::default(),
            command: vec!["/bin/echo".into(), "hello".into()],
            interactive: false,
            tty: false,
        };
        let config = exec_process_config(&init, &request, 501, 20, &["A=1".to_string()]).unwrap();
        assert_eq!(config["executable"], "/bin/echo");
        assert_eq!(config["arguments"], json!(["hello"]));
        assert_eq!(config["terminal"], false);
        assert_eq!(config["environment"], json!(["PATH=/bin", "A=1"]));
        assert_eq!(config["workingDirectory"], "/work");
        assert_eq!(config["user"], json!({"id": {"uid": 501, "gid": 20}}));
        assert_eq!(config["supplementalGroups"], json!([1]));
        assert_eq!(config["futureField"], json!({"keep": true}));
    }

    #[test]
    fn process_ids_are_lowercase_version_four_uuids() {
        let id = random_process_id();
        assert_eq!(id.len(), 36);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
        assert_eq!(id.as_bytes()[14], b'4');
        assert!(matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
    }
}
