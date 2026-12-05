# 1.0 finalization checklist

What remained before tagging `v1.0.0`; all items completed on
2026-12-05. The policy work was already done:
`SECURITY.md`, `CODE_OF_CONDUCT.md`, and `CONTRIBUTING.md` are
de-drafted and concrete, and the pre-1.0 checklist in
[design/security.md](design/security.md) is fully closed. The
standard release gates (release-gate, legacy-adoption check, milestone
sweep, changelog audit) live in [release.md](design/release.md) step 1
and aren't repeated here -- only the 1.0-specific deltas are.

## Security triage and sweep for 1.0

Decisions from the 2026-12-05 sweep:

- T14's remaining secret-channel work is not a 1.0 blocker. `--secret`
  from [#48] is the 1.0 secret-delivery surface; [#69] is 2.0
  session-lifecycle hardening and [#68] is future credential forwarding,
  not required secret delivery.
- T15 is not a 1.0 blocker while the Docker backend stays behind its
  dev-only opt-in. Re-evaluate it before any non-Apple backend leaves
  that gate.

Sweep outcome (2026-12-05):

- T1-T12 produced no trigger requiring a 1.0 semantic change. The sweep
  did correct stale text: signed/notarized release artifacts now exist,
  and the Docker backend is described as a merged but dev-gated
  experiment rather than a feature branch.
- T13 is not active in 1.0 because host file access does not ship;
  `--files` only records intent. Its container-mount/FSKit re-evaluation
  is required before the 2.0 integration ships, not before 1.0.
- The T14/T15 decisions above stand.

## Before tagging

- [x] **Final re-evaluation pass over
  [design/security.md](design/security.md)** -- done 2026-12-05 against
  the T1-T15 triggers; outcome recorded above. The only changes were
  documentation corrections plus the explicit T13/T14/T15 deferrals.
- [x] **Set the 1.0 version** -- done: main was set to `1.0.0-dev`,
  so `cargo release release` stripped the suffix and tagged `v1.0.0`.
- [x] **Release per [release.md](design/release.md)** -- done
  2026-12-05: gate and `check-legacy-adoption.sh` passed, the milestone
  sweep had 0 open issues, the changelog was renamed to
  `## 1.0.0 -- 2026-12-05`, `v1.0.0` and `release/1.0` were pushed,
  signed artifacts and the GitHub Release were published,
  `cargo publish` completed, #48 received its shipped-in comment, and
  main opened the `2.0.0-dev` cycle.

[#48]: https://github.com/daphnediane/container-distro/issues/48
[#68]: https://github.com/daphnediane/container-distro/issues/68
[#69]: https://github.com/daphnediane/container-distro/issues/69
