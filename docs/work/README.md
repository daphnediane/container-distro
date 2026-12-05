# Work items

The working roadmap -- open work only, one file per item at
`<area>/<milestone>/<feature>.md`:

- `<milestone>` mirrors the GitHub milestone on the item's issue
  (`1.0`, `2.0`). `future/` holds items with no milestone (unscheduled
  or deferred past the numbered milestones).
- Every item links its GitHub issue; the issue and the design docs it
  cites are the source of truth for details. "Rung" references are the
  integration levels in [lower-level-integration].
- When an item is completed its file leaves this tree: the
  user-facing change is recorded in the `X.Y.Z-dev` section of
  [CHANGELOG.md](../../CHANGELOG.md), which is the permanent record of
  what shipped. Items closed as not planned leave too; there is no
  user-facing change to record.

## Index

### `2.0` milestone

- interop/ --
  [container-mount-shipping](interop/2.0/container-mount-shipping.md)
  ([#35]), [host-file-access](interop/2.0/host-file-access.md) ([#27])
- machines/ --
  [configuration-files](machines/2.0/configuration-files.md)
  ([#29], [#45]), [network-modes](machines/2.0/network-modes.md)
  ([#43])
- plumbing/ --
  [launcher-entries](plumbing/2.0/launcher-entries.md) ([#33]),
  [orphaned-session-cleanup](plumbing/2.0/orphaned-session-cleanup.md)
  ([#69]), [profile-styling](plumbing/2.0/profile-styling.md) ([#34])

### `future` (no milestone)

- machines/ --
  [export-import-upstream](machines/future/export-import-upstream.md)
  ([#15]),
  [machine-run-first-write](machines/future/machine-run-first-write.md)
  ([#4]),
  [localhost-forwarding](machines/future/localhost-forwarding.md)
  ([#5]), [gui-apps](machines/future/gui-apps.md) ([#7])
- interop/ -- [remote-wsl](interop/future/remote-wsl.md) ([#8])
- plumbing/ --
  [agent-credential-forwarding](plumbing/future/agent-credential-forwarding.md)
  ([#68]), [subprocess-overhead](plumbing/future/subprocess-overhead.md)
  ([#9])

[#4]: https://github.com/daphnediane/container-distro/issues/4
[#5]: https://github.com/daphnediane/container-distro/issues/5
[#7]: https://github.com/daphnediane/container-distro/issues/7
[#8]: https://github.com/daphnediane/container-distro/issues/8
[#9]: https://github.com/daphnediane/container-distro/issues/9
[#15]: https://github.com/daphnediane/container-distro/issues/15
[#27]: https://github.com/daphnediane/container-distro/issues/27
[#29]: https://github.com/daphnediane/container-distro/issues/29
[#33]: https://github.com/daphnediane/container-distro/issues/33
[#34]: https://github.com/daphnediane/container-distro/issues/34
[#35]: https://github.com/daphnediane/container-distro/issues/35
[#43]: https://github.com/daphnediane/container-distro/issues/43
[#45]: https://github.com/daphnediane/container-distro/issues/45
[#68]: https://github.com/daphnediane/container-distro/issues/68
[#69]: https://github.com/daphnediane/container-distro/issues/69
[lower-level-integration]: ../design/lower-level-integration.md#rung-by-rung-how-low-can-cm-go
