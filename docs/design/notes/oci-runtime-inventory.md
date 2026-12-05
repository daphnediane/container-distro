# OCI runtime dependency inventory

This note inventories the current `container` CLI dependency before a
portable runtime abstraction is introduced. It is an architectural
inventory, not evidence that the Apple CLI should be replaced. The first
implementation remains the Apple `container` CLI; the point is to make
every dependency explicit and to separate portable container operations
from provider-specific host operations.

The target portable consumers are Docker-compatible engines first --
Docker, then possibly Podman and nerdctl -- rather than Apple's XPC or
Swift API experiments. Apple machine/system behavior is intentionally
outside the portable core.

## Classification legend

| Class | Meaning |
| ----- | ------- |
| portable core | Has a reasonably direct Docker/Podman/nerdctl analogue |
| portable with caveats | Exists in other engines but semantics differ materially |
| distro adaptation | Our filesystem/state adaptation around runtime behavior |
| Apple host | Apple `container` installation, service, or machine lifecycle |
| host-local | Local filesystem/process behavior; not a runtime operation |

## Core container inventory

| Operation | Current invocation shape | Main call sites | Consumed behavior | Class |
| --------- | ------------------------ | --------------- | ----------------- | ----- |
| List containers | `container list --all --format json` | `container::list_containers`; distro discovery, adoption, list, collision checks | Full configuration/status objects; labels, image, mounts, ports, networks, resources, platform, SSH flag, creation date | portable with caveats |
| Inspect container | `container inspect ID` | `distro inspect` | Human/machine-readable JSON written to stdout; running and materialized stopped distros | portable with caveats |
| Create distro container | `container create ...` built by `ResolvedSpec::create_args` | `create_container` | Named ephemeral runtime container; labels, entrypoint, mounts, ports, network, resources, architecture, capabilities, env, SSH forwarding | portable with caveats |
| Start container | `container start ID` | boot/start/materialize flows | Starts created container; provisioning follows | portable core |
| Stop container | `container stop ID` | stop/delete/set/rename/export/migrate | Graceful stop while preserving mutable rootfs state | portable core |
| Delete container | `container delete ID` | dismantle/delete/migrate | Removes runtime object after state has been secured | portable core |
| Noninteractive exec | `container exec [--user U] ID ARGV...` | boot provisioning, shell probes | Inherited stdio/status or captured output; explicit uid/gid; nonzero is a failed provision step | portable core |
| Interactive/TY exec | `container exec -i [-t] ...` command returned for process replacement | `run`, `cm` shell execution | Exact argv, terminal/signal behavior, user/workdir/env | portable with caveats |
| Copy file out | `container cp ID:GUEST_PATH HOST_PATH` | guest config snapshots | Runtime-mediated read of guest rootfs while running; no guest binary executes | portable with caveats |
| Export container rootfs | `container export ID [--output PATH]` | distro/machine export | Writes a rootfs tar or directory-shaped export; output overwrite behavior differs | portable with caveats |
| Run throwaway container | `container run --rm --entrypoint ...` | guest asset tests only | One-shot guest shell tests | portable core, test-only |

The create operation is the highest-risk portable operation. The current
spec is semantically meaningful but the CLI encoding embeds Apple
assumptions: `--cap-add ALL`, masked/read-only-path erasure, `--arch`,
Apple-style SSH forwarding, virtiofs-like mount options, and resource
syntax. Those need explicit capability checks or backend translation,
not blind pass-through.

## Mutable-rootfs and distro-state inventory

| Operation | Current behavior | Main call sites | Runtime dependency | Class |
| --------- | --------------- | --------------- | ------------------ | ----- |
| Materialize distro | Create fresh ephemeral container, then patch `runtime-configuration.json` with `rootFsOverride` | `converge::materialize` | Apple daemon state layout and rootfs override format | distro adaptation, Apple-specific today |
| Dismantle distro | Move conventional `containers/ID/rootfs.ext4` into journal when needed, then delete container | `converge::dismantle` | Apple container state directory layout and ext4 disk representation | distro adaptation, Apple-specific today |
| Clone export disk | Copy journaled `rootfs.ext4` into scratch container state | `export`, machine export | APFS clonefile plus Apple rootfs path/format | distro adaptation, Apple-specific today |
| Guest config snapshots | Runtime-mediated copy while container is running | journal refresh | portable copy primitive, but timing depends on stop/recreate model | portable with caveats |

This is the central portability risk. Docker and Podman keep a stopped
container's writable layer attached to that container; they do not
expose Apple's per-container ext4 file or `rootFsOverride` mechanism.
Recreate-from-journal semantics therefore need a different model:
`docker commit` plus image reuse, export/import, a named volume, or a
backend-specific snapshot. Treating this as a hidden implementation
detail would make the abstraction lie. The runtime interface needs to
surface whether stopped containers persist and whether an external
mutable rootfs can be attached.

## Image inventory

| Operation | Current invocation shape | Main call sites | Consumed behavior | Class |
| --------- | ------------------------ | --------------- | ----------------- | ----- |
| List images | `container image list --format json` | catalog metadata, cleanup, import cache checks | References, labels, platform variants, sizes/digests | portable with caveats |
| Quiet image list | `container image list --quiet` | test support | Local reference presence only | portable core |
| Load OCI image | `container image load -i FILE` | imported rootfs images | Loads generated single-platform OCI layout and applies embedded reference/labels | portable with caveats |
| Tag image | `container image tag SOURCE TARGET` | snapshot/import tagging | Adds a reference without copying content | portable core |
| Delete/untag image | `container image delete REF` | import cleanup | Removes one tag/reference while shared content survives | portable with caveats |

Image listing shape is not portable. Docker, Podman, and nerdctl expose
similar concepts but different JSON fields, label visibility, platform
handling, and tag-versus-digest behavior. Import cleanup only needs a
small semantic subset: reference, labels, platform, size, and digest.

## Apple host/provider inventory

These operations are deliberately outside a portable `ContainerRuntime`.

| Operation | Invocation shape | Main call sites | Why excluded |
| --------- | --------------- | --------------- | ------------ |
| Version | `container --version` | version output, install checks | Provider-specific version/transport contract |
| System status | `container system status --format json` | service readiness, app root discovery | Apple daemon state and paths |
| System start/stop | `container system start`, `container system stop` | startup and `cm --shutdown --system` | Docker Desktop, Podman machine, and containerd have different lifecycle models |
| Machine list/inspect | `container machine list/inspect` | `cm` machine backend, catalog facts | `machine` is this project's superset concept; not a portable OCI primitive |
| Machine create/run/stop/rm/default | `container machine ...` | `cm` machine backend, migrate/rename | Apple machine plugin lifecycle |
| Machine export disk state | `container export` after rootfs copy | machine export/import | Depends on Apple machine/rootfs layout |
| Install/package state | `paths.appRoot`, `containers/`, plugin state | journal, machine rootfs, assets | Apple host layout |

A separate runtime-host/environment abstraction may eventually model
these. It should sit beside the portable runtime rather than inside it:
Apple service startup, Docker Desktop/context readiness, Podman machine,
and nerdctl/containerd are provider-specific prerequisites.

## Exec and terminal inventory

Exec splits into two capabilities:

1. **Noninteractive exec** is request/response-like: explicit user,
   working directory, environment, argv, captured or inherited output,
   and an exit status. Provisioning uses this shape.
2. **Interactive/TTY exec** is a terminal-passthrough operation. The
   current design intentionally returns a host command that the caller
   `exec()`s so signals, terminal control, and exit status are not
   proxied through extra Rust logic. That shape is appropriate for
   CLI-backed Docker/Podman/nerdctl implementations, but it is a
   separate capability rather than a minor variant of noninteractive
   exec.

Guest environment construction (`--env` and `--env-file`) is shared
between distro and machine execution today. The runtime layer should
accept explicit environment entries, while provider-specific forwarding
such as Apple `--ssh` remains create-time configuration.

## Portability caveats to encode in capabilities

| Capability/semantic | Apple container | Docker/Podman/nerdctl concern |
| ------------------- | --------------- | ----------------------------- |
| Stopped container persistence | Runtime object can be deleted after disk moves to journal | Writable layer normally belongs to the container object |
| External mutable rootfs | `rootFsOverride` supports journal-backed ext4 | No direct equivalent; needs commit/volume/export model |
| Init/systemd behavior | Lightweight VM per container | Often needs privileged/cgroup/host namespace settings |
| Bind mounts | virtiofs-style shares and extra guest mount flags | Docker Desktop translation, rootless UID mapping, different mount options |
| User identity | `uid:gid` exec plus provisioned passwd user | Rootless mapping and missing guest users differ |
| SSH agent forwarding | `--ssh` runtime feature | Usually bind-mount socket plus `SSH_AUTH_SOCK`; Desktop path translation varies |
| Port publishing | Apple publish syntax/defaults | Similar syntax, but network modes and loopback defaults differ |
| Architecture | `--arch` selects userspace/platform | `--platform linux/ARCH`; Rosetta support differs |
| Copy out | Works through runtime while running | `docker cp` works even stopped, but semantics/edge cases differ |
| Export | Apple export sees container block state, not overridden rootfs | Docker export sees container filesystem but omit volume state |
| Image labels/listing | Apple JSON shape is rich | Fields differ; label visibility and multi-platform indexes differ |

## Design implications

1. The portable interface should use semantic requests and structured
   outcomes, not Apple CLI argv as its public contract.
2. The first interface can be synchronous because early implementations
   are CLI-backed.
3. Runtime capabilities must be explicit, especially around persistent
   mutable state, external rootfs attachment, SSH forwarding, TTY exec,
   copy/export, and privileged init.
4. Missing objects, unsupported operations, transport failures, and
   guest-process exit statuses need distinct error semantics.
5. Apple machine/system operations stay in a provider-specific host
   layer. Docker contexts/Desktop startup, Podman machine startup, and
   nerdctl namespaces belong in the corresponding provider layer, not
   in portable container operations.
6. `ResolvedSpec` is already close to the semantic create input. The
   backend should translate it into provider-specific argv/configuration
   rather than making distro code construct Apple argv directly.
7. The present `ContainerInfo`/`ImageListEntry` shapes are useful as a
   transitional semantic model because distro logic consumes those
   fields. They are still Apple-shaped and should be treated as a debt
   to narrow over time, not as proof the abstraction is final.
