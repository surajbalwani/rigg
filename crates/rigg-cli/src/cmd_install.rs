//! install, uninstall, default, use.

use crate::ops::{self, Usage};
use crate::ui::ProgressLine;
use anyhow::Result;
use rigg_core::install::{CancelToken, Progress, Stage};
use rigg_core::ops::{self as core_ops, Env};
use rigg_core::{Tool, config, paths, shims};
use std::process::ExitCode;

/// Turns the installer's progress updates into the text of the progress line.
///
/// Order of a normal install: `Fetching release index…` (optional), `Checking release
/// signature…` (the signed SHASUMS256.txt, fetched before the archive), `Downloading node
/// v…`, `Verifying…` (the archive's SHA-256), `Extracting…`, then the caller prints
/// `Installed node v…`.
#[derive(Default)]
struct StageLines {
    last: Option<Stage>,
}

impl StageLines {
    /// The line to show and whether it is "forced" (the first update of a stage: the only
    /// ones printed when stderr is not a terminal). `None` for nothing to show.
    fn next(&mut self, p: &Progress, version: &str) -> Option<(String, bool)> {
        let force = self.last != Some(p.stage);
        self.last = Some(p.stage);
        let text = match p.stage {
            Stage::FetchingIndex => "Fetching release index…".to_string(),
            Stage::VerifyingSignature => "Checking release signature…".to_string(),
            Stage::VerifyingHash => "Verifying…".to_string(),
            Stage::Downloading if p.total > 0 => {
                let mb = |b: u64| b as f64 / 1_048_576.0;
                format!(
                    "Downloading node v{version}  {:.1}/{:.1} MB  {}%",
                    mb(p.downloaded),
                    mb(p.total),
                    p.downloaded * 100 / p.total
                )
            }
            Stage::Downloading => format!("Downloading node v{version}"),
            Stage::Extracting => "Extracting…".to_string(),
            Stage::Done => return None,
        };
        Some((text, force))
    }
}

/// Install the Node version matching `spec`. Returns the exact version and whether it was
/// already installed. Prints the progress line; the caller prints the outcome.
pub fn install_node_spec(spec: &str) -> Result<(String, bool)> {
    let env = Env::new(paths::home()?);
    // An exact version that is already on disk needs no network at all.
    let plan = core_ops::plan_install(&env, spec, &mut || {}, &mut |note| {
        eprintln!("rigg: {note}")
    })?;
    if plan.already_installed {
        return Ok((plan.version, true));
    }

    let mut line = ProgressLine::new();
    let mut stages = StageLines::default();
    let result = core_ops::install_planned(&env, &plan, &CancelToken::new(), &mut |p| {
        if let Some((text, force)) = stages.next(&p, &plan.version) {
            line.set(&text, force);
        }
    });
    line.finish();
    let done = result?;
    outln!("Installed node v{}", done.version);
    Ok((done.version, false))
}

/// After an install: make sure a global default exists and the shims are in place.
fn after_install(version: &str) -> Result<()> {
    let mut env = Env::new(paths::home()?);
    match shims::shim_source() {
        Ok(src) => env.shim_source = Some(src),
        Err(e) => eprintln!("rigg: warning: could not put rigg's files in place: {e:#}"),
    }
    if core_ops::after_install(&env, version, &mut |w| eprintln!("rigg: warning: {w}"))? {
        outln!("Set as default");
    }
    Ok(())
}

pub fn install(args: &[String]) -> Result<ExitCode> {
    let (tool, spec) = ops::split_tool_spec(args, false)?;
    ops::require_supported(tool)?;
    let spec = match spec {
        Some(s) => s,
        None => ops::current_for_cwd()?
            .map(|c| c.spec)
            .unwrap_or_else(|| "lts/*".to_string()),
    };
    let (version, already) = install_node_spec(&spec)?;
    if already {
        outln!("node v{version} is already installed");
    }
    after_install(&version)?;
    Ok(ExitCode::SUCCESS)
}

pub fn uninstall(args: &[String], force: bool) -> Result<ExitCode> {
    let (tool, spec) = ops::split_tool_spec(args, true)?;
    ops::require_supported(tool)?;
    let spec = spec.unwrap_or_default();
    let done = core_ops::uninstall_node(&paths::home()?, &spec, force)?;
    let mut env = Env::new(paths::home()?);
    env.shim_source = shims::shim_source().ok();
    core_ops::after_uninstall(&env, &mut |w| eprintln!("rigg: warning: {w}"));
    if done.cleared_default {
        outln!("Cleared the global default");
    }
    outln!("Uninstalled node v{}", done.version);
    Ok(ExitCode::SUCCESS)
}

pub fn set_default(args: &[String], install_missing: bool) -> Result<ExitCode> {
    let (tool, spec) = ops::split_tool_spec(args, true)?;
    ops::require_supported(tool)?;
    let spec = spec.unwrap_or_default();
    let installed = ops::installed_sorted()?;
    let version = if install_missing && ops::match_installed(&spec, &installed).is_none() {
        let (v, already) = install_node_spec(&spec)?;
        if already {
            outln!("node v{v} is already installed");
        }
        after_install(&v)?;
        config::set_default(&paths::config_file()?, Tool::Node, &v)?;
        v
    } else {
        core_ops::set_default_node(&paths::home()?, &spec)?
    };
    outln!("Default node set to v{version}");
    Ok(ExitCode::SUCCESS)
}

pub fn use_cmd(args: &[String], global: bool) -> Result<ExitCode> {
    if global {
        return set_default(args, false);
    }
    let (tool, spec) = ops::split_tool_spec(args, true)?;
    ops::require_supported(tool)?;
    let spec = spec.unwrap_or_default();
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(Usage("missing version spec".into()).into());
    }
    let dir = ops::cwd()?;
    let pinned = core_ops::pin_project(&paths::home()?, &dir, spec)?;
    let name = pinned
        .file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    outln!("Pinned node {spec} for {} ({name})", dir.display());
    if !pinned.installed {
        eprintln!("node {spec} isn't installed yet. Run: rigg install");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(stage: Stage, downloaded: u64, total: u64) -> Progress {
        Progress {
            stage,
            downloaded,
            total,
        }
    }

    /// What `rigg install` prints on stderr when it is not a terminal: the forced lines.
    fn non_terminal_lines(updates: &[Progress]) -> Vec<String> {
        let mut stages = StageLines::default();
        updates
            .iter()
            .filter_map(|u| stages.next(u, "24.12.0"))
            .filter(|(_, force)| *force)
            .map(|(text, _)| text)
            .collect()
    }

    #[test]
    fn progress_lines_follow_the_documented_order() {
        let updates = [
            p(Stage::FetchingIndex, 0, 0),
            p(Stage::VerifyingSignature, 0, 0),
            p(Stage::Downloading, 0, 0),
            p(Stage::Downloading, 0, 36_000_000),
            p(Stage::Downloading, 18_000_000, 36_000_000),
            p(Stage::Downloading, 36_000_000, 36_000_000),
            p(Stage::VerifyingHash, 0, 0),
            p(Stage::Extracting, 0, 0),
            p(Stage::Done, 36_000_000, 36_000_000),
        ];
        assert_eq!(
            non_terminal_lines(&updates),
            vec![
                "Fetching release index…",
                "Checking release signature…",
                "Downloading node v24.12.0",
                "Verifying…",
                "Extracting…",
            ]
        );
    }

    #[test]
    fn verifying_never_comes_before_downloading() {
        // A fresh install: the signature check is labelled differently from the hash check.
        let updates = [
            p(Stage::VerifyingSignature, 0, 0),
            p(Stage::Downloading, 0, 0),
            p(Stage::VerifyingHash, 0, 0),
        ];
        let lines = non_terminal_lines(&updates);
        let verifying = lines.iter().position(|l| l == "Verifying…").unwrap();
        let downloading = lines
            .iter()
            .position(|l| l.starts_with("Downloading"))
            .unwrap();
        assert!(downloading < verifying, "{lines:?}");
        assert!(!lines[..downloading].iter().any(|l| l == "Verifying…"));
    }

    #[test]
    fn the_download_line_shows_megabytes_and_percent() {
        let mut stages = StageLines::default();
        let (text, force) = stages
            .next(&p(Stage::Downloading, 19_088_000, 37_748_736), "24.22.3")
            .unwrap();
        assert!(force);
        assert_eq!(text, "Downloading node v24.22.3  18.2/36.0 MB  50%");
        let (_, force) = stages
            .next(&p(Stage::Downloading, 20_000_000, 37_748_736), "24.22.3")
            .unwrap();
        assert!(!force, "only the first update of a stage is forced");
    }
}
