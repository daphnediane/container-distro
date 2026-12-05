# ContainerEngine experiment evidence

- **Status:** experimental evidence on `feature/container-engine`; not a production backend decision
- **Upstream pin:** `container` 1.7.1 / `containerization` 0.54.0
- **Scope:** distro list, distro start/stop/delete, and the noninteractive `init -u` provisioning exec

## Why the experiment exists

The supported backend is still L0: spawn the stable `container` CLI and parse its structured output. This branch tests whether a narrow internal `ContainerEngine` seam can make two lower-level Apple transports comparable without committing the main architecture to either one:

- `apple-xpc`: a pure-Rust, hand-written client for the apiserver's private XPC schema (L1)
- `apple-swift`: upstream's Swift `ContainerAPIClient` behind a small C/JSON bridge (L2)

The seam is deliberately incomplete. Creation, images, interactive/TTY exec, inspect/copy/export, machine operations, and system management remain outside it.

## Converted operation matrix

| Operation | CLI backend | apple-xpc | apple-swift |
| --------- | ----------- | --------- | ----------- |
| list containers | `container list --all --format json` | `containerList` | `ContainerClient.list` |
| distro start | `container start` | bootstrap + start-process | `bootstrap` + `ClientProcess.start` |
| distro stop | `container stop` | `containerStop` | `ContainerClient.stop` |
| distro delete | `container delete` | `containerDelete` | `ContainerClient.delete` |
| provisioning exec | `container exec` + shell exit-code wrap | create/start/wait process | typed `initProcess` clone + `ProcessIO.handleProcess` |
| create/images/TTY/copy/inspect | CLI, outside trait | not implemented | not implemented |
| machine/system operations | CLI, outside trait | not applicable | not applicable |

## Live smoke evidence

Using a throwaway `--restricted alpine:latest` distro named `engine-poc`:

- `apple-xpc`: create/boot, stop, restart, and force-delete all exited 0. Restart materialized a fresh runtime id (`engine-poc-8a6bb1` after `engine-poc-018059`), confirming that the journal/materialize lifecycle still owns container identity.
- `apple-swift`: create/boot, stop, restart, and force-delete all exited 0. Restart again materialized a fresh runtime id (`engine-poc-ecc35b` after `engine-poc-d5df77`). Create's nonzero-provisioning check was therefore exercised through the real Swift `ProcessIO` path, not merely process creation.
- Both backends listed the pre-existing stopped `rlcplus-9` distro and did not expose machine/cluster implementation containers in distro output.

These are lifecycle smoke results, not compatibility certification. They do not cover interactive stdio, copy/export, image operations, cancellation, or version drift.

## Build and dependency cost

| Backend | Build shape | Dependency/coupling cost |
| ------- | ----------- | ------------------------ |
| CLI | normal Rust build | no new dependency; stable CLI/JSON contract but process spawn and output scraping |
| apple-xpc | Cargo feature only | small FFI layer; `block2` plus transitive `objc2` despite no direct Objective-C API use; private wire schema copied into Rust |
| apple-swift | Cargo build script + SwiftPM | exact `apple/container` pin, large SwiftPM graph, C ABI bridge, Swift runtime rpath, system-library linker metadata repeated in Rust |

The Swift static-link spike succeeded, but with important caveats:

- the debug `libContainerEngineBridge.a` is about 120 MB and the debug `container-distro` binary about 95 MB; release stripping would reduce this, but the dependency weight is real;
- linking a unit-test binary was not sufficient evidence: dead-code elimination hid missing transitive libraries until the real binary linked the trait object;
- SwiftPM `linkerSettings` do not propagate through a static archive consumed by Cargo, so `z`, `bz2`, `lzma`, `archive`, `iconv`, and `bsm` had to be repeated in `build.rs`;
- the binary needs a Swift runtime rpath. `build.rs` derives paths from `swift -print-target-info`; on this machine that includes the Xcode toolchain runtime, which is a significant packaging/distribution cost compared with a pure-Rust binary;
- `swift-rs` 1.0.9 contains Xcode 27-specific workarounds for SwiftPM product layout and `@_cdecl` visibility. That is useful, but it is another moving part.

## Schema and error fidelity

`apple-xpc` consumes raw `ContainerSnapshot` JSON. That payload is not CLI-shaped: runtime state is top-level, network state is a sibling of `configuration`, and Foundation encodes dates as seconds since 2001-01-01 rather than ISO-8601. The Rust adapter converts those into the CLI-shaped `ContainerInfo` subset and is fixture-tested, but every conversion is a manual coupling to an undocumented wire schema.

`apple-swift` decodes snapshots into upstream's typed Swift values before adapting them to the same CLI-shaped subset. This is the central L2 advantage: schema drift is more likely to become a Swift build failure in an exact-pinned source dependency than silent misinterpretation. It is not complete protection — the bridge still exact-pins upstream and serializes a local JSON shape across the C ABI — but the private XPC keys and payload layout remain upstream's problem.

Both bridges flatten errors into strings at the Rust boundary. The Swift bridge preserves more of upstream's typed error text before that flattening; the direct XPC backend reconstructs daemon errors itself. Neither backend yet exposes structured error categories through `ContainerEngine`.

## Stdio, signals, and cancellation

`apple-xpc` passes duplicated host stdout/stderr file descriptors directly and has no stdin, timeout, cancellation, pipe relay, or signal forwarding. That is acceptable for the narrow provisioning command but is not CLI-exec parity.

`apple-swift` uses upstream `ProcessIO.create(tty: false, interactive: false, detach: false)` and `handleProcess`, so it reproduces the CLI's pipe-copying stdout/stderr behavior and much of its signal forwarding. The synchronous semaphore/Task bridge did not deadlock in the provisioning smoke. It still blocks the calling Rust thread indefinitely: cancellation and a caller-controlled timeout remain unimplemented.

## Performance observation

A small same-binary probe (five warm whole-process `list` invocations each, medians) produced approximately 104 ms for `cli`, 96 ms for `apple-xpc`, and 85 ms for `apple-swift` on this machine. This is directional only: process startup and rendering dominate the measurement, the sample is tiny, and the direct transports should show a larger difference if list were called repeatedly inside one long-lived process. Even read generously, the transport saved only about 8-19 ms per whole command — not enough by itself to justify either production migration cost.

## Security comparison

Neither Apple backend changes the core trust boundary: requests still go to the user-owned apiserver, which enforces same-user requests, and both experiments require an explicit `--dev` plus a compile-time feature.

The important differences are implementation risk:

- `apple-xpc` adds unsafe XPC ownership, fd passing, and a private schema in our own Rust code. It pins the apiserver's Apple signing identity before use, which fails closed against self-built upstreams.
- `apple-swift` keeps protocol encoding in upstream code but adds a large mixed-language dependency graph, a synchronous C boundary, and Swift-runtime packaging exposure. Its compile-time source pin is exact but will churn with every upstream release.

Both are less operationally boring than the CLI backend.

## Implications for the eventual engine design

The experiment supports keeping the narrow proof of concept for now, but not making it the migration shape. If migration becomes justified, `ContainerEngine` should inventory every container-domain operation this project uses, with `CliEngine` as the complete reference implementation and explicit, observable fallback for operations an experimental backend has not validated. That hybrid is a migration mechanism only; a future docker/podman backend must implement the portable surface itself or fail unsupported operations clearly.

The next neutral methods to model are likely container creation, image preparation, inspect, copy/export, and a careful split of detached/noninteractive/interactive exec. Interactive/TTY exec should not be forced into the first request/response shape: `exec()` passthrough currently preserves terminal and signal semantics better than either experimental transport.

## Current judgment

The Swift bridge is the more plausible Apple-specific long-term direction if upstream stability and error fidelity become painful, but its build and packaging cost is high enough that it should not replace the CLI lightly. Direct XPC is valuable as a measurement probe and as proof that the protocol is reachable from Rust, but its undocumented schema and manual FFI make it a poor production candidate. The evidence so far strengthens the case for the abstraction experiment; it does not yet overturn the main branch's L0 decision.
