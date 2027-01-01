//! setup (and `setup --undo`) and doctor. The logic lives in `rigg_core::{setup, doctor}`;
//! this file only prints.

use crate::ui;
use anyhow::{Result, anyhow};
use rigg_core::doctor::{self, CheckStatus, DoctorReport};
use rigg_core::setup::{self, SetupStatus, ShimPlanAction};
use rigg_core::shims;
use std::process::ExitCode;

fn action_word(a: ShimPlanAction, dry_run: bool) -> &'static str {
    match (a, dry_run) {
        (ShimPlanAction::Create, true) => "would create",
        (ShimPlanAction::Create, false) => "created",
        (ShimPlanAction::Update, true) => "would update",
        (ShimPlanAction::Update, false) => "updated",
        (ShimPlanAction::Remove, true) => "would remove",
        (ShimPlanAction::Remove, false) => "removed",
        (ShimPlanAction::UpToDate, _) => "up to date",
    }
}

/// The text `rigg setup` prints for `before` (the preview taken before any change).
fn render_setup(before: &SetupStatus, dry_run: bool) -> Vec<String> {
    let mut lines = vec![format!("Folder: {}", before.shims_dir)];
    for s in &before.shims {
        lines.push(format!(
            "  {:<10} {}",
            s.name,
            action_word(s.action, dry_run)
        ));
    }
    let p = &before.user_path;
    if p.proposed == p.current {
        lines.push("rigg is already first on your PATH.".into());
    } else {
        lines.push(format!(
            "{} your PATH (HKCU\\Environment\\Path):",
            if dry_run { "Would change" } else { "Changed" }
        ));
        lines.push(format!("  old: {}", p.current));
        lines.push(format!("  new: {}", p.proposed));
    }
    lines.push(if dry_run {
        "Dry run: nothing was changed.".into()
    } else {
        "Open a new terminal for the PATH change to take effect.".into()
    });
    lines
}

/// The text `rigg setup --undo` prints for `before`.
fn render_undo(before: &SetupStatus, dry_run: bool) -> Vec<String> {
    let mut lines = vec![format!("Folder: {}", before.shims_dir)];
    let p = &before.user_path;
    if p.after_undo == p.current {
        lines.push("rigg isn't on your PATH. Nothing to undo.".into());
    } else {
        lines.push(format!(
            "{} rigg from your PATH (HKCU\\Environment\\Path):",
            if dry_run { "Would remove" } else { "Removed" }
        ));
        lines.push(format!("  old: {}", p.current));
        lines.push(format!("  new: {}", p.after_undo));
    }
    lines.push(if dry_run {
        "Dry run: nothing was changed.".into()
    } else {
        "rigg's files and installed versions were left alone. Open a new terminal for the PATH change to take effect.".into()
    });
    lines
}

pub fn setup(dry_run: bool, undo: bool) -> Result<ExitCode> {
    if undo {
        return undo_setup(dry_run);
    }
    // Fail early, with the message the user needs, when rigg-shim.exe is missing.
    shims::shim_source()?;
    let before = setup::real_status().map_err(|e| anyhow!(e))?;
    if !dry_run {
        setup::real_apply(&before.user_path.current).map_err(|e| anyhow!(e))?;
    }
    for l in render_setup(&before, dry_run) {
        outln!("{l}");
    }
    Ok(ExitCode::SUCCESS)
}

fn undo_setup(dry_run: bool) -> Result<ExitCode> {
    let before = setup::real_status().map_err(|e| anyhow!(e))?;
    if !dry_run {
        setup::real_undo(&before.user_path.current).map_err(|e| anyhow!(e))?;
    }
    for l in render_undo(&before, dry_run) {
        outln!("{l}");
    }
    Ok(ExitCode::SUCCESS)
}

fn render_doctor(report: &DoctorReport) -> Vec<String> {
    let mut lines = Vec::new();
    for c in &report.checks {
        let tag = match c.status {
            CheckStatus::Ok => ui::green("ok  "),
            CheckStatus::Warn => ui::yellow("warn"),
            CheckStatus::Fail => ui::red("fail"),
        };
        lines.push(format!("{tag}  {}", c.message));
        if let Some(fix) = &c.fix {
            lines.push(format!("      {}", ui::dim(&format!("fix: {fix}"))));
        }
    }
    lines
}

pub fn doctor(as_json: bool) -> Result<ExitCode> {
    let report = doctor::real_run()?;
    if as_json {
        outln!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        for l in render_doctor(&report) {
            outln!("{l}");
        }
    }
    Ok(if report.failed() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigg_core::doctor::DoctorCheck;
    use rigg_core::setup::{MemoryPathStore, SetupEnv};
    use std::path::Path;

    /// A status computed against an in-memory PATH and a temp home (never the registry).
    fn status_for(user: &str, with_shims_on_path: bool) -> (tempfile::TempDir, SetupStatus) {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        // rigg only makes `node`, `npm` and `npx` once it has a Node version.
        let node = home.join("versions").join("node").join("22.0.0");
        std::fs::create_dir_all(&node).unwrap();
        std::fs::write(node.join("node.exe"), b"fake node").unwrap();
        let src = t.path().join(shims::SHIM_SOURCE_NAME);
        std::fs::write(&src, b"shim").unwrap();
        let user = if with_shims_on_path {
            format!("{};{user}", home.join("bin").display())
        } else {
            user.to_string()
        };
        let store = MemoryPathStore::new(Some(&user), None);
        let exists = |_: &Path| false;
        let env_fn = |_: &str| None;
        let env = SetupEnv {
            store: &store,
            home: &home,
            shim_source: Some(&src),
            exists: &exists,
            process_path: "",
            env: &env_fn,
        };
        let s = setup::status(&env).unwrap();
        (t, s)
    }

    #[test]
    fn action_words() {
        assert_eq!(action_word(ShimPlanAction::Create, true), "would create");
        assert_eq!(action_word(ShimPlanAction::Create, false), "created");
        assert_eq!(action_word(ShimPlanAction::Update, true), "would update");
        assert_eq!(action_word(ShimPlanAction::Update, false), "updated");
        assert_eq!(action_word(ShimPlanAction::UpToDate, true), "up to date");
        assert_eq!(action_word(ShimPlanAction::UpToDate, false), "up to date");
        assert_eq!(action_word(ShimPlanAction::Remove, true), "would remove");
        assert_eq!(action_word(ShimPlanAction::Remove, false), "removed");
    }

    #[test]
    fn setup_text_dry_run_and_real() {
        let (_t, s) = status_for(r"C:\a", false);
        let dry = render_setup(&s, true);
        assert_eq!(dry[0], format!("Folder: {}", s.shims_dir));
        assert_eq!(dry[1], "  node.exe   would create");
        assert_eq!(dry[4], "Would change your PATH (HKCU\\Environment\\Path):");
        assert_eq!(dry[5], r"  old: C:\a");
        assert_eq!(dry[6], format!(r"  new: {};C:\a", s.shims_dir));
        assert_eq!(dry[7], "Dry run: nothing was changed.");
        let real = render_setup(&s, false);
        assert_eq!(real[1], "  node.exe   created");
        assert!(real[4].starts_with("Changed your PATH"));
        assert_eq!(
            real[7],
            "Open a new terminal for the PATH change to take effect."
        );
    }

    #[test]
    fn setup_text_when_the_path_is_already_right() {
        let (_t, s) = status_for(r"C:\a", true);
        let text = render_setup(&s, true);
        assert!(text.contains(&"rigg is already first on your PATH.".to_string()));
        assert!(!text.iter().any(|l| l.contains("old: ")));
    }

    #[test]
    fn undo_text_when_on_the_path_and_when_not() {
        let (_t, s) = status_for(r"C:\a", true);
        let dry = render_undo(&s, true);
        assert_eq!(
            dry[1],
            "Would remove rigg from your PATH (HKCU\\Environment\\Path):"
        );
        assert_eq!(dry[3], r"  new: C:\a");
        assert_eq!(dry[4], "Dry run: nothing was changed.");
        let real = render_undo(&s, false);
        assert!(real[1].starts_with("Removed rigg from your PATH"));
        assert!(real[4].contains("left alone"));

        let (_t, s) = status_for(r"C:\a", false);
        let text = render_undo(&s, true);
        assert_eq!(text[1], "rigg isn't on your PATH. Nothing to undo.");
        assert_eq!(text.len(), 3);
    }

    #[test]
    fn doctor_text_shows_message_and_fix() {
        let report = DoctorReport {
            checks: vec![
                DoctorCheck {
                    id: "a".into(),
                    toolchain: None,
                    status: CheckStatus::Fail,
                    message: "broken".into(),
                    fix: Some("Run: rigg setup".into()),
                },
                DoctorCheck {
                    id: "b".into(),
                    toolchain: Some("node".into()),
                    status: CheckStatus::Ok,
                    message: "fine".into(),
                    fix: None,
                },
                DoctorCheck {
                    id: "c".into(),
                    toolchain: None,
                    status: CheckStatus::Warn,
                    message: "hmm".into(),
                    fix: None,
                },
            ],
        };
        let lines = render_doctor(&report);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].contains("fail") && lines[0].ends_with("broken"));
        assert!(lines[1].contains("fix: Run: rigg setup"));
        assert!(lines[2].contains("ok") && lines[3].contains("warn"));
    }
}
