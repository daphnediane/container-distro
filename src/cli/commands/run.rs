/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! `container distro run`.

use std::os::unix::process::CommandExt;

use anyhow::Result;
use clap::Args;

use crate::container::GuestEnv;
use crate::distro::{self, RunOpts};

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Started from one of our terminal profiles (generated launchers
    /// pass it): a launch with no command consumes a pending silent
    /// profile import and exits instead of opening a session
    #[arg(long, hide = true)]
    pub profile_launch: bool,
    /// Distro (default distro if omitted)
    #[arg(short = 'n', long)]
    pub name: Option<String>,
    /// Run as USER (name or uid[:gid]); default: your account
    #[arg(short, long, conflicts_with = "root")]
    pub user: Option<String>,
    /// Run as root
    #[arg(long)]
    pub root: bool,
    /// Working directory (default: the current directory if it is
    /// under the shared home, else the guest home)
    #[arg(short = 'w', long = "workdir", visible_alias = "cwd")]
    pub workdir: Option<String>,
    /// Environment variable KEY=VALUE (or KEY to inherit)
    #[arg(short, long)]
    pub env: Vec<String>,
    /// Read environment variables from FILE (KEY=VALUE lines; `#`
    /// comments and blank lines ignored; a bare KEY inherits). Values
    /// never appear on any command line
    #[arg(long, value_name = "FILE")]
    pub env_file: Vec<String>,
    /// Deliver a secret as a 0600 file for this session only; the
    /// command sees NAME_FILE=<path>. Bare NAME uses the distro's
    /// definition of NAME if it has one, else $NAME; SOURCE is env:VAR,
    /// file:PATH (FIFOs work), or keychain:SERVICE. The value never
    /// appears on a command line or in an environment
    #[arg(long, value_name = "NAME[=SOURCE]")]
    pub secret: Vec<String>,
    /// Don't deliver the distro's auto (or Terminal) secrets this session
    #[arg(long)]
    pub no_auto_secrets: bool,
    /// Run the command line through the user's shell (`$SHELL -c`)
    #[arg(long)]
    pub shell: bool,
    /// Interactive shell is non-login
    #[arg(long)]
    pub no_login: bool,
    /// Command and arguments (default: a login shell)
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub command: Vec<String>,
}

/// Replace this process with `container exec` in the distro.
pub(super) fn run(args: RunArgs) -> Result<()> {
    let RunArgs {
        profile_launch,
        name,
        user,
        root,
        workdir,
        env,
        env_file,
        secret,
        no_auto_secrets,
        shell,
        no_login,
        command,
    } = args;
    let env = GuestEnv {
        vars: env,
        files: env_file,
    };
    env.warn_secrets("container-distro");
    // The window `open` launched to import the profile: its job is
    // done once Terminal has loaded the settings set.
    if profile_launch
        && command.is_empty()
        && let Some(n) = name.as_deref()
        && distro::take_import(n)
    {
        return Ok(());
    }
    let mut cmd = distro::run_command(RunOpts {
        name,
        user,
        root,
        workdir,
        env,
        shell,
        no_login,
        command,
        secrets: distro::parse_requests(&secret)?,
        no_auto_secrets,
        profile_launch,
    })?;
    Err(anyhow::Error::from(cmd.exec()).context("failed to exec `container exec`"))
}
