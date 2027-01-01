//! `rigg installer ...`, run by the installer and the uninstaller (`docs/api/installer.md`).
//! The logic lives in `rigg_core::installer`; this file only prints.

use anyhow::{Result, anyhow};
use rigg_core::installer::{self, PathChoice};
use rigg_core::setup::with_real_env;
use std::process::ExitCode;

/// "No" (not on PATH) or "not everything" (files in use): neither success nor an error.
const NOT_QUITE: u8 = 3;

#[derive(clap::Subcommand)]
pub enum InstallerCmd {
    /// Put rigg's commands in place after the files are copied
    Prepare {
        #[arg(long, value_enum)]
        path: PathArg,
    },
    /// Is rigg on the user PATH? (exit code 0 or 3)
    Status,
    /// What uninstalling takes away
    Preview,
    /// Take rigg off PATH and delete its data
    Remove,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum PathArg {
    Add,
    Remove,
    Keep,
}

pub fn run(cmd: InstallerCmd) -> Result<ExitCode> {
    match cmd {
        InstallerCmd::Prepare { path } => {
            let path = match path {
                PathArg::Add => PathChoice::Add,
                PathArg::Remove => PathChoice::Remove,
                PathArg::Keep => PathChoice::Keep,
            };
            for w in installer::real_prepare(path).map_err(|e| anyhow!(e))? {
                eprintln!("rigg: {w}");
            }
            Ok(ExitCode::SUCCESS)
        }
        InstallerCmd::Status => {
            let on = with_real_env(installer::on_path)
                .and_then(|r| r)
                .map_err(|e| anyhow!(e))?;
            Ok(if on {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(NOT_QUITE)
            })
        }
        InstallerCmd::Preview => {
            let text = with_real_env(installer::leaving)
                .and_then(|r| r)
                .map_err(|e| anyhow!(e))?
                .text();
            if !text.is_empty() {
                outln!("{text}");
            }
            Ok(ExitCode::SUCCESS)
        }
        InstallerCmd::Remove => {
            let left = with_real_env(installer::remove)
                .and_then(|r| r)
                .map_err(|e| anyhow!(e))?;
            for item in &left {
                eprintln!("in use: {}", item.display());
            }
            Ok(if left.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(NOT_QUITE)
            })
        }
    }
}
