//! Regression: rigg started from inside an npm script (`npm run ...`) inherits `npm_config_*`
//! variables; they must not leak into the npm that rigg runs to detect global tools.
//!
//! A fake `npm.cmd` on PATH answers `prefix -g` with whatever `npm_config_prefix` it sees.
#![cfg(windows)]

use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const RIGG: &str = env!("CARGO_BIN_EXE_rigg");
const DEFAULT_PREFIX: &str = r"C:\fake-default-prefix";

fn reported_prefix(extra_env: &[(&str, &str)]) -> Option<String> {
    let bin = TempDir::new().unwrap();
    let home = TempDir::new().unwrap();
    std::fs::write(
        bin.path().join("npm.cmd"),
        format!(
            "@echo off\r\nif \"%1\"==\"prefix\" (\r\n  if defined npm_config_prefix (echo %npm_config_prefix%) else (echo {DEFAULT_PREFIX})\r\n  exit /b 0\r\n)\r\necho {{}}\r\n"
        ),
    )
    .unwrap();
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let path = format!(
        "{};{}\\System32",
        bin.path().display(),
        Path::new(&system).display()
    );
    let mut cmd = Command::new(RIGG);
    cmd.args(["tools", "--json"])
        .env_clear()
        .env("SystemRoot", &system)
        .env("PATH", path)
        .env("RIGG_HOME", home.path())
        .env("NO_COLOR", "1");
    // Keeps `cargo llvm-cov` coverage of the spawned binary; without it the profile lands in
    // ./default_*.profraw in this crate's folder.
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        cmd.env("LLVM_PROFILE_FILE", profile);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    json.get("npmPrefix")
        .or_else(|| json.get("npm_prefix"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

#[test]
fn npm_config_from_an_npm_script_does_not_leak_into_detection() {
    let leak = r"C:\leak\app";
    let got = reported_prefix(&[("npm_lifecycle_event", "dev"), ("npm_config_prefix", leak)]);
    assert_eq!(got.as_deref(), Some(DEFAULT_PREFIX));
}

#[test]
fn a_users_own_npm_config_prefix_is_still_honoured() {
    let mine = r"C:\users\me\npm";
    let got = reported_prefix(&[("NPM_CONFIG_PREFIX", mine)]);
    assert_eq!(got.as_deref(), Some(mine));
}
