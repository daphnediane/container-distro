# Orphaned guest session cleanup

- **Issue:** [#69]
- **Milestone:** `2.0`

If the host-side `container exec` client dies by signal instead of ending its
input, the guest process keeps running unattached. Orphaned shells pile up,
and `--secret` files can live as long as the orphan because the guest wrapper
never sees the session end.

Investigate making `cm` / `container distro run` stay the parent of
`container exec`, at least when secrets are delivered: pass through the TTY
and signals, then on SIGHUP/SIGTERM/SIGINT or abnormal client exit run a
guest-side cleanup that ends the session process group and drops the secret
directory. SIGKILL of `cm` itself remains a documented residual.

[#69]: https://github.com/daphnediane/container-distro/issues/69
