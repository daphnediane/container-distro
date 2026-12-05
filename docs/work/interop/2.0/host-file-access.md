# Host access to distro filesystems (`\\wsl$`)

- **Issue:** [#27]
- **Milestone:** `2.0`

container-mount (formerly distrofs) now owns the file bridge: guest server,
validating host client, `container mount` plugin, and an early-alpha FSKit
front end with working read/write mounts. This item is the container-distro
integration, not a reimplementation of the mount stack.

- [ ] Choose the integration shape. The leading direction is
  [mount-backends]'s plugin split: container-mount owns servers, tokens,
  transports, and helper VMs; container-distro invokes the `container mount`
  CLI and does not learn the protocol or socket layout.
- [ ] Define the user-facing surface: direct `container mount`, a distro-aware
  `container distro fs` / `cm --mount` wrapper, or both; decide what
  `list -v` and `info` report.
- [ ] Sort out lifecycle, locking, and security behavior for running and
  stopped distros, including whether an exclusive stopped-disk mount blocks
  `start` and how this interacts with trust tiers and `--restricted`.
- [ ] Validate the FSKit front end against distro semantics (read/write,
  cache invalidation, volume naming, multi-distro use) and document remaining
  alpha limitations.
- [ ] Rewrite [host-file-access] around container-mount; the current design
  still describes the parked distrofs-specific assets-volume and
  `--publish-socket` integration.
- [ ] Later: `/mnt/wsl`-style distro-to-distro mounts.

[#27]: https://github.com/daphnediane/container-distro/issues/27
[host-file-access]: ../../../design/host-file-access.md
[mount-backends]: https://github.com/daphnediane/container-mount/blob/main/docs/design/mount-backends.md
