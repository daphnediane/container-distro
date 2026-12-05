# Network modes and localhost-forwarding parity

- **Issue:** [#43]
- **Milestone:** `2.0`

Investigate which networking modes `cm` / `container distro` can offer and
what each requires: the modes Apple `container` exposes, whether a network
plugin or lower integration rung can implement bridged/mirrored-like modes,
and which WSL parity items (`localhostForwarding`, DNS, proxy behavior) are
meaningful on macOS.

Desired outcome: a documented supported/unsupported matrix in `cm-vs-wsl.md`
and, where feasible, a tracked path to make guest services reachable on
localhost without per-invocation forwarding. Automatic listener-forwarding
itself is [#5], deferred past 2.0; this item is the investigation and design
decision that would tell us how to implement it.

[#5]: https://github.com/daphnediane/container-distro/issues/5
[#43]: https://github.com/daphnediane/container-distro/issues/43
