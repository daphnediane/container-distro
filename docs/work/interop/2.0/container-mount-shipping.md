# Decide how `container-mount` ships with container-distro

- **Issue:** [#35]
- **Milestone:** `2.0`

`container-mount` (formerly distrofs) supplies the guest file server,
validating host client, `container mount` plugin, and early-alpha FSKit file
server behind [#27]. Its own packaging as a product -- crates.io, the
server-protocol contract, signed `.pkg`, and FSKit app -- is tracked in the
[container-mount] repo. This item is only the container-distro consumption
decision.

The leading direction is to treat container-mount as a separately installed
product and call its `container mount` CLI, matching [mount-backends]:
container-distro would not ship server binaries, know the wire protocol, or
own socket layout. Still to decide:

- hard dependency versus optional feature detection and install offer;
- minimum container-mount version and capability check;
- behavior when the plugin is absent, too old, or cannot reach a distro;
- whether container-distro's `.pkg` bundles anything at all, and if so what
  `release.yml` / `build-pkg.sh` must produce;
- the user-facing surface: `container distro fs` / `cm --mount` / direct
  `container mount`, plus what `list -v` and `info` report.

Whatever direction is chosen, update [host-file-access] so it no longer
describes the reverted distrofs-specific assets-volume integration.

[container-mount]: https://github.com/daphnediane/container-mount
[mount-backends]: https://github.com/daphnediane/container-mount/blob/main/docs/design/mount-backends.md
[#27]: https://github.com/daphnediane/container-distro/issues/27
[#35]: https://github.com/daphnediane/container-distro/issues/35
[host-file-access]: ../../../design/host-file-access.md
