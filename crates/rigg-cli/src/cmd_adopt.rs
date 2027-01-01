//! `rigg adopt <path> [--dry-run] [--json]` (M2.3, `docs/api/adopt.md`). The logic lives in
//! `rigg_core::adopt`; this file only prints.

use crate::ui::ProgressLine;
use anyhow::Result;
use rigg_core::adopt::{
    self, AdoptDeps, AdoptError, AdoptPlan, AdoptProgress, AdoptStage, Adopted,
};
use rigg_core::install::CancelToken;
use rigg_core::jobs;
use rigg_core::setup::Shadow;
use rigg_core::{paths, platform, setup, shims};
use std::cell::RefCell;
use std::path::Path;
use std::process::ExitCode;

/// `1234567` as `1,234,567`.
fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `98 MB`, or KB below one megabyte.
fn size(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    if bytes < MB {
        format!("{} KB", (bytes / 1024).max(1))
    } else {
        format!("{} MB", (bytes + MB / 2) / MB)
    }
}

fn files(n: u64) -> String {
    format!("{} file{}", group(n), if n == 1 { "" } else { "s" })
}

/// What `--dry-run` prints.
fn render_plan(p: &AdoptPlan) -> Vec<String> {
    if p.already_installed {
        return vec![format!(
            "Node.js {} is already in rigg ({}). Nothing to copy.",
            p.version,
            p.to.display()
        )];
    }
    let mut lines = vec![format!(
        "Would copy Node.js {} ({}, {}) from {} to {}. The original stays where it is.",
        p.version,
        files(p.files),
        size(p.bytes),
        p.from.display(),
        p.to.display()
    )];
    lines.extend(p.warnings.iter().map(|w| format!("warning: {w}")));
    if p.will_set_default {
        lines.push("It would become rigg's default.".into());
    }
    lines
}

/// The first line(s) after a real adopt.
fn render_result(a: &Adopted) -> Vec<String> {
    if a.already_installed {
        return vec![format!(
            "Node.js {} is already in rigg ({}). Nothing was copied.",
            a.version,
            a.to.display()
        )];
    }
    let mut lines = vec![format!(
        "Adopted Node.js {} into rigg ({}).",
        a.version,
        a.to.display()
    )];
    if a.set_as_default {
        lines.push("Set as default".into());
    }
    lines
}

/// What to do about the original: setup's fix when it shadows rigg, else a plain reminder.
fn next_step(from: &Path, shadows: &[Shadow]) -> String {
    let from = from.to_string_lossy();
    shadows
        .iter()
        .find(|s| platform::path_entries_equal(&s.dir, &from))
        .map(|s| s.fix_adopted.clone())
        .unwrap_or_else(|| "You can uninstall the original when you're ready.".to_string())
}

fn copy_line(done: u64, total: u64) -> String {
    if total == 0 {
        return "Copying…".to_string();
    }
    let mb = |b: u64| b as f64 / 1_048_576.0;
    format!(
        "Copying  {:.1}/{:.1} MB  {}%",
        mb(done),
        mb(total),
        done * 100 / total
    )
}

/// Print a refusal (on stdout as JSON with `--json`, else on stderr) and exit 1.
fn refuse(e: &AdoptError, as_json: bool) -> Result<ExitCode> {
    let j = jobs::error_from_adopt(e);
    if as_json {
        outln!("{}", serde_json::to_string_pretty(&j).unwrap_or_default());
    } else {
        eprintln!("rigg: {}", j.message);
        if let Some(h) = &j.hint {
            eprintln!("      {h}");
        }
    }
    Ok(ExitCode::FAILURE)
}

pub fn adopt(path: &Path, dry_run: bool, as_json: bool) -> Result<ExitCode> {
    let home = paths::home()?;
    let mut deps = AdoptDeps::real();
    if dry_run {
        return match adopt::plan(&home, path, &deps) {
            Ok(p) if as_json => {
                outln!("{}", serde_json::to_string_pretty(&p)?);
                Ok(ExitCode::SUCCESS)
            }
            Ok(p) => {
                for l in render_plan(&p) {
                    outln!("{l}");
                }
                Ok(ExitCode::SUCCESS)
            }
            Err(e) => refuse(&e, as_json),
        };
    }

    match shims::shim_source() {
        Ok(src) => deps = deps.with_shim_source(Some(src)),
        Err(e) => eprintln!("rigg: warning: could not put rigg's files in place: {e:#}"),
    }
    let line = RefCell::new(ProgressLine::new());
    let result = adopt::adopt(
        &home,
        path,
        &deps,
        &|p| match p {
            AdoptProgress::Stage(AdoptStage::Verify) => line.borrow_mut().set("Verifying…", true),
            AdoptProgress::Stage(AdoptStage::Copy) => line.borrow_mut().set("Copying…", true),
            AdoptProgress::Stage(AdoptStage::Finalize) => {
                line.borrow_mut().set("Finalizing…", true)
            }
            AdoptProgress::Copy { done, total } => line
                .borrow_mut()
                .set(&copy_line(done, total), total > 0 && done >= total),
            AdoptProgress::Warn(w) => eprintln!("rigg: warning: {w}"),
        },
        &CancelToken::new(),
    );
    line.borrow_mut().finish();
    let done = match result {
        Ok(d) => d,
        Err(e) => return refuse(&e, as_json),
    };
    if as_json {
        outln!("{}", serde_json::to_string_pretty(&done)?);
        return Ok(ExitCode::SUCCESS);
    }
    for l in render_result(&done) {
        outln!("{l}");
    }
    let shadows = setup::real_status()
        .map(|s| s.shadowed_by)
        .unwrap_or_default();
    outln!("{}", next_step(&done.from, &shadows));
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigg_core::detect::toolchains::{InstallSource, ToolchainId};
    use rigg_core::setup::ShadowScope;
    use std::path::PathBuf;

    fn plan() -> AdoptPlan {
        AdoptPlan {
            version: "26.13.1".into(),
            from: PathBuf::from(r"C:\Program Files\nodejs"),
            to: PathBuf::from(r"C:\Users\me\AppData\Local\rigg\versions\node\26.13.1"),
            bytes: 98 * (1 << 20),
            files: 1234,
            already_installed: false,
            will_set_default: false,
            warnings: vec![],
        }
    }

    fn shadow(dir: &str) -> Shadow {
        Shadow {
            toolchain: ToolchainId::Node,
            dir: dir.into(),
            scope: ShadowScope::Machine,
            source: InstallSource::NodeInstaller,
            fix: format!(
                "Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg), or remove {dir}."
            ),
            fix_adopted: format!(
                "Uninstall Node.js from Windows Settings > Apps, or remove {dir}."
            ),
        }
    }

    #[test]
    fn numbers_are_grouped_and_sizes_rounded() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(1_234_567), "1,234,567");
        assert_eq!(size(98 * (1 << 20)), "98 MB");
        assert_eq!(size(112_643_829), "107 MB");
        assert_eq!(size(500), "1 KB");
        assert_eq!(size(300 * 1024), "300 KB");
        assert_eq!(files(1), "1 file");
        assert_eq!(files(1234), "1,234 files");
    }

    #[test]
    fn the_dry_run_text_names_the_copy_and_says_the_original_stays() {
        let lines = render_plan(&plan());
        assert_eq!(
            lines[0],
            r"Would copy Node.js 26.13.1 (1,234 files, 98 MB) from C:\Program Files\nodejs to C:\Users\me\AppData\Local\rigg\versions\node\26.13.1. The original stays where it is."
        );
        assert_eq!(lines.len(), 1, "no default note when one exists");
    }

    #[test]
    fn the_dry_run_text_adds_default_warnings_and_the_no_op_case() {
        let mut p = plan();
        p.will_set_default = true;
        p.warnings = vec!["skipped 1 link inside the folder: C:\\n\\x".into()];
        let lines = render_plan(&p);
        assert!(lines.contains(&"It would become rigg's default.".to_string()));
        assert!(lines.contains(&"warning: skipped 1 link inside the folder: C:\\n\\x".to_string()));

        p.already_installed = true;
        let lines = render_plan(&p);
        assert_eq!(
            lines,
            vec![format!(
                "Node.js 26.13.1 is already in rigg ({}). Nothing to copy.",
                p.to.display()
            )]
        );
    }

    #[test]
    fn the_result_text() {
        let a = Adopted {
            version: "26.13.1".into(),
            from: PathBuf::from(r"C:\n"),
            to: PathBuf::from(r"C:\r\26.13.1"),
            already_installed: false,
            set_as_default: true,
        };
        assert_eq!(
            render_result(&a),
            vec![
                r"Adopted Node.js 26.13.1 into rigg (C:\r\26.13.1).",
                "Set as default"
            ]
        );
        let a = Adopted {
            set_as_default: false,
            ..a
        };
        assert_eq!(render_result(&a).len(), 1);
        let a = Adopted {
            already_installed: true,
            ..a
        };
        assert_eq!(
            render_result(&a),
            vec![r"Node.js 26.13.1 is already in rigg (C:\r\26.13.1). Nothing was copied."]
        );
    }

    #[test]
    fn the_next_step_is_setups_fix_when_the_original_shadows_rigg() {
        let from = Path::new(r"C:\Program Files\nodejs");
        let s = shadow(r"c:\program files\nodejs\");
        let step = next_step(from, std::slice::from_ref(&s));
        assert_eq!(step, s.fix_adopted);
        assert!(!step.contains("after adopting"), "{step}");
        let other = shadow(r"C:\other\node");
        assert_eq!(
            next_step(from, &[other]),
            "You can uninstall the original when you're ready."
        );
        assert_eq!(
            next_step(from, &[]),
            "You can uninstall the original when you're ready."
        );
    }

    #[test]
    fn the_copy_line_shows_megabytes_and_percent() {
        assert_eq!(copy_line(0, 0), "Copying…");
        assert_eq!(
            copy_line(49 * (1 << 20), 98 * (1 << 20)),
            "Copying  49.0/98.0 MB  50%"
        );
    }
}
