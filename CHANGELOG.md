# Changelog

User-facing changes per release, newest first. The top `## X.Y.Z-dev`
section is the running draft for the in-flight release (matching the
dev version in `Cargo.toml`): entries land there as work completes --
finished `docs/work/` items move here, other user-facing changes get
entries directly. At release time the `-dev` heading is renamed to
`## X.Y.Z -- YYYY-MM-DD` and audited against the commit log -- see
docs/design/release.md.

## 1.2.0-dev

## 1.1.0 -- 2026-12-28

### Highlights

- **Verified against `container` 1.8.x**, with the install offer pinned
  to the signed 1.8.0 installer. The 1.8.0 upstream release also fixes
  host-side EXT4 parser vulnerabilities that matter to distro/machine
  export, including possible memory disclosure from the exporting
  process; older verified minors remain layout-compatible, but 1.8.0 is
  the recommended minimum for exporting untrusted root filesystems.

### Changed

- **`container` 1.8.x is verified**: the appRoot internals we depend on
  are unchanged in 1.8.0 (containerization 0.60.1), so the "has not
  been verified" warning no longer fires on it and the interactive
  install offer now pins the signed **1.8.0** installer. Verified
  against the running daemon: `system status` JSON, the sparse
  `rootfs.ext4` first-start lifecycle, `runtime-configuration.json`'s
  `rootFsOverride`, the machine plugin-state layout and `machine
  inspect` fields, `exec -w` directory creation, argv re-evaluation
  behavior, the privilege sentinel flags, and plugin argv[1] discovery.
  `container export` now refuses an existing output directory upstream
  and replaces output files by rename; the local output preflight stays
  as defense in depth on older verified releases. `--no-boot` machines
  now boot correctly, but `container export` still ignores
  `rootFsOverride`, so the scratch-container export workaround stays
  (#15). Periodic root filesystem trimming in 1.8.0 affects disk-space
  reclamation, not distro lifecycle semantics.
- **Distro and machine export warn on pre-1.8.0 `container` daemons** —
  those releases can expose host memory when exporting a malicious
  rootfs (fixed upstream in 1.8.0). Export still runs because the
  rootfs may be trusted, but upgrading `container` is the remediation.
- **The 1.8.0 runtime-plugin delete cleanup hook is documented as a
  future integration consideration** — it belongs to runtime plugins,
  not CLI plugins like `container-distro`, and is best-effort rather
  than a reliable lifecycle notification. This release does not use it;
  `docs/design/lower-level-integration.md` records when owning a distro
  runtime plugin would be worth revisiting.
- **The built-in distro catalog tracks Microsoft's current WSL
  catalog** — Kali Linux moves from the 2026.2 to the 2026.3 rootfs
  downloads and hashes.

### Dependencies

- **Dependabot maintenance batch** — no corresponding API change in
  this crate: `libc` 0.2.191 -> 0.2.192, `plist` 1.10.5 -> 1.11.0,
  `serde` 1.0.229 -> 1.0.230, `serde_json` 1.0.154 -> 1.0.157,
  `tar` 0.4.46 -> 0.4.47, and `zeroize` 1.9.1 -> 1.9.2.
  `THIRD-PARTY-NOTICES.yaml` is refreshed for the new versions.

## 1.0.0 -- 2026-12-05

### Highlights

- **First stable-interface release**: `cm` and `container distro`
  move under the normal SemVer compatibility contract after the final
  T1-T15 threat-model re-evaluation.
- **Secrets can be delivered per session** through `--secret` and
  stored definitions without putting values on a command line, in an
  environment, or on the distro's disk.

### Added

- **`--secret NAME[=SOURCE]` on `cm` and `container distro run`** (#48) —
  delivers a secret to one session as a mode-`0600` file on the guest's
  memory-only `/dev/shm`, and the command gets only
  `NAME_FILE=<path>`. Sources are `env:VAR` (the default is `$NAME`),
  `file:PATH` (FIFOs and `<(...)` work), and `keychain:SERVICE`. The
  value never appears on a command line or in an environment, never
  touches the distro's disk, and is removed when the session ends.
  Distros only; a distro that was already running when you upgraded
  needs a stop first so it boots with the new init.
- **Stored secret definitions** (#48) — `--secret NAME=SOURCE` on
  `container distro create`/`import`, `cm --install`, and
  `container distro set` (with `--remove-secret`) journals a
  *reference*, never a value. A session then asks with a bare
  `--secret NAME`. `--auto-secret NAME` delivers it to every session,
  and `--terminal-secret NAME` to Terminal-profile windows (either
  takes `NAME=SOURCE` to define it in the same flag);
  `set --no-auto-secret`/`--no-terminal-secret` undo them, and
  `--no-auto-secrets` skips both for one session. Changing definitions
  never restarts the distro. Stored `file:` sources are read without
  following symlinks.
- **Experimental Docker backend plumbing for development** — behind
  `--dev`, `CONTAINER_DISTRO_RUNTIME=docker` selects the Docker CLI
  backend for the subset its capability checks accept. This is
  unsupported and not part of the stable interface: Docker containers
  share a kernel and use bind mounts rather than per-container VMs and
  virtiofs, and unsupported semantics such as SSH agent forwarding and
  guest mount options fail closed.

### Fixed

- **Prerelease version ordering handles multi-digit numeric components** —
  explicit prerelease update tags now order `rc.10` after `rc.2` instead of
  using lexical string order.

## 0.10.0 -- 2026-12-03

### Highlights

- **Verified against `container` 1.7.x**, with the install offer pinned
  to the signed 1.7.1 installer.
- **Release artifacts are tighter end to end**: explicit notarization
  control, tag-anchored signing builds, and no canonical-name unsigned
  tarballs.

### Added

- **`cm --update` / `container distro update` now note when the
  installed `container` is behind the newest verified release** — the
  pin is also the compatibility ceiling, so a behind-pin install gets
  a one-line pointer at the current upstream release.

### Changed

- **`container` 1.7.x is verified**: the appRoot internals we depend
  on are unchanged in 1.7.1 (containerization 0.54.0), so the "has not
  been verified" warning no longer fires on it and the interactive
  install offer now pins the signed **1.7.1** installer. Verified
  against the running daemon: `system status` JSON, the sparse
  `rootfs.ext4` first-start lifecycle, `runtime-configuration.json`'s
  `rootFsOverride`, the machine plugin-state layout and `machine
  inspect` fields, `exec -w` dir creation, exit-code propagation, and
  plugin argv[1] discovery. The one behavioral change is cosmetic to
  us: `container list` now hides `cluster`-labeled containers
  alongside `machine` ones, and `cluster` containers are refused even
  by explicit id — our distro containers carry neither label.
- **Release packaging controls notarization explicitly** — signed builds
  still auto-notarize when `NOTARY_PROFILE` is set, but `--notarize` now
  makes notarization a hard requirement and `--no-notarize` suppresses an
  ambient profile for signed test builds; release uploads refuse packages
  without a stapled notarization ticket.
- **Release artifact provenance is tighter** (#50) — unsigned binstall
  tarballs now carry an explicit `-unsigned` name like the unsigned pkg,
  signing builds run from a git worktree of the exact release tag so a
  dirty or moving checkout cannot contaminate signed artifacts, and the
  upload script refuses to modify a release that is no longer a draft.
- **The built-in distro catalog tracks Microsoft's current WSL
  catalog** — adds AzureLinux and refreshes the AlmaLinux, Fedora,
  SUSE, Arch Linux, and openSUSE image URLs and hashes.
- **The `--env KEY=VALUE` secret-on-argv warning is interactive
  only** — it fires when stderr is a terminal and stays out of
  scripts and pipelines, where a heuristic nudge with no opt-out
  would only add noise to captured output. Flagged by CodeQL's
  `rust/cleartext-logging` rule.

### Fixed

- **Machines created with `container machine create --home` start in
  that home** — `cm` sessions, `--cd ~`, and the `HOME` passed to a
  machine command now read the account's home from `machine inspect`'s
  `userSetup.home` instead of assuming `/home/<user>` (still the
  fallback for machines whose inspect output predates the option).

### Dependencies

- **Dependency patch batch** — runtime, build-time, and CI dependency
  updates with no corresponding API change in this crate:
  - `ureq` 3.4.2 -> 3.5.2 and `ureq-proto` 0.6.4 -> 0.7.1:
    HTTP connection-reuse and transfer-encoding fixes, correct cookie
    formatting, response body limits applied after decoding, and macOS
    timeout handling.
  - `flate2` 1.1.10 -> 1.1.11: gzip/deflate correctness hardening,
    including truncated-stream detection and decoder reset handling.
  - `plist` 1.10.3 -> 1.10.5: ASCII plist parsing fixes.
  - `clap` 4.6.7 -> 4.6.10, `clap_derive` 4.6.7 -> 4.6.9,
    `clap_complete` 4.6.11 -> 4.6.12, `clap_mangen` 0.3.3 -> 0.3.4,
    and `syn` 3.0.6 -> 3.0.10: command-line derive, completion, and
    man-page maintenance updates.
  - `anyhow` 1.0.104 -> 1.0.105 and `sha2` 0.11.1 -> 0.11.3:
    maintenance patch updates.
  - `rustix` 1.1.5 -> 1.1.6 (transitive): clears the allowed
    RUSTSEC-2026-0486 unsoundness warning in its xattr handling.
  - CI actions: `EmbarkStudios/cargo-deny-action` v2.1.1 -> v2.1.5
    (cargo-deny 0.20.2 -> 0.22.x) and `Swatinem/rust-cache`
    v2.9.2 -> v2.9.3.

## 0.9.1 -- 2026-10-24

### Changed

- **`container` 1.6.x is verified**: the appRoot internals we depend
  on are unchanged in 1.6.0/1.6.1, so the "has not been verified"
  warning no longer fires on them and the interactive install offer
  now pins the signed **1.6.1** installer. Verified: the rootfs
  override mechanism, sparse `rootfs.ext4` lifecycle, machine
  plugin-state layout, `machine inspect` fields, `exec -w` dir
  creation, the `--masked-path`/`--read-only-path` `NONE` sentinel,
  `--ssh`, plugin argv[1] discovery, and `--arch` still overriding
  the new platform inference. `container export` still can't see an
  overridden rootfs — the scratch-container workaround stays (#15).

## 0.9.0 -- 2026-10-24

### Highlights

- **TLS root store picks up the emSign distrust**: this release exists
  to ship `rustls-webpki` 0.103.16 and `webpki-root-certs` 1.0.11,
  which remove the emSign roots whose misgenerated private keys are
  now public (RUSTSEC-2026-0382/0383) — details under Fixed.
- **`cm --env-file`**: pass secrets to the guest without putting them
  on any command line — including straight from the Keychain via a
  FIFO — and a warning now names `--env` entries that look like
  credentials.
- **Signed release builds cover the binstall tarball** too, and the
  README lists the expected signers for out-of-band verification.

### Added

- **Signed release builds now sign the `cargo-binstall` tarball too**:
  `build-pkg.sh --sign` emits a detached code signature
  (`*.tar.gz.sig` — `codesign --verify --detached=<sig> <tarball>`,
  same Developer ID Application identity as the binaries), and
  `GPG_KEY_ID` in `packaging/signing.local.conf` adds a `gpg
  --detach-sign` `.asc` on top. `upload-release-artifacts.sh` verifies
  the signatures and uploads them with the signed pkg; the README's
  new *Verifying downloads* section lists the expected signers
  (Developer ID certs, team ID, GPG fingerprint).
- **`cm --env-file FILE` and `container distro run --env-file FILE`**
  (#44): pass through upstream's env-file support (`KEY=VALUE` lines,
  `#` comments, bare `KEY` inherits; repeatable). The `container` CLI
  reads the file itself, so values never appear on any command line —
  and FIFOs work, so `--env-file <(printf 'TOKEN=%s\n' "$(security
  find-generic-password -s svc -w)")` pulls a secret straight from
  the Keychain. A literal `--env KEY=VALUE` whose name or value looks
  like a credential (`PASSWORD`, `*_TOKEN`, PEM blocks, `ghp_`/`sk-`
  prefixes...) now draws a one-line warning naming the variable, with
  the argv-free alternatives; `docs/cm.md` has a *Passing secrets*
  section and `security.md` T14 records exactly where `--env` values
  are visible.

### Changed

- **`cm-vs-wsl.md` now catalogs the remaining WSL differences** —
  idle teardown, `.wslconfig`, VHD formats, `--status` shape,
  `WSLENV`, networking modes, and live-export semantics — with the
  open questions tracked as issues: network modes (#43), `--env`
  exposure and safer secret delivery (#44), host config file (#45).
  `security.md` documents where `--env` values are visible (T14).
  It also notes `wsl --install --legacy` — which reads the catalog's
  old Store-appx `Distributions` array — has no `cm` equivalent.

### Fixed

- **Catalog `.wsl` installs now register the catalog NAME** (#40):
  `cm --install` on a catalog `.wsl` entry (e.g. Ubuntu) named the
  distro after the package's `oobe.defaultName` (`ubuntu-26-04`)
  instead of the entry's friendly name — matching `wsl --install`,
  which registers the manifest name. Direct `--from-file`/`import`
  keeps the package-provided name first, like `wsl --install
  --from-file`.
- **A removed default no longer leaves no default** (#41): the
  `default-distro` marker now converges on read — a stale `Distro`
  record repoints to the best remaining distro (like WSL moving the
  `*`), a `machine:<name>` pick stands while its machine is the
  effective pick, and `machine:` follows `container`'s default
  machine — so bare `cm`, `-d`, `-t`, and `container distro` commands
  always land on something real while anything exists. `cm -t` with
  no name now stops the effective default.
- **`cm -l -v -v` shows resources for stopped entries** (#42):
  stopped distros report their journaled platform and the host's
  resource pick bracketed (`[7]`/`[32G]`, "derived, not set"); running
  distros report DISK via their `rootFsOverride` (their disk isn't at
  `containers/<id>/rootfs.ext4`); stopped machines report
  cpus/memory/platform from `machine inspect` and DISK from their
  plugin-state rootfs.
- **TLS stack drops the distrusted emSign roots**: bumped
  `rustls-webpki` to 0.103.16 and `webpki-root-certs` to 1.0.11 for
  RUSTSEC-2026-0382/0383 — the removed root let paths through eMudhra
  intermediates whose misgenerated private keys are now public.

## 0.8.0 -- 2026-10-15

### Highlights

- **amd64 (x86-64) distros on Apple silicon**: `--arch amd64` selects
  x86-64 sources on install, import, and catalog installs — amd64-only
  entries like SLES become installable — and `container` runs the
  amd64 userspace translated under Rosetta on the arm64 kernel.
- **Terminal.app integration**: `cm --terminal` / `container distro
  terminal` opens a distro in Terminal under its own profile; profiles
  are now importable `.terminal` launcher files instead of plist
  writes, and `container distro sync-profiles` repairs and prunes the
  artifacts.
- **One binary, one install step**: `cm` is no longer built — it is an
  alias script for `container-distro cli` — and `container-distro
  install-all` sets up man pages, completions, the alias, and the
  `container distro` plugin in one shot.

### Added

- **amd64 (x86-64) distros on Apple silicon**: `--arch amd64` on
  `cm --install`/`--import`, `container distro create`/`import`, and
  `catalog install` selects x86-64 sources — catalog entries resolve
  their `Amd64Url` `.wsl` download (amd64-only entries like SLES become
  installable), images are fetched as `linux/amd64`, and imported
  rootfs archives are labeled `linux/amd64`. `container` auto-enables
  Rosetta, so the amd64 userspace runs translated on the arm64 kernel.
  The arch is journaled with the distro, so recreation/`set` keeps it.
- **`--arch` on listings**: `cm -l --arch ARCH` and
  `container distro list --arch ARCH` filter installed machines and
  distros to that arch; `cm -l -o --arch ARCH` and
  `container distro catalog list --arch ARCH` render the catalog for
  that arch (status columns match against the selected arch's source).

- **`cm --terminal` and `container distro terminal NAME`**: open a
  distro in Terminal.app — its `.terminal` profile imports into
  Terminal's settings and a window launches into the distro. On
  `cm --install`/`--import`, `--terminal` replaces the console launch,
  and either command journals an explicit `--terminal-profile` opt-in
  so `sync-profiles` keeps the profile rather than pruning it.
- **`container distro sync-profiles`**: regenerates the
  terminal-profile artifacts for every journaled distro — repairs
  files missing after an upgrade or cleanup, honors recorded opt-outs,
  and prunes artifacts (and marker-bearing imported profiles) for
  distros that no longer exist.
- **Terminal-profile intent flags**: `--terminal-profile` /
  `--no-terminal-profile` on `create`/`import`/`cm --install`/`set`
  pin generation (a pin beats the package's `windowsterminal.enabled`
  source intent); `set --reset terminal-profile` un-pins back to
  derived, re-arming generation when resolution returns to enabled.
- **File-access intent flags**: `--files` / `--no-files` on
  `create`/`import`/`set` record whether a distro may use host file
  access once the planned `container distro fs` ships (#27);
  `--restricted` presets the pin off and `set --reset files`
  un-pins back to derived. The flags only journal intent for now —
  no relay is published and nothing else consumes the value yet.

- **`container-distro install-all` / `uninstall-all`**: everything
  around the binary in one step — man pages and completions for both
  interfaces, the `cm` alias (plus `--alias wsl` etc.), and the
  `container distro` plugin. Run it after `cargo install`; the pkg
  payload is built by the same command (`--prefix /usr/local --stage
  DIR`). It replaces a `cm` binary from an older release, and
  `uninstall-all` removes only what is provably ours (#36).
- **`container distro cli`**: runs the full WSL-compatible `cm`
  interface from the plugin binary — `container distro cli -d NAME` is
  `cm -d NAME` — so a plugin-only install has it too.
- **`container distro version`**: prints the container-distro and
  `container` versions, like `cm --version`.
- **`container distro install-alias`/`uninstall-alias`**: aliases for
  `container-distro` itself; `cli --install-alias` makes a `cm`-style
  alias from the plugin binary.
- **`cm -v`** alone prints the version, as `wsl -v` does (`-l -v`
  stays `--verbose`).

### Changed

- **One binary.** `cm` is no longer built: it is an alias script for
  `container-distro cli`, installed by the pkg and by `install-all`,
  so every interface lives in the one binary and nothing has to find
  a sibling (#36). `cargo install container-distro` now installs only
  `container-distro` and removes an older `cm` binary — run
  `container-distro install-all` afterwards (and `uninstall-all`
  before `cargo uninstall`). The binstall tarball ships just the
  binary.
- **Aliases are scripts, not symlinks.** `--install-alias` writes a
  two-line `/bin/sh` script that runs this binary's chosen interface,
  so an alias can target either `cm` or `container distro`. A bare
  alias name now lands next to the alias you ran the command through
  (`wsl --install-alias wsl2` puts `wsl2` beside `wsl`), else next to
  the binary. Existing symlink aliases keep working; re-running
  `--install-alias` upgrades them.

- **Terminal.app profiles are launcher files.** Each distro gets a
  `terminal-profiles/NAME.terminal` profile file and a
  `terminal-cmds/NAME.sh` launcher script under
  `~/Library/Application Support/container-distro/` — plus an iTerm2
  dynamic profile — instead of writes into Terminal's plist that a
  running Terminal could silently drop on its next prefs flush.
  Double-clicking the `.terminal` file imports the profile into
  Terminal's settings and doubles as a launcher; `create`/`import`,
  `set --terminal-profile`, `rename`, and `sync-profiles` import it
  the same way. The imported profile just runs the launcher script,
  so later command changes apply without a re-import; the window
  closes on a clean exit and stays visible on a failed launch. A
  same-named profile you made yourself is never overwritten — ours
  imports as `NAME 1` — and a profile you delete in Terminal's
  settings stays deleted until `set --terminal-profile`,
  `distro terminal`, or `sync-profiles` explicitly re-imports it.
  All of these artifacts are `uchg`-locked so a guest with an
  rw-shared home can't rewrite a host launcher.
- **Importing a profile into a running Terminal briefly opens a
  window.** Terminal applies a `.terminal` file by launching it, so
  an import while Terminal is running opens a throwaway session whose
  window flashes open and exits at once — that's the profile landing,
  not a stray window. It can trigger on `create`/`import`,
  `set --terminal-profile`, `sync-profiles`, or `rename`. `NAME.sh`
  is never swapped out for it (the old import temporarily replaced
  the script), manual `NAME.sh CMD` runs are never swallowed, and
  `terminal NAME` always opens a real session.
- **Terminal launchers run `container distro run`** from the binary
  that generated them instead of whatever `cm` sat beside it or first
  on `PATH` — a plugin-only install no longer needs `cm` at all.
  `NAME.sh CMD…` now passes CMD as exact argv, like `run`, rather than
  through the guest shell (`NAME.sh sh -c '…'` for a pipeline).
  `container distro sync-profiles` rewrites existing launchers.

- **`cm --cd ~` follows the effective user.** `~`/`~/…` now expand to
  the `-u` user's guest home — root → `/root`, a named user → its
  home, an unmatched numeric uid → `/`; no `-u` keeps the provisioned
  user. Machine `container exec` resolves the same way.

### Fixed

- Locking and writing launch artifacts no longer follows symlinks: a
  link planted at a journal path could clear the `uchg` lock on the
  file it pointed to, and a link planted at a terminal launcher or the
  iTerm2 profile file got our launcher written to its target
  (security.md C13).
- `cm --terminal` / `container distro terminal` say *why* Terminal
  couldn't be driven — `osascript`'s message, plus where to grant the
  Automation permission when that's missing — instead of a bare
  "couldn't open the profile".
- `cm --unregister`/`distro delete` no longer print a stray "Can't get
  settings set" AppleScript error for distros with no Terminal
  profile — removal only touches settings sets carrying our marker.
- Deleting a distro's Terminal profile while Terminal runs now warns
  when the delete is refused — a running Terminal would otherwise
  silently restore the profile on its next prefs flush — and the
  warning points at the Automation permission when that's the cause.
- rustls 0.23.46 for RUSTSEC-2026-0349 — an unauthenticated
  ServerHello could poison the client's key-share prediction,
  downgrading later connections to classical-only key exchange
  ("harvest now, decrypt later" — no auth bypass).

### Technical details

- amd64 on systemd distros: init masks `systemd-binfmt.service` while
  the Rosetta registration is armed — its boot-time binfmt_misc flush
  would otherwise drop x86-64 handling mid-boot.
- A Terminal profile's command execs the launcher as
  `~/.container-distro/terminal-cmds/NAME.sh`, tilde-expanded through a
  `uchg`-locked symlink to the state dir: Terminal's `CommandString`
  isn't shell-parsed, so quoting can't save a path containing
  `Application Support`. The scripts, `.terminal` files, iTerm2
  profile, and the symlink itself are all `uchg`-locked.
- The running-Terminal import is one-shot: generation arms a
  `profile-import` sentinel in the distro's journal dir, and the
  import window's `container distro run --profile-launch` consumes it
  and exits instead of starting a session. Unlinking the sentinel is
  the one-shot, so only the import's own window exits early; an
  unconsumed sentinel expires after a minute — covering a launch a
  dormant Terminal drops — and a launcher run with a command never
  consumes it.
- Imported Terminal profiles run `container distro run -n NAME -w ~`
  and carry a `ContainerDistroDistro` marker so removal only touches
  what we made; `shellExitAction` closes the window on a clean exit.
- `cm --cd ~` resolves a named `-u` user's home live in the guest via
  `getent passwd` (NSS-aware), with an `/etc/passwd` fallback in the
  same exec.

## 0.7.0 -- 2026-10-13

### Added

- **Presets are a journaled tier, not a one-time default flip.** `--preset
  default|restricted|trusted` on `create`/`import`/`cm --install`
  (`--restricted`/`--trusted` are aliases) records the tier on the distro,
  and `container distro set --preset TIER` re-derives it later. Options
  you set with an explicit flag stay pinned across tier changes;
  everything else follows the tier — including chains like home-mount
  inheriting the *effective* automount mode. `set` reports what was
  re-derived and what stayed pinned.
- **`set --reset`**: un-pin one option back to derived (`--reset
  home-mount`, `--reset ssh`, …), clear a list (`--reset mounts`,
  `--reset publish`), or reset every pin to a tier (`--reset
  restricted` — also sets the preset).
- **Catalog installs record `source` intent**: the entry's curated
  home-mount request fills options nothing else sets and caps what a
  tier would raise (a `ro`-pinned entry stays `ro` under `--trusted`),
  but explicit flags always win.
- **`distro list` shows the tier model**: MOUNTS gains `~`/`~(ro)` and
  `automounts`/`automounts(ro)` tokens; JSON adds `mounts` (user mounts
  only — automounts are no longer journaled), `automounts` (computed
  shares, home included), `effectiveMounts`, and `preset`. CPUS/MEMORY
  show a pinned value plainly, the host's pick bracketed (`[8]`), or
  `-` when nothing is recorded — unpinned resources are no longer
  frozen into the journal at create, so a host upgrade just changes
  what future boots get.
- `cm --install` gains `--preset` and `--ssh`/`--no-ssh`.
- The built-in catalog is now Microsoft's `DistributionInfo.json`
  vendored under `vendor/microsoft/`, merged with the
  `src/catalog.json` overlay (upstream fields win, the overlay fills
  gaps); entries prefer a `.wsl` source and fall back to `Image`. A
  catalog-freshness check runs in the release gate and the MIT license
  ships in the pkg.
- **Content-keyed image reuse on import**: imported rootfs images get a
  shared `local/rootfs:<sha256>` dedup tag plus per-importer
  `local/{distro,machine}-<name>:imported-<sha>` tags; `rm`/
  `--unregister` untag the per-name refs, and unused shared tags are
  evicted oldest-first past a size budget.
- **macOS terminal profiles** (`windowsterminal.enabled`, default
  true): a Terminal.app settings set and an iTerm2 dynamic profile that
  launch `cm -d NAME`; refreshed on rename, removed on delete/
  `migrate --out`.
- A `wsl.conf` subset is honored for distros: init reads the live file
  at boot (mode-gated; snapshots in the journal). Host-side `cm`
  config and the remaining keys are still open work.
- Release builds ship a CycloneDX SBOM
  (`container-distro-X.Y.Z-sbom.cdx.json`) and embed their cargo
  dependency tree (built with `cargo auditable`), so `cargo audit bin`
  can inventory an installed copy. The pkg installer gains a license
  step.

### Changed

- **Automounts are computed at materialization, never stored.** The
  journal's mount list is user mounts only; legacy journals drop
  automount-derived entries on migration. A user mount wins a target
  collision against a computed automount, and `automount none` no
  longer removes a mount you added yourself.
- **Machine-tier SSH check is honest about the knob.** `cm --install
  --machine` and `migrate --out` warn when the resolved agent setting
  is off rather than refusing non-`rw` home-mounts outright —
  `container machine` forwards `SSH_AUTH_SOCK` at every boot
  regardless (upstream has no opt-out), so choosing `--machine` is the
  opt-in. Only an explicit opt-out still refuses: `--no-ssh` at
  install, or a distro with `set --no-ssh` recorded on migrate.
- **`cm --shutdown` stops the services it started**: `ensure_started`
  leaves a `services-started` marker when it ran `container system
  start`; `--shutdown` now `system stop`s when the marker exists and no
  machines/containers remain running. `--shutdown --system` stays the
  explicit big hammer.

### Fixed

- The journal drift check no longer reports drift for image refs that
  only differ in normalization, or for cpus/memory left unpinned at
  create.
- The pkg installer's welcome/conclusion pages carry `lang`/`viewport`
  metadata (HTML validity; Installer.app rendering unchanged).

## 0.6.0 -- 2026-10-11

### Added

- `cm --update` and `container distro update` — the `wsl --update`
  analog. Fetches a GitHub release pkg (latest or a named `vX.Y.Z`),
  verifies its SHA-256 against the API digest and its Developer ID
  signature and signing team against the installed binary, then hands
  it to Installer.app via `exec`. `--dry-run` resolves and verifies
  without installing; consent prompts cover downgrades, same-version,
  unsigned CI pkgs, team mismatch, and non-pkg installs (`--force`
  skips; non-tty refuses).
- Releases now ship a macOS `.pkg` installer and a `cargo-binstall`
  tarball (`cargo binstall container-distro` resolves the aarch64
  tarball) — installing no longer requires a Rust toolchain. The pkg
  stages binaries, the `container distro` plugin registration, man
  pages, completions, and license notices under `/usr/local`.
- `uninstall-container-distro.sh`, shipped in the pkg on Apple's
  `uninstall-container.sh` model: `-k` keeps per-user state, `-d` also
  deletes every distro, `sudo` only where needed, `-n` previews.
- `container distro delete --all` (alias `rm --all`) deletes the union
  of journaled distros and labeled containers.
- `--trusted` preset — the mirror of `--restricted`: rw home, rw
  automount, SSH agent forwarded.
- Mount options on `MountSpec`: `SRC:DST[:opt,...]` whitelisted to
  `ro`/`rw` plus guest flags (`nosuid`, `nodev`, `noexec`, `noatime`,
  `nodiratime`, `relatime`, `sync`, `dirsync`); `--automount` shares
  get `nosuid,nodev` automatically.
- Draft security policy (`SECURITY.md`).

### Changed

- **Home share and SSH agent are now trust-tiered.** Ad-hoc distros
  (`create` / `import` / `--from-file` / bare image refs) default to no
  home mount and no agent forwarding; only installs resolved through a
  catalog (built-in or `--catalog FILE`) keep the full WSL-style
  exposure, and catalog entries can pin their own via an optional
  `HomeMount` field. `--restricted` beats an explicit `--home-mount
  rw`. `container machine` can't honor agent-off (upstream forwards
  `SSH_AUTH_SOCK` unconditionally), so `cm --install --machine` and
  `cm --migrate --machine` are refused below rw home — `--trusted` is
  the opt-in.
- Test seams are gated behind a per-invocation `--dev` flag on both
  binaries (`CONTAINER_DISTRO_RELEASES_URL` release lookups and a
  non-default `CONTAINER_CLI`), so a planted environment variable can't
  steer a privileged path.

## 0.5.0 -- 2026-10-10

### Added

- Journaled distro state: a stopped distro is now only its journal —
  `spec.json` + `rootfs.ext4`, `uchg`-locked under `~/Library/
  Application Support/container-distro/distros/<name>/`. `start`
  materializes a fresh container from the journaled spec and `stop`
  dismantles it, so configuration a guest or stray `container` command
  writes into runtime state can never survive a restart; `start` also
  diffs a found-running container's reconstructed spec against the
  journal and warns per-field.
- `container distro rename` and `cm --rename OLD NEW`; `--machine` /
  `--distro` selectors disambiguate a name present in both backends.
- `container distro catalog list|info|install|cache|purge` — the same
  installable catalog `cm --list --online` uses; `catalog info`
  reports the full entry plus matching cache/image/machine/distro
  state (`--format json`).
- `cm --migrate NAME` converges a name onto the selected backend: a
  machine migrates in carrying its disk, a pre-journal distro is
  adopted, and `--machine` migrates a distro out.
- Missing-`container` install offer: on a terminal, the first command
  offers to download the pinned, SHA-256-verified signed installer pkg
  and opens it in Installer.app (`CONTAINER_DISTRO_NO_INSTALL_OFFER=1`
  opts out). Non-interactive failures print real install instructions,
  and `cm --version` reports `container: not installed` instead of
  erroring.
- Distro journals record provenance (`origin`: creation time, the
  creating build's version, and source — image / file / `.wsl`
  download / machine / adopted); `list` shows journal creation time
  for stopped distros and prefers the recorded source over generated
  `local/distro-*` image refs.

### Changed

- **Upgrading:** distros created by ≤0.4.2 are adopted automatically
  on first contact — the journal is written `uchg`-locked and the
  disk and live config carry over. Once the one-time `journalized`
  marker lands, journal-less containers are refused until adopted via
  `container distro migrate NAME` or `cm --migrate NAME`. Leftover
  `preserved/` `set`-staging pairs fold into the journal; the
  auto-adoption pass sunsets in the 1.1 line.
- `cm --install` and `cm --import` now create **distros** by default;
  `--machine` opts back into `container machine`. `--machine` /
  `--distro` are backend selectors on every name-resolving action
  (`-d`, `-t`, `-s`, `--unregister`, `--export`, `--forward`,
  `--install`, `--import`, `--migrate`, `--rename`).
- Cross-backend name collisions are refused on every create path —
  `create` / `import` / `catalog install` / `migrate` / `rename` and
  their machine equivalents — unless `--force` opts in (`cm` resolves
  a shared name to the distro, so a collision used to shadow the
  machine silently). `cm -l` and catalog views now list same-named
  pairs as two rows annotated `(machine)` / `(distro)`.
- `install-plugin` / `uninstall-plugin` resolve `container` as the
  invoking user, then self-elevate via `sudo` only when the plugin dir
  isn't user-writable — a no-op reinstall no longer prompts, and the
  docs drop the `sudo` prefix.
- Materialized distro containers get machine-style randomized ids
  (`<name>-<6hex>`); per-distro init assets live inside the journal
  dir and refresh on every materialize.
- `install-man` / `uninstall-man` prune stale generated
  `container-distro-*.1` pages left behind by removed subcommands
  (foreign or hand-written pages warn and stay).
- `export` of a stopped distro uses the same scratch-container +
  clonefile workaround as machine export — `container export` still
  can't read a journaled disk directly.

### Fixed

- `cm --install` names a catalog install after the entry (`ubuntu`,
  matching `wsl --install` registering `Ubuntu`) instead of deriving
  `ubuntu-latest` from the resolved image ref.

## 0.4.2 -- 2026-10-08

### Changed

- Packaging: the repository is now a single crate at the root —
  `cargo install --path .` installs **both** `cm` and
  `container-distro` (previously `cargo install --path crates/cm` plus
  `cargo install --path crates/container-distro`). The crate now
  carries crates.io publish metadata (repository, homepage,
  `rust-version`); no functional changes to either command.
- **Upgrading:** `cargo` refuses to overwrite a binary owned by
  another package, so a plain `cargo install --path .` will fail on
  the existing `cm` binary from the retired `cm` package. Use
  `--force` or uninstall it first:

  ```bash
  cargo install --force --path .
  # or: cargo uninstall cm && cargo install --path .
  ```

  If the `container distro` plugin was registered, re-run
  `sudo container-distro install-plugin` to refresh its copied binary.

## 0.4.1 -- 2026-10-08

### Fixed

- Release automation: the tag-triggered draft release extracts the
  changelog notes with `awk` instead of `sed | head -n -1` — negative
  `head` counts are GNU-only and the workflow runs on macOS (BSD
  tools). No functional changes to `cm`/`container-distro`.

## 0.4.0 -- 2026-10-08

> Tag exists but no GitHub Release was published — the release
> workflow's notes extraction failed on the GNU-only `head` flag
> (fixed in 0.4.1). Everything listed below is in 0.4.1.

### Added

- Distro catalog: `cm --list --online` shows a curated catalog in a
  `DistributionInfo.json` superset (Microsoft's own manifest parses via
  `--catalog`). `--install` resolves catalog names, and `--from-image`
  / `--from-file` import `.wsl` packages; catalog `.wsl` downloads are
  SHA-256-verified into a content-addressed cache managed via
  `--list --cache` and `--purge-cache`.
- `cm -l -o -v` annotates catalog entries with local state: `LOCAL`
  (`pulled` image / `cached` `.wsl` / `downloading`) and `INSTANCES`
  (machines and distros installed from the entry, running marked);
  `-v -v` adds `SOURCE`/`REF`.
- `cm --export` / `--import` cover `container machine`s: export clones
  the rootfs via a scratch container, import wraps the tar as an OCI
  image and retries the generic first-boot flake. `--import --distro`
  imports a distro.
- `container distro migrate --out` converts a distro into a
  `container machine`; `--in` selects machine-to-distro explicitly
  (still the default direction).

### Fixed

- Guest-reachable state hardened against tampering from a distro on an
  rw home share (security.md T6): init assets now install next to the
  plugin binary outside `$HOME`, and the per-user fallback `sbin.distro`
  dirs, `default-distro`, and `preserved/` staging are `uchg`-locked.

## 0.3.0 -- 2026-10-06

### Added

- Shell completions for `cm` and `container-distro` -- bash, zsh, and
  fish scripts generated from the CLI definitions at install time
  (`cm --install-completions`, `container-distro install-completions`).

### Changed

- `/Volumes` automounts are tracked separately from user mounts and
  reconciled live: the `automount` label is a `rw`/`ro`/`none` tri-state
  (`--automount[=MODE]` -- `ro` mounts read-only, `--no-automount` drops
  them), re-scanned on every `set` and refreshed when a stopped distro
  starts -- attaching or ejecting a volume no longer needs manual
  `set --add-volume`/`--rm-volume` fix-up.
- `import` labels its rootfs images (`…distro=<name>`,
  `…imported-from=<tar>`); image cleanup on `rm`/`set` matches that
  label instead of the `local/distro-<name>:` name prefix.
- `--publish` warns when the host address isn't loopback, and each boot
  lists the distro's published listeners.

### Fixed

- C8: the idle PID-1 loop now reaps orphaned zombie processes.
- C11: `uninstall-plugin` removes only the files `install` wrote and
  leaves foreign files/dirs in place.

## 0.2.0 -- 2026-10-06

First tagged release: `cm`, a WSL-shaped CLI over `container machine`,
plus `container distro` -- machine-like distros the same commands treat
as first-class.

- `cm`: WSL argument semantics (`-d`, `-e`, `--`), `cm -l` listing,
  `--shutdown`, `--terminate`, `--unregister`, `--set-default`,
  `--install` (machines and distros), experimental `--forward`,
  `--install-alias`, self-installing man pages.
- `container distro`: create/run/exec/list/inspect/start/stop/rm,
  crash-safe `set` that keeps the rootfs, `export`/`import`, machine
  `migrate`, mounts outside `$HOME`, `--publish`, `--automount`,
  `--home-mount`, `--restricted` preset, `install-plugin`.
