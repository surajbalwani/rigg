//! A real "Move into rigg": real uninstallers, the real registry and the real Recycle Bin.
//! Only for a throwaway machine, where `scripts/clean-windows.ps1` runs it after installing a
//! Node.js manager. Anywhere else it refuses before doing anything.

#![cfg(windows)]

use rigg_core::install::cancel::CancelToken;
use rigg_core::movein::{self, MoveEvent, MoveMode};
use rigg_core::ops::Env;
use std::path::PathBuf;

/// On GitHub's own machines, which are thrown away after the job.
fn on_a_throwaway_machine() -> bool {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    is("GITHUB_ACTIONS", "true") && is("RUNNER_ENVIRONMENT", "github-hosted")
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn list(name: &str) -> Vec<String> {
    let text = var(name);
    let mut out: Vec<String> = text
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    out.sort();
    out
}

#[test]
#[ignore = "uninstalls programs: runs only on a throwaway GitHub machine"]
fn moves_what_is_installed_into_rigg() {
    assert!(
        on_a_throwaway_machine(),
        "this test uninstalls real programs, so it only runs on a GitHub-hosted machine"
    );
    let mode = match var("RIGG_TEST_MODE").as_str() {
        "everything" => MoveMode::Everything,
        "fresh" => MoveMode::Fresh,
        other => panic!("unknown mode {other}"),
    };
    let home = rigg_core::paths::home().unwrap();
    let machine = movein::this_machine();

    let scan = movein::scan(machine.as_ref(), &home).unwrap();
    println!("SCAN {}", serde_json::to_string_pretty(&scan).unwrap());
    assert_eq!(scan.groups.len(), 1, "one manager was installed");
    let mut found: Vec<String> = scan.groups[0]
        .versions
        .iter()
        .map(|v| v.version.clone())
        .collect();
    found.sort();
    assert_eq!(found, list("RIGG_TEST_VERSIONS"), "the versions it has");
    let named = |tools: &[movein::Tool]| tools.iter().any(|t| t.name == "cowsay");
    assert!(
        named(&scan.groups[0].tools) || named(&scan.shared_tools),
        "the global tool is found"
    );

    let mut env = Env::new(home.clone());
    env.shim_source = Some(PathBuf::from(var("RIGG_TEST_SHIM")));
    let on = |e: MoveEvent| match e {
        MoveEvent::Step {
            step, name, index, ..
        } => println!("STEP {index} {step:?} {name}"),
        MoveEvent::Log(line) => println!("LOG {line}"),
        _ => {}
    };
    let moved = movein::run(
        &env,
        machine.as_ref(),
        mode,
        &scan.id,
        &CancelToken::new(),
        &on,
    )
    .unwrap();
    println!("MOVED {moved:#?}");

    let after = movein::scan(machine.as_ref(), &home).unwrap();
    println!("AFTER {}", serde_json::to_string_pretty(&after).unwrap());
    assert!(moved.left.is_empty(), "nothing stays behind");
    assert!(after.groups.is_empty(), "nothing is left to move");
    if mode == MoveMode::Everything {
        let mut versions = moved.versions.clone();
        versions.sort();
        assert_eq!(versions, list("RIGG_TEST_VERSIONS"));
        assert!(
            moved.tools.iter().any(|t| t.starts_with("cowsay")),
            "the global tool came along"
        );
    }
}
