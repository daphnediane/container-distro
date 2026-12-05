# Apple XPC runtime experiment evidence

- **Status:** experimental evidence on `feature/container-engine`; not a production backend decision
- **Upstream pin:** Apple `container` 1.7.1 / `containerization` 0.54.0
- **Base:** the multi-backend `ContainerRuntime` seam merged in the OCI-runtime work
- **Scope:** Apple container list/start/stop/delete and the noninteractive `init -u` provisioning exec over XPC; all other runtime operations use the Apple CLI fallback

## Why this iteration exists

The first `feature/container-engine` experiment built a narrow `ContainerEngine` trait and compared three lifecycle transports: CLI, direct XPC, and a Swift `ContainerAPIClient` bridge. That branch is preserved as `feature/apple-container-xpc-old`.

The runtime work on main superseded the experiment's trait shape. `ContainerRuntime` now models the full distro runtime surface and already has Apple CLI and Docker CLI implementations, so rebasing the old branch would mostly preserve conflicts rather than knowledge. This iteration therefore rewrites the experiment onto the new seam:

- the pure-Rust XPC transport and wire-schema adapters are carried forward;
- the old narrow `ContainerEngine` trait and call-site refactor are not;
- the Swift bridge is not carried forward into the active rewrite;
- unsupported or unvalidated operations explicitly compose the Apple CLI reference implementation instead of being omitted from the trait.

The result is a hybrid Apple runtime experiment rather than a claim that XPC already implements the portable runtime surface.

## Relationship to L2.5

L2.5 is the plugin packaging/integration route: `container-distro` is installed as a third-party `container` CLI plugin. This experiment does not change that route. It tests whether operations performed *inside* that L2.5 plugin can switch selected container runtime calls from L0 CLI subprocess composition to L1 direct XPC transport.

That distinction matters because XPC does not replace the plugin contract, machine operations, system startup, or the need for Apple `container` to be installed. It only replaces the transport for specific apiserver operations.

## Converted operation matrix

| Operation | Runtime behavior under apple-xpc |
| --------- | -------------------------------- |
| list containers | direct `containerList` XPC |
| distro start | direct bootstrap + start-process XPC |
| distro stop | direct `containerStop` XPC |
| distro delete | direct non-force `containerDelete` XPC after distro lifecycle stops the container |
| provisioning exec | direct create/start/wait process XPC |
| create container | Apple CLI fallback |
| interactive/TTY exec | Apple CLI fallback |
| inspect/copy/export | Apple CLI fallback |
| image operations | Apple CLI fallback |
| machine/system operations | outside `ContainerRuntime`; unchanged |

The direct exec path is deliberately narrow. It requires a noninteractive, non-TTY request, a nonempty command, an explicit numeric `uid:gid`, and only literal `KEY=VALUE` environment entries. Env files, bare inherited keys, interactive requests, named users, and ambiguous user forms fall back to the CLI.

## Live smoke evidence

On 2026-12-05, using a throwaway `--restricted alpine:latest` distro named `xpc-poc`:

- `CONTAINER_DISTRO_RUNTIME=apple-xpc ... --dev list` listed the pre-existing stopped distro through direct XPC.
- `create` completed successfully. Creation itself used the CLI fallback; the subsequent boot used direct bootstrap/start-process XPC, and the `init -u` provisioning command used direct create/start/wait-process XPC.
- `stop` and `start` completed successfully through direct XPC.
- A post-restart `list` showed `xpc-poc` running.
- `delete --force` stopped and removed the distro successfully; deletion completed without leaving the distro in list output.

This is lifecycle smoke evidence only. It does not certify create, images, interactive stdio, copy/export, cancellation, error fidelity, or compatibility with other Apple `container` versions.

## Why Swift is not in the active rewrite

The old experiment already answered the Swift bridge's most important build questions:

- static linking could be made to work;
- the dependency graph and debug binary size were large;
- system linker metadata had to be repeated in Rust;
- the binary needed Swift runtime rpaths tied to the local toolchain;
- exact-pin churn would be ongoing maintenance.

Keeping that implementation in every subsequent experiment branch would cost significant maintenance without adding much evidence for the current question. Direct XPC is sufficient to test whether the new runtime seam can support a lower-level Apple transport and hybrid fallback.

The Swift bridge remains relevant evidence, not dead weight: it is still the better comparison if the production question becomes typed-schema fidelity, upstream error fidelity, or use of supported-ish library products rather than undocumented wire keys. It is preserved on `feature/apple-container-xpc-old` and can be re-evaluated from that evidence. It is just not needed to test the runtime-seam switch itself.

## Schema and error fidelity

Direct XPC consumes raw `ContainerSnapshot` JSON. That payload is not CLI-shaped: runtime state is top-level, network state is a sibling of `configuration`, and Foundation encodes dates as seconds since 2001-01-01 rather than ISO-8601. The Rust adapter converts those into the transitional `ContainerInfo` shape and is fixture-tested, but every conversion remains manual coupling to an undocumented wire schema.

This is the central reason direct XPC is a poor production candidate. The Swift bridge had the opposite trade: it kept schema decoding in upstream code, but paid for it with a large mixed-language build and packaging surface. Neither old result has been overturned.

Errors are still flattened into strings at the Rust boundary. The hybrid inherits good CLI behavior for fallback operations, but direct XPC operations reconstruct apiserver errors locally and do not yet expose structured categories.

## Stdio, signals, and cancellation

The direct provisioning exec passes duplicated host stdout/stderr file descriptors and has no stdin, timeout, cancellation, pipe relay, or signal forwarding. That is acceptable for the narrow `init -u` provisioning command but is not CLI-exec parity.

Interactive/TTY execution intentionally falls back to the CLI command shape. This preserves the current `exec()` passthrough behavior instead of forcing terminal semantics through a request/response transport.

## Security posture

The XPC connection pins the apiserver to Apple's signed release identity before use, so a self-built apiserver fails closed rather than silently receiving requests. The backend remains dev-only and compile-time-gated: it requires the `runtime-apple-xpc` Cargo feature, `CONTAINER_DISTRO_RUNTIME=apple-xpc`, and `--dev` on the invocation.

The important accepted risk is not a new host privilege boundary; requests still go to the same user-owned apiserver the CLI uses. The risk is implementation correctness: unsafe XPC ownership, fd passing, handwritten schema conversion, and the possibility that upstream changes the private payload format. See `docs/design/security.md` T16.

## Performance interpretation

The old whole-process probe found only small savings (about 8-19 ms per warm `list` invocation) even when comparing CLI, XPC, and Swift. That measurement was directional rather than rigorous, but it remains the right baseline expectation: removing subprocesses is not by itself enough to justify production migration.

This rewrite did not repeat performance measurement. Its purpose is architectural: determine whether the portable runtime seam can host a partial lower-level Apple transport with explicit fallback while preserving distro behavior.

## Current judgment

The rewrite is worth keeping as an experiment because it tests the real migration shape much better than the old narrow trait did: partial lower-level transport plus complete CLI fallback behind the same semantic runtime interface.

It is not evidence for switching production traffic to XPC. Direct XPC remains fragile because of its undocumented schema and limited exec semantics. The correct next expansion, if any, is measurement and operation-shaped compatibility validation — not broad adoption. The Swift implementation does not need to be kept active for this question, but its old evidence should inform any future production discussion about typed Apple client APIs.
