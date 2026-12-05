# Portable OCI runtime abstraction

This note describes the crate-internal runtime seam introduced on
`feature/oci-runtime`. It is a design checkpoint, not a commitment to
support every OCI engine or to replace the Apple `container` CLI.

## Purpose

The seam's purpose is to make the runtime dependency explicit:

- distro code asks for semantic operations rather than building provider
  argv directly;
- backend capabilities are visible instead of implied;
- Apple machine/system operations remain separate from portable
  container operations;
- a Docker-compatible implementation can be evaluated without contorting
  the design around Apple's XPC or Swift APIs.

The first backend is still the Apple `container` CLI. It is the reference
implementation and must preserve current behavior before any additional
backend can be compared meaningfully.

## Interface shape

The interface is synchronous because the initial implementations are
CLI-backed and all current call sites are synchronous. Its important
types are:

- `RuntimeContainerSpec` -- semantic container creation input: image,
  platform, labels, entrypoint, mounts, published ports, network,
  resources, environment, SSH-agent intent, and privilege intent;
- `ExecRequest` -- explicit user, working directory, environment, argv,
  interactive input, and TTY use;
- `RuntimeCapabilities` -- semantic support for persistent stopped
  containers, external mutable root filesystems, privileged init,
  bind mounts, port publishing, SSH-agent forwarding, TTY exec,
  copy/export, and image loading;
- `ContainerRuntime` -- lifecycle, list/inspect, exec, copy/export, and
  image operations needed by distro support.

The trait intentionally excludes provider host lifecycle. Apple
`container system` and `container machine` operations do not belong in
the portable core. Docker Desktop startup, Docker contexts, Podman
machine startup, Podman connections, nerdctl namespaces, and containerd
setup belong in provider-specific host/environment layers if they are
modeled at all.

## `upstream` terminology audit

Before the runtime seam, bare `upstream` usually meant Apple's
`container` project. That shorthand is ambiguous in a multi-runtime
design. The audit found four distinct meanings:

- **Apple `container` provider behavior or internals.** This is the
  largest group: `src/container/upstream.rs`, install/version gating,
  machine compatibility comments, `scripts/check-container-version.sh`,
  `docs/design/container-internals.md`,
  `docs/design/upstream-limitations.md`, and most machine/security
  documentation. These uses should become explicit Apple `container`
  references when touched.
- **An external source for vendored or catalog data.** The Microsoft
  WSL catalog uses `UPSTREAM` metadata, `scripts/refresh-wsl-catalog.sh`,
  and `scripts/check-catalog-freshness.sh` in this sense. That meaning is
  local and unambiguous; do not rename it merely for consistency.
- **A network forwarding direction.** `src/util/forward.rs` uses
  `upstream` for the target side of a proxied connection. This is ordinary
  networking terminology and should stay.
- **Generic third-party-project policy.** The upstream-security rules and
  parts of the security design use the term for any dependency or source
  project. Those uses are also valid when the surrounding sentence makes
  the project clear.

Historical changelogs and completed work items mix these meanings. They
are not worth a mass rewrite: they describe what was true at the time,
and broad mechanical edits would make the branch harder to review. New
or edited portable-runtime documentation should use explicit provider
names instead.

The audit exposed two real organizational problems:

1. Generic release-version comparison lived in
   `container::upstream` even though self-update also uses it. That
   helper belongs in `util::version`; provider modules should contain
   provider facts, not generic utilities.
2. `src/container` is currently the Apple provider integration
   module, despite its neutral-sounding name. It contains Apple CLI
   resolution, Apple machine operations, Apple install/version facts,
   Apple-shaped serde types, and some genuinely portable guest-environment
   helpers. Eventually it should be split rather than renamed piecemeal:
   Apple-specific host/provider code can move under an explicit
   `apple_container` module, portable guest/execution types can move near
   the runtime seam, and Apple-shaped serde types can become backend
   adaptation details as neutral output types emerge.

Documentation naming should follow the same rule. The clearest future
renames are `docs/design/upstream-limitations.md` to
`apple-container-limitations.md` and `docs/design/container-internals.md`
to `apple-container-internals.md`, with links updated in one dedicated
mechanical commit. That rename is deliberately deferred: doing it together
with runtime behavior changes would obscure the behavioral diff. Until
then, new text in those files should say Apple `container` explicitly.

## Exec split

Noninteractive exec is request/response-like and returns a guest process
exit status separately from transport failure. Interactive/TTY exec is a
different capability: the backend returns a host command that the caller
`exec()`s, preserving terminal and signal behavior without an extra
proxy process. That shape fits CLI-backed Docker/Podman/nerdctl
implementations. A future API-backed implementation can report the TTY
capability only if it can provide equivalent behavior.

## Mutable-rootfs design constraint

The main portability constraint is not basic lifecycle. It is mutable
root filesystem persistence across recreation.

Apple's current distro implementation uses an external ext4 file. At
materialize time the container is recreated and `rootFsOverride` attaches
the journal disk; dismantle moves or leaves that disk in the journal and
deletes the runtime object. Docker has no equivalent operation.

A Docker named volume also cannot solve the whole problem directly.
Docker's empty-volume initialization does copy files from the image at
the volume's mount point, but the engine rejects a volume mounted at `/`:

```text
invalid mount config for type "volume": invalid specification: destination can't be '/'
```

A volume could still store selected data paths, but it cannot represent
the distro root without an invasive init/pivot-root design. It would
also complicate export because Docker export omits volume contents.

The more realistic Docker adaptation is therefore:

1. treat the container writable layer as the distro root for ordinary
   stop/start;
2. keep a stopped Docker container instead of dismantling it;
3. when settings require recreation, commit the stopped container into
   a local snapshot image and recreate from that image;
4. manage those snapshot references explicitly so cleanup does not
   discard another distro's state.

This implies two separate capabilities rather than one boolean:
`persistent_stopped_containers` and `external_mutable_rootfs`. Apple
currently reports both. Docker should report persistent stopped
containers but not external mutable root filesystems. Distro convergence
must choose a backend-specific state strategy instead of assuming the
journal ext4 model is universal.

## Transitional type debt

The first implementation reuses the existing `ContainerInfo` and
`ImageListEntry` structs. They are semantically close to what distro
logic consumes, but their serde shape still follows Apple's CLI output.
That is deliberate transitional debt: replacing them before all call
sites are converted would create a large parallel refactor without
improving behavior. Backend implementations should fill only the
semantic fields distro logic uses. Once Docker adaptation shows which
fields are truly portable, narrower neutral output types can replace the
Apple-shaped structs.

Likewise, `RuntimeContainerSpec.memory` still uses the existing user
size syntax (`4G`, `2048M`) and mounts use the existing `MountSpec`
value type. Those are acceptable semantic inputs for now, but backend
translators must validate what they can support rather than pass unknown
options through silently.

## Backend behavior boundaries

The Apple backend owns translation of `RuntimeContainerSpec` into the
exact `container create` arguments previously built in distro code,
including `--cap-add ALL`, masked/read-only-path erasure, `--arch`, and
`--ssh`. Those flags are not portable interface requirements.

A Docker backend must make different choices explicitly:

- `--platform linux/<arch>` rather than Apple `--arch`;
- bind mounts rather than virtiofs shares;
- SSH agent socket bind-mounting rather than Apple `--ssh`;
- Docker network names/modes rather than Apple's default-network model;
- Docker resource flags rather than assuming identical memory/CPU
  normalization;
- no silent support claim for systemd-like init until cgroup and
  privilege requirements are established.

Unsupported or lossy semantics should produce structured unsupported
capability errors or documented degradation, never accidental behavior
that merely looks similar.
