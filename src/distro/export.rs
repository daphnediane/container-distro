/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! `export`: a distro rootfs as a tar.

use super::adopt::ensure_journal;
use super::converge::converge;
use super::create::ensure_running_locked;
use super::find;
use super::journal::{DistroLock, container_dir, journal_fs_path, refresh_conf_snapshots};
use super::machine::{ScratchContainer, export_scratch_name, scratch_image};
use crate::container;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::Path;

/// Refuse an existing output directory before `container export` runs.
/// Upstream refused it too as of `container` 1.8.0; keeping the local
/// check gives the same failure on older verified releases.
pub(super) fn check_export_output(o: &Path) -> Result<()> {
    if o.is_dir() {
        bail!("export output `{}` is an existing directory", o.display());
    }
    Ok(())
}

/// `container distro export`. `container export` snapshots
/// `containers/<id>/rootfs.ext4` literally — a distro mounts its disk
/// from the journal via `rootFsOverride`, so export can't see it (the
/// same gap `export_machine` works around). The workaround is the same
/// too: clone the journaled disk into a scratch container that exports
/// normally, then delete it. A running distro is stopped for a
/// crash-consistent clone, then restarted.
pub fn export(name: &str, output: Option<&Path>) -> Result<()> {
    super::ensure_runtime_ready()?;
    container::warn_unverified_version();
    container::warn_export_security();
    ensure_journal(name)?;
    if !crate::runtime::runtime()?
        .capabilities()
        .external_mutable_rootfs
    {
        bail!("distro export is not implemented yet for the selected runtime backend");
    }
    let mut lock = DistroLock::acquire(name)?;
    if let Some(o) = output {
        check_export_output(o)?;
    }
    let scratch = ScratchContainer::create(
        &export_scratch_name(name),
        &scratch_image(lock.spec()?.image.as_str())?,
        name,
    )?;
    // Stop + converge before cloning — a running disk's clone would
    // only be crash-consistent.
    let was_running = if let Some(info) = find(name).ok().filter(|i| i.is_running()) {
        if let Ok(spec) = lock.spec() {
            refresh_conf_snapshots(name, info.id(), &spec);
        }
        crate::runtime::runtime()?.stop_container(info.id())?;
        true
    } else {
        false
    };
    converge(name, &lock)?;
    let cloned = (|| -> Result<()> {
        let src = journal_fs_path(name)?;
        if !src.is_file() {
            bail!("distro `{name}` has no root filesystem to export (it has never been started)");
        }
        // `fs::copy` is a clonefile on APFS — instant and copy-on-write.
        fs::copy(&src, container_dir(&scratch.0)?.join("rootfs.ext4"))
            .with_context(|| format!("failed to clone {}", src.display()))?;
        Ok(())
    })();
    if was_running && let Err(e) = ensure_running_locked(name, &mut lock) {
        eprintln!("container-distro: warning: failed to restart distro `{name}`: {e:#}");
    }
    cloned?;
    crate::runtime::runtime()?.export_container(&scratch.0, output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn export_output_rejects_directories() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_export_output(dir.path()).is_err());
        // A missing path and an existing regular file are both fine —
        // `export` refuses only when it would clobber a directory.
        let missing = dir.path().join("out.tar");
        assert!(check_export_output(&missing).is_ok());
        let file = dir.path().join("exists.tar");
        fs::write(&file, b"").unwrap();
        assert!(check_export_output(&file).is_ok());
    }
}
