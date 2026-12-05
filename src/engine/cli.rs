/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! CLI-backed [`ContainerEngine`] implementation.

use super::{ContainerEngine, EngineBackend, ExecRequest};
use crate::container::{ContainerInfo, container_cmd, json_output};
use anyhow::{Context, Result, bail};
use std::process::{Command, Stdio};

/// Engine that composes operations from the `container` executable.
#[derive(Debug)]
pub(crate) struct CliEngine;

fn quiet_status(command: &mut Command, what: String) -> Result<()> {
    let status = command
        .stdout(Stdio::null())
        .status()
        .with_context(|| format!("failed to run `{what}`"))?;
    if !status.success() {
        bail!("`{what}` exited with {status}");
    }
    Ok(())
}

fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

fn exec_args(request: &ExecRequest) -> Vec<String> {
    let mut args = vec![
        "exec".to_string(),
        "--user".to_string(),
        format!("{}:{}", request.uid, request.gid),
    ];
    if let Some(directory) = &request.working_directory {
        args.push("--workdir".to_string());
        args.push(directory.clone());
    }
    for entry in &request.environment {
        args.push("--env".to_string());
        args.push(entry.clone());
    }
    args.push(request.container_id.clone());
    args.push(request.executable.clone());
    args.extend(request.arguments.iter().cloned());
    args
}

impl ContainerEngine for CliEngine {
    fn backend(&self) -> EngineBackend {
        EngineBackend::Cli
    }

    fn list_containers(&self) -> Result<Vec<ContainerInfo>> {
        json_output(&["list", "--all", "--format", "json"])
    }

    fn start_container(&self, id: &str) -> Result<()> {
        quiet_status(
            container_cmd().args(["start", id]),
            format!("container start {id}"),
        )
    }

    fn stop_container(&self, id: &str) -> Result<()> {
        quiet_status(
            container_cmd().args(["stop", id]),
            format!("container stop {id}"),
        )
    }

    fn delete_container(&self, id: &str, force: bool) -> Result<()> {
        let mut command = container_cmd();
        command.arg("delete");
        if force {
            command.arg("--force");
        }
        command.arg(id);
        quiet_status(&mut command, format!("container delete {id}"))
    }

    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32> {
        let args = exec_args(request);
        let what = format!("container {}", args.join(" "));
        let status = container_cmd()
            .args(args.iter().map(String::as_str))
            .status()
            .with_context(|| format!("failed to run `{what}`"))?;
        Ok(exit_code(status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;

    fn request() -> ExecRequest {
        ExecRequest {
            container_id: "c1".into(),
            executable: "/bin/sh".into(),
            arguments: vec!["-c".into(), "echo hi".into()],
            uid: 501,
            gid: 20,
            environment: vec!["A=1".into(), "B=two words".into()],
            working_directory: Some("/work".into()),
        }
    }

    #[test]
    fn exec_args_match_cli_shape() {
        assert_eq!(
            exec_args(&request()),
            [
                "exec",
                "--user",
                "501:20",
                "--workdir",
                "/work",
                "--env",
                "A=1",
                "--env",
                "B=two words",
                "c1",
                "/bin/sh",
                "-c",
                "echo hi",
            ]
        );
    }

    #[test]
    fn root_exec_has_no_optional_fields() {
        let request = ExecRequest::root("c1", "/init".into(), vec!["-u".into()]);
        assert_eq!(request.uid, 0);
        assert_eq!(request.gid, 0);
        assert!(request.environment.is_empty());
        assert_eq!(request.working_directory, None);
    }

    #[test]
    fn exit_code_uses_shell_signal_convention() {
        assert_eq!(exit_code(std::process::ExitStatus::from_raw(2 << 8)), 2);
        #[cfg(unix)]
        assert_eq!(exit_code(std::process::ExitStatus::from_raw(9)), 137);
    }
}
