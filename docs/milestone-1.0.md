# 1.0 finalization checklist

What remains before tagging `v1.0.0`. The policy work is done:
`SECURITY.md`, `CODE_OF_CONDUCT.md`, and `CONTRIBUTING.md` are
de-drafted and concrete, and the pre-1.0 checklist in
[design/security.md](design/security.md) is fully closed. The
standard release gates (release-gate, legacy-adoption check, milestone
sweep, changelog audit) live in [release.md](design/release.md) step 1
and aren't repeated here -- only the 1.0-specific deltas are.

## Security triage for 1.0

Decisions from the 2026-12-05 sweep:

- T14's remaining secret-channel work is not a 1.0 blocker. `--secret`
  from [#48] is the 1.0 secret-delivery surface; [#69] is 2.0
  session-lifecycle hardening and [#68] is future credential forwarding,
  not required secret delivery.
- T15 is not a 1.0 blocker while the Docker backend stays behind its
  dev-only opt-in. Re-evaluate it before any non-Apple backend leaves
  that gate.

## Before tagging

- [ ] **Final re-evaluation pass over
  [design/security.md](design/security.md)** -- its preamble frames the
  register as "what to re-evaluate before calling anything stable";
  one sweep against the T1-T15 triggers is the last review before
  calling it stable. The T14/T15 release decisions above are inputs to
  that sweep, not a substitute for it.
- [ ] **Set the 1.0 version** -- `cargo release release` tags whatever
  the dev version points at, so the current `0.11.0-dev` would tag
  `0.11.0`. Now that the next release is decided to be 1.0, run
  `cargo release version 1.0.0-dev -x --no-confirm` first so the tag
  lands as `v1.0.0`.
- [ ] **Release per [release.md](design/release.md)** -- gate,
  `check-legacy-adoption.sh`, milestone sweep (`gh issue list
  --milestone 1.0` -- currently 0 open), CHANGELOG rename to
  `## 1.0.0 -- YYYY-MM-DD`, tag + `release/1.0` branch, signed
  artifacts, publish, `cargo publish`, close shipped issues.

[#48]: https://github.com/daphnediane/container-distro/issues/48
[#68]: https://github.com/daphnediane/container-distro/issues/68
[#69]: https://github.com/daphnediane/container-distro/issues/69
