/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Experimental Docker CLI implementation of the runtime seam.
//!
//! This backend is deliberately conservative. It implements ordinary
//! container and image operations, but it does not claim Apple's external
//! mutable-rootfs model or SSH-agent forwarding yet.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::container::{
    ContainerConfig, ContainerInfo, ContainerStatus, ImageInfo, ImageListConfig, ImageListEntry,
    ImageUserConfig, ImageVariant, ImageVariantConfig, MountInfo, NetworkAttachment, NetworkStatus,
    Platform, PublishedPort, Resources,
};
use crate::naming::state_dir;

use super::{
    ContainerPrivilege, ContainerRuntime, ExecRequest, RuntimeBackend, RuntimeCapabilities,
    RuntimeContainerSpec,
};

/// Docker CLI runtime.
#[derive(Debug, Default)]
pub struct DockerCliRuntime;

fn normalized_path(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_lowercase()
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    let a = normalized_path(a);
    let b = normalized_path(b);
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

/// Whether a read-write bind would expose the host-trusted journal
/// state into the guest. Local Docker Desktop for macOS has been
/// observed enforcing `uchg` through bind mounts, but that is best-effort
/// footgun mitigation rather than a portable Docker security guarantee.
fn exposes_state(mount: &crate::distro::spec::MountSpec) -> bool {
    if mount.read_only {
        return false;
    }
    let Ok(state) = state_dir() else {
        // If the trusted state location cannot be resolved, do not
        // guess that an rw share is safe.
        return true;
    };
    paths_overlap(Path::new(&mount.source), &state)
}

fn docker_cmd() -> Command {
    Command::new("docker")
}

fn run_status(args: &[String], quiet: bool) -> Result<()> {
    let what = format!("docker {}", args.join(" "));
    let mut command = docker_cmd();
    command.args(args);
    if quiet {
        command.stdout(Stdio::null());
    }
    let status = command
        .status()
        .with_context(|| format!("failed to run `{what}`"))?;
    if !status.success() {
        bail!("`{what}` exited with {status}");
    }
    Ok(())
}

fn output(args: &[&str]) -> Result<std::process::Output> {
    let what = format!("docker {}", args.join(" "));
    let output = docker_cmd()
        .args(args)
        .output()
        .with_context(|| format!("failed to run `{what}`"))?;
    if !output.status.success() {
        bail!(
            "`{what}` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output)
}

/// Docker CLI argv for the semantic container spec.
///
/// Unlike Apple's backend, unsupported mount/SSH semantics are errors:
/// silently dropping `nosuid`-style hardening or credential forwarding
/// would make the resulting distro materially different from the spec.
pub(crate) fn create_args(spec: &RuntimeContainerSpec) -> Result<Vec<String>> {
    if spec.ssh_agent {
        bail!("the experimental Docker runtime does not support SSH agent forwarding yet");
    }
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
        if !mount.options.is_empty() {
            bail!(
                "the experimental Docker runtime does not support guest mount options on `{}`",
                mount.target
            );
        }
        let mut value = format!("{}:{}", mount.source, mount.target);
        if mount.read_only {
            value.push_str(":ro");
        }
        push("--volume", value);
    }
    for publish in &spec.publish {
        push("--publish", publish.to_string());
    }
    if let Some(network) = &spec.network {
        push("--network", network.clone());
    }
    push("--cpus", spec.cpus.to_string());
    push("--memory", spec.memory.clone());
    push("--platform", format!("linux/{}", spec.arch.as_str()));
    if spec.privilege == ContainerPrivilege::Full {
        push("--cap-add", "ALL".into());
    }
    for (key, value) in &spec.environment {
        push("--env", format!("{key}={value}"));
    }
    args.push(spec.image.clone());
    Ok(args)
}

fn string_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str()
}

fn string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    value
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|v| (key.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn mount_info(value: &Value) -> Option<MountInfo> {
    Some(MountInfo {
        source: value.get("Source")?.as_str()?.to_string(),
        destination: value.get("Destination")?.as_str()?.to_string(),
        options: vec![
            if value.get("RW").and_then(Value::as_bool).unwrap_or(true) {
                "rw"
            } else {
                "ro"
            }
            .to_string(),
        ],
    })
}

fn published_ports(value: &Value) -> Vec<PublishedPort> {
    let Some(bindings) = value
        .get("HostConfig")
        .and_then(|h| h.get("PortBindings"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut ports = Vec::new();
    for (container_spec, entries) in bindings {
        let Some((port, proto)) = container_spec.split_once('/') else {
            continue;
        };
        let Ok(container_port) = port.parse::<u16>() else {
            continue;
        };
        for entry in entries.as_array().into_iter().flatten() {
            let Ok(host_port) = entry
                .get("HostPort")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .parse::<u16>()
            else {
                continue;
            };
            ports.push(PublishedPort {
                host_address: entry
                    .get("HostIp")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                host_port,
                container_port,
                proto: Some(proto.to_string()),
            });
        }
    }
    ports
}

fn network_attachments(value: &Value) -> Vec<NetworkAttachment> {
    if string_at(value, &["HostConfig", "NetworkMode"]) == Some("none") {
        return Vec::new();
    }
    value
        .get("NetworkSettings")
        .and_then(|n| n.get("Networks"))
        .and_then(Value::as_object)
        .map(|networks| {
            networks
                .keys()
                .map(|name| {
                    // Docker calls the default attachment `bridge`; the
                    // distro spec treats the runtime default as `None`.
                    let name = if name == "bridge" { "default" } else { name };
                    NetworkAttachment {
                        network: name.to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn network_status(value: &Value) -> Vec<NetworkStatus> {
    value
        .get("NetworkSettings")
        .and_then(|n| n.get("Networks"))
        .and_then(Value::as_object)
        .map(|networks| {
            networks
                .values()
                .filter_map(|network| {
                    network
                        .get("IPAddress")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(|address| NetworkStatus {
                            ipv4_address: Some(address.to_string()),
                        })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Adapt one `docker inspect` object into the transitional semantic
/// container shape distro code consumes.
fn adapt_container(value: &Value) -> Option<ContainerInfo> {
    let name = string_at(value, &["Name"])?
        .trim_start_matches('/')
        .to_string();
    let environment = value
        .get("Config")
        .and_then(|c| c.get("Env"))
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let host_config = value.get("HostConfig");
    let nano_cpus = ["NanoCPUs", "NanoCpus"]
        .iter()
        .find_map(|key| host_config.and_then(|h| h.get(*key)))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let memory = value
        .get("HostConfig")
        .and_then(|h| h.get("Memory"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let platform = value
        .get("ImageManifestDescriptor")
        .and_then(|d| d.get("platform"))
        .and_then(|p| {
            Some(Platform {
                os: p.get("os")?.as_str()?.to_string(),
                architecture: p.get("architecture")?.as_str()?.to_string(),
            })
        });
    Some(ContainerInfo {
        configuration: ContainerConfig {
            id: name,
            labels: string_map(value.get("Config").and_then(|c| c.get("Labels"))),
            mounts: value
                .get("Mounts")
                .and_then(Value::as_array)
                .map(|mounts| mounts.iter().filter_map(mount_info).collect())
                .unwrap_or_default(),
            published_ports: published_ports(value),
            networks: network_attachments(value),
            ssh: environment
                .lines()
                .any(|line| line.starts_with("SSH_AUTH_SOCK=")),
            resources: Some(Resources {
                cpus: (nano_cpus > 0).then_some(nano_cpus / 1_000_000_000),
                memory_in_bytes: (memory > 0).then_some(memory),
            }),
            image: string_at(value, &["Config", "Image"]).map(|reference| ImageInfo {
                reference: reference.to_string(),
            }),
            platform,
            creation_date: string_at(value, &["Created"]).map(str::to_string),
        },
        status: ContainerStatus {
            state: string_at(value, &["State", "Status"])
                .unwrap_or_default()
                .to_string(),
            networks: network_status(value),
        },
    })
}

fn parse_size(text: &str) -> i64 {
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let number = text[..split].trim().parse::<f64>().unwrap_or(0.0);
    let scale = match text[split..].trim().to_ascii_uppercase().as_str() {
        "KB" | "KIB" => 1_000.0,
        "MB" | "MIB" => 1_000_000.0,
        "GB" | "GIB" => 1_000_000_000.0,
        "TB" | "TIB" => 1_000_000_000_000.0,
        _ => 1.0,
    };
    (number * scale) as i64
}

fn adapt_image(reference: &str, inspect: &Value) -> ImageListEntry {
    let labels = inspect
        .get("Config")
        .and_then(|c| c.get("Labels"))
        .map(|v| string_map(Some(v)))
        .unwrap_or_default();
    let size = inspect
        .get("Size")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    ImageListEntry {
        configuration: ImageListConfig {
            name: reference.to_string(),
            creation_date: inspect
                .get("Created")
                .and_then(Value::as_str)
                .map(str::to_string),
        },
        variants: vec![ImageVariant {
            config: Some(ImageVariantConfig {
                config: Some(ImageUserConfig { labels }),
            }),
            size,
        }],
    }
}

impl ContainerRuntime for DockerCliRuntime {
    fn backend(&self) -> RuntimeBackend {
        RuntimeBackend::DockerCli
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities {
            persistent_stopped_containers: true,
            external_mutable_rootfs: false,
            privileged_init: true,
            bind_mounts: true,
            publish_ports: true,
            ssh_agent_forwarding: false,
            tty_exec: true,
            copy_out: true,
            export: true,
            image_load: true,
        }
    }

    fn ensure_ready(&self) -> Result<()> {
        let out = docker_cmd()
            .args(["info", "--format", "json"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("failed to run `docker info`")?;
        if !out.success() {
            bail!("Docker is not ready; start Docker or select a running Docker context");
        }
        Ok(())
    }

    fn list_containers(&self) -> Result<Vec<ContainerInfo>> {
        let listing = output(&["ps", "-aq", "--no-trunc"])?;
        let listing_text = String::from_utf8_lossy(&listing.stdout);
        let ids: Vec<&str> = listing_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec!["inspect"];
        args.extend(ids);
        let inspected = output(&args)?;
        let values: Vec<Value> = serde_json::from_slice(&inspected.stdout)
            .context("failed to parse `docker inspect` output")?;
        Ok(values.iter().filter_map(adapt_container).collect())
    }

    fn create_distro_container(&self, spec: &RuntimeContainerSpec) -> Result<()> {
        for mount in &spec.mounts {
            if exposes_state(mount) {
                eprintln!(
                    "container-distro: warning: Docker rw mount `{}` exposes container-distro state; \
                     macOS uchg is best-effort footgun protection, not a portable security boundary",
                    mount.source
                );
            }
        }
        let args = create_args(spec)?;
        run_status(&args, true)
    }

    fn start_container(&self, id: &str) -> Result<()> {
        run_status(&["start".into(), id.into()], true)
    }

    fn stop_container(&self, id: &str) -> Result<()> {
        run_status(&["stop".into(), id.into()], true)
    }

    fn remove_container(&self, id: &str) -> Result<()> {
        run_status(&["rm".into(), id.into()], true)
    }

    fn inspect_container(&self, id: &str) -> Result<()> {
        run_status(&["inspect".into(), id.into()], false)
    }

    fn exec_command(&self, request: &ExecRequest) -> Result<Command> {
        let mut command = docker_cmd();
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
        let out = docker_cmd()
            .arg("cp")
            .arg(format!("{id}:{guest_path}"))
            .arg(destination)
            .output()?;
        if !out.status.success() {
            bail!(
                "docker cp {guest_path}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(())
    }

    fn export_container(&self, id: &str, output_path: Option<&Path>) -> Result<()> {
        let mut args = vec!["export".to_string()];
        if let Some(output_path) = output_path {
            args.push("--output".into());
            args.push(output_path.to_string_lossy().into_owned());
        }
        args.push(id.to_string());
        run_status(&args, false)
    }

    fn list_images(&self) -> Option<Vec<ImageListEntry>> {
        let listing = output(&["image", "ls", "--format", "{{json .}}"]).ok()?;
        let mut images = Vec::new();
        for line in String::from_utf8_lossy(&listing.stdout).lines() {
            let row: Value = serde_json::from_str(line).ok()?;
            let repository = row.get("Repository").and_then(Value::as_str)?;
            let tag = row.get("Tag").and_then(Value::as_str)?;
            if repository == "<none>" || tag == "<none>" {
                continue;
            }
            let reference = format!("{repository}:{tag}");
            let inspected = output(&["image", "inspect", &reference]).ok()?;
            let values: Vec<Value> = serde_json::from_slice(&inspected.stdout).ok()?;
            if let Some(value) = values.first() {
                let mut image = adapt_image(&reference, value);
                if image.variants.first().is_some_and(|v| v.size == 0)
                    && let Some(size) = row.get("Size").and_then(Value::as_str)
                {
                    image.variants[0].size = parse_size(size);
                }
                images.push(image);
            }
        }
        Some(images)
    }

    fn tag_image(&self, source: &str, target: &str) -> Result<()> {
        run_status(
            &["image".into(), "tag".into(), source.into(), target.into()],
            true,
        )
    }

    fn untag_image(&self, reference: &str) {
        let _ = docker_cmd()
            .args(["image", "rm", reference])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    fn load_image_archive(&self, archive: &Path) -> Result<()> {
        run_status(
            &[
                "image".into(),
                "load".into(),
                "-i".into(),
                archive.to_string_lossy().into_owned(),
            ],
            false,
        )
    }

    fn image_exists(&self, reference: &str) -> Result<bool> {
        let status = docker_cmd()
            .args(["image", "inspect", reference])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("failed to run `docker image inspect`")?;
        Ok(status.success())
    }

    fn commit_container(&self, id: &str, reference: &str) -> Result<()> {
        run_status(&["commit".into(), id.into(), reference.into()], true)
    }
}

#[cfg(test)]
mod tests {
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
            mounts: vec!["/assets:/sbin.distro:ro".parse::<MountSpec>().unwrap()],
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
            ssh_agent: false,
            privilege: ContainerPrivilege::Full,
        }
    }

    #[test]
    fn docker_create_translates_semantic_spec() {
        let args = create_args(&spec()).unwrap();
        assert!(args.windows(2).any(|w| w == ["--platform", "linux/arm64"]));
        assert!(args.windows(2).any(|w| w == ["--cap-add", "ALL"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["--volume", "/assets:/sbin.distro:ro"])
        );
        assert_eq!(args.last().unwrap(), "alpine:latest");
    }

    #[test]
    fn docker_create_rejects_ssh_until_explicitly_supported() {
        let mut spec = spec();
        spec.ssh_agent = true;
        assert!(create_args(&spec).is_err());
    }

    #[test]
    fn docker_create_allows_rw_mount_exposing_state() {
        let home = std::env::var_os("HOME").unwrap();
        let mut spec = spec();
        spec.mounts.push(crate::distro::spec::MountSpec {
            source: home.to_string_lossy().into_owned(),
            target: home.to_string_lossy().into_owned(),
            read_only: false,
            options: Vec::new(),
        });
        assert!(exposes_state(spec.mounts.last().unwrap()));
        assert!(create_args(&spec).is_ok());
    }

    #[test]
    fn docker_exec_command_shape() {
        let request = ExecRequest {
            container_id: "d1".into(),
            user: Some("1000:1000".into()),
            workdir: Some("/x".into()),
            environment: GuestEnv::vars(["A=1"]),
            command: vec!["echo".into(), "hi there".into()],
            interactive: true,
            tty: true,
        };
        let command = DockerCliRuntime.exec_command(&request).unwrap();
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
                "1000:1000",
                "--workdir",
                "/x",
                "--env",
                "A=1",
                "d1",
                "echo",
                "hi there"
            ]
        );
    }

    #[test]
    fn adapts_docker_inspect_container() {
        let value = serde_json::json!({
            "Name": "/d1-abcd12",
            "Created": "2026-01-01T00:00:00Z",
            "Config": {
                "Image": "alpine:latest",
                "Labels": {"io.github.daphnediane.container-distro.distro": "d1"},
                "Env": ["PATH=/bin", "SSH_AUTH_SOCK=/sock"]
            },
            "HostConfig": {
                "NetworkMode": "bridge",
                "NanoCPUs": 4_000_000_000u64,
                "Memory": 4_000_000_000u64,
                "PortBindings": {"80/tcp": [{"HostIp": "127.0.0.1", "HostPort": "8080"}]}
            },
            "NetworkSettings": {"Networks": {"bridge": {"IPAddress": "172.17.0.2"}}},
            "ImageManifestDescriptor": {"platform": {"os": "linux", "architecture": "arm64"}},
            "Mounts": [{"Source": "/assets", "Destination": "/sbin.distro", "RW": false}],
            "State": {"Status": "running"}
        });
        let info = adapt_container(&value).unwrap();
        assert_eq!(info.id(), "d1-abcd12");
        assert!(info.is_running());
        assert!(info.configuration.ssh);
        assert_eq!(info.configuration.resources.as_ref().unwrap().cpus, Some(4));
        assert_eq!(info.configuration.networks[0].network, "default");
        assert_eq!(info.ipv4(), Some("172.17.0.2"));
        assert_eq!(info.configuration.published_ports[0].host_port, 8080);
    }
}
