# `cm --export` / `--import` via upstream primitives

- **Issue:** [#15]
- **Milestone:** none (future -- upstream-dependent)

Once `container export` honors a machine's rootfs mount source, drop
the scratch-container workaround. The `--no-boot` half is fixed in
current verified releases, but the create-boot probe stays while 1.5.x
remains supported. The export bug still needs filing upstream.

Retested on `container` 1.8.0 (the 1.1.0 version-gating pass): export
still reads `containers/<id>/rootfs.ext4` literally and fails on an
overridden rootfs, so the scratch-container workaround stays. `machine
run` boots a `--no-boot` machine there, but the import side keeps its
plain-create path while 1.5.x remains in the verified compatibility
range.

See [export-import].

[#15]: https://github.com/daphnediane/container-distro/issues/15
[export-import]: ../../../design/upstream-limitations.md
