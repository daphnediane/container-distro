/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Apple `container` CLI implementation of the portable runtime seam.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use super::{
    ContainerPrivilege, ContainerRuntime, ExecRequest, RuntimeBackend, RuntimeCapabilities,
    RuntimeContainerSpec,
};
use crate::container::{self, ContainerInfo, ImageListEntry, container_cmd};

/// Apple `container` CLI runtime.
#[derive(Debug, Default)]
pub struct AppleContainerRuntime;

/// Apple CLI argv for the semantic container spec. This is the exact
/// argument shape distro creation used before the runtime seam existed;
/// keeping it here makes the backend translation explicit and testable.
pub(crate) fn create_args(spec: &RuntimeContainerSpec) -> Vec<String> {
    let mut args: Vec<String> = ["create", "--name", &spec.runtime_id]
        .map(String::from)
        .to_vec();
    let mut push = |key: &str, value: String| {
        args.push(key.to_string());
        args.push(value);
    };
    for (key, value) in &spec.labels {
        push("--label", format!("{key}={value}"));
    }
    push("--entrypoint", spec.entrypoint.clone());
    for mount in &spec.mounts {
        push("--volume", mount.to_string());
    }
    for publish in &spec.publish {
        push("--publish", publish.to_string());
    }
    if let Some(network) = &spec.network {
        push("--network", network.clone());
    }
    push("--cpus", spec.cpus.to_string());
    push("--memory", spec.memory.clone());
    // `container` auto-enables Rosetta when the platform is amd64 on an
    // arm64 host — no `--rosetta` needed (and it would error elsewhere).
    push("--arch", spec.arch.as_str().into());
    if spec.privilege == ContainerPrivilege::Full {
        push("--cap-add", "ALL".into());
        push("--masked-path", "NONE".into());
        push("--read-only-path", "NONE".into());
    }
    for (key, value) in &spec.environment {
        push("--env", format!("{key}={value}"));
    }
    if spec.ssh_agent {
        args.push("--ssh".into());
    }
    args.push(spec.image.clone());
    args
}

fn run_status(args: &[&str], quiet: bool) -> Result<()> {
    let mut command = container_cmd();
    command.args(args);
    if quiet {
        command.stdout(Stdio::null());
    }
    let status = command
        .status()
        .with_context(|| format!("failed to run `container {}`", args.join(" ")))?;
    if !status.success() {
        bail!("`container {}` exited with {status}", args.join(" "));
    }
    Ok(())
}

impl ContainerRuntime for AppleContainerRuntime {
    fn backend(&self) -> RuntimeBackend {
        RuntimeBackend::AppleContainer
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities {
            persistent_stopped_containers: true,
            external_mutable_rootfs: true,
            privileged_init: true,
            bind_mounts: true,
            publish_ports: true,
            ssh_agent_forwarding: true,
            tty_exec: true,
            copy_out: true,
            export: true,
            image_load: true,
        }
    }

    fn ensure_ready(&self) -> Result<()> {
        container::ensure_started()
    }

    fn list_containers(&self) -> Result<Vec<ContainerInfo>> {
        container::json_output(&["list", "--all", "--format", "json"])
    }

    fn create_distro_container(&self, spec: &RuntimeContainerSpec) -> Result<()> {
        let args = create_args(spec);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run_status(&args, true)
    }

    fn start_container(&self, id: &str) -> Result<()> {
        run_status(&["start", id], true)
    }

    fn stop_container(&self, id: &str) -> Result<()> {
        run_status(&["stop", id], true)
    }

    fn remove_container(&self, id: &str) -> Result<()> {
        run_status(&["delete", id], true)
    }

    fn inspect_container(&self, id: &str) -> Result<()> {
        run_status(&["inspect", id], false)
    }

    fn exec_command(&self, request: &ExecRequest) -> Result<Command> {
        let mut command = container_cmd();
        command.arg("exec");
        if request.interactive {
            command.arg("-i");
        }
        if request.tty {
            command.arg("-t");
        }
        if let Some(user) = &request.user {
            command.args(["--user", user]);
        }
        if let Some(workdir) = &request.workdir {
            command.args(["--workdir", workdir]);
        }
        request.environment.push_args(&mut command, "--env");
        command.arg(&request.container_id);
        command.args(&request.command);
        Ok(command)
    }

    fn exec_noninteractive(&self, request: &ExecRequest) -> Result<i32> {
        let status = self
            .exec_command(request)?
            .status()
            .with_context(|| format!("failed to exec in `{}`", request.container_id))?;
        Ok(status.code().unwrap_or(1))
    }

    fn copy_out(&self, id: &str, guest_path: &str, destination: &Path) -> Result<()> {
        let output = container_cmd()
            .arg("cp")
            .arg(format!("{id}:{guest_path}"))
            .arg(destination)
            .output()?;
        if !output.status.success() {
            bail!(
                "container cp {guest_path}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    }

    fn export_container(&self, id: &str, output: Option<&Path>) -> Result<()> {
        let mut args = vec!["export".to_string(), id.to_string()];
        if let Some(output) = output {
            args.push("--output".into());
            args.push(output.to_string_lossy().into_owned());
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run_status(&args, false)
    }

    fn list_images(&self) -> Option<Vec<ImageListEntry>> {
        let output = container_cmd()
            .args(["image", "list", "--format", "json"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| serde_json::from_slice(&output.stdout).ok())?
    }

    fn tag_image(&self, source: &str, target: &str) -> Result<()> {
        run_status(&["image", "tag", source, target], true)
    }

    fn untag_image(&self, reference: &str) {
        let _ = container_cmd()
            .args(["image", "delete", reference])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn load_image_archive(&self, archive: &Path) -> Result<()> {
        let status = container_cmd()
            .args(["image", "load", "-i"])
            .arg(archive)
            .status()
            .context("failed to run `container image load`")?;
        if !status.success() {
            bail!("`container image load` exited with {status}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::container::GuestEnv;
    use crate::distro::spec::{Arch, MountSpec, PublishSpec};

    use super::*;

    fn spec() -> RuntimeContainerSpec {
        RuntimeContainerSpec {
            runtime_id: "d1-abcd12".into(),
            logical_name: "d1".into(),
            image: "alpine:latest".into(),
            arch: Arch::Arm64,
            labels: vec![("x.label".into(), "d1".into())],
            entrypoint: "/sbin.distro/init".into(),
            mounts: vec![
                "/assets:/sbin.distro:ro".parse::<MountSpec>().unwrap(),
                "/Users/u:/Users/u".parse::<MountSpec>().unwrap(),
            ],
            publish: vec![PublishSpec {
                host_ip: "127.0.0.1".into(),
                host_port: 8080,
                guest_port: 80,
                proto: "tcp".into(),
            }],
            network: Some("none".into()),
            cpus: 4,
            memory: "4G".into(),
            environment: vec![("CONTAINER_MACHINE_ID".into(), "d1".into())],
            ssh_agent: true,
            privilege: ContainerPrivilege::Full,
        }
    }

    #[test]
    fn create_args_preserve_apple_shape() {
        let args = create_args(&spec());
        assert_eq!(args[0..3], ["create", "--name", "d1-abcd12"]);
        assert!(args.windows(2).any(|w| w == ["--cap-add", "ALL"]));
        assert!(args.windows(2).any(|w| w == ["--arch", "arm64"]));
        assert!(args.iter().any(|a| a == "--ssh"));
        assert_eq!(args.last().unwrap(), "alpine:latest");
    }

    #[test]
    fn exec_command_is_argv_exact() {
        let runtime = AppleContainerRuntime;
        let request = ExecRequest {
            container_id: "d1-abcd12".into(),
            user: Some("0:0".into()),
            workdir: Some("/x y".into()),
            environment: GuestEnv::vars(["A=b c"]),
            command: vec!["printf".into(), "%s:".into(), "a b".into()],
            interactive: true,
            tty: true,
        };
        let command = runtime.exec_command(&request).unwrap();
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "exec",
                "-i",
                "-t",
                "--user",
                "0:0",
                "--workdir",
                "/x y",
                "--env",
                "A=b c",
                "d1-abcd12",
                "printf",
                "%s:",
                "a b"
            ]
        );
    }

    #[test]
    fn labels_are_ordered_deterministically() {
        let mut spec = spec();
        spec.labels.push(("a.label".into(), "first".into()));
        spec.labels.sort();
        let mut seen = BTreeMap::new();
        for pair in create_args(&spec).windows(2) {
            if pair[0] == "--label" {
                let (key, value) = pair[1].split_once('=').unwrap();
                seen.insert(key.to_string(), value.to_string());
            }
        }
        assert_eq!(seen.get("a.label").unwrap(), "first");
    }
}
