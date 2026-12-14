//! `scan_global_tools` and `check_global_updates` against fake `npm`/`node` batch files on a
//! private PATH. No real tools are run and nothing touches the network.

#![cfg(windows)]

use rigg_core::Error;
use rigg_core::detect::{ToolKind, ToolSource, check_global_updates, scan_global_tools};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use tempfile::TempDir;

static LOCK: Mutex<()> = Mutex::new(());

const VARS: [&str; 6] = [
    "PATH",
    "PATHEXT",
    "NVM_HOME",
    "NVM_SYMLINK",
    "PNPM_HOME",
    "RIGG_HOME",
];

struct Env {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl Env {
    /// Lock the environment, point PATH at `dir` only and clear the version manager variables.
    fn with_path(dir: &Path) -> Env {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = VARS.iter().map(|v| (*v, std::env::var_os(v))).collect();
        // SAFETY: serialized by LOCK; this test binary has no other environment readers running.
        unsafe {
            std::env::set_var("PATH", dir);
            std::env::set_var("PATHEXT", ".COM;.EXE;.BAT;.CMD");
            for v in ["NVM_HOME", "NVM_SYMLINK", "PNPM_HOME"] {
                std::env::remove_var(v);
            }
        }
        Env {
            _guard: guard,
            saved,
        }
    }

    fn set(&self, k: &str, v: &str) {
        // SAFETY: as above.
        unsafe { std::env::set_var(k, v) };
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            // SAFETY: as above (the lock guard is still held).
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

fn batch(dir: &Path, name: &str, body: &str) {
    fs::write(dir.join(name), format!("@echo off\r\n{body}\r\n")).unwrap();
}

/// A fake npm answering the three subcommands rigg uses.
fn fake_npm(dir: &Path, prefix: &str, ls: &str, outdated: &str, outdated_exit: u32) {
    // `echo` with no argument prints "ECHO is off."; `echo.` prints an empty line.
    let prefix = if prefix.is_empty() {
        ".".to_string()
    } else {
        format!(" {prefix}")
    };
    batch(
        dir,
        "npm.cmd",
        &format!(
            "if \"%1\"==\"prefix\" goto prefix\r\n\
             if \"%1\"==\"ls\" goto ls\r\n\
             if \"%1\"==\"outdated\" goto outdated\r\n\
             echo 10.9.0\r\n\
             exit /b 0\r\n\
             :prefix\r\n\
             echo{prefix}\r\n\
             exit /b 0\r\n\
             :ls\r\n\
             echo {ls}\r\n\
             exit /b 1\r\n\
             :outdated\r\n\
             echo {outdated}\r\n\
             exit /b {outdated_exit}"
        ),
    );
}

const LS: &str = r#"{"dependencies":{"typescript":{"version":"5.9.0"},"left-pad":{"version":"1.3.0"},"@scope/thing":{"version":"2.0.0"},"nx":{}}}"#;
const OUTDATED: &str = r#"{"typescript":{"current":"5.9.0","wanted":"5.9.0","latest":"6.0.0"},"same":{"current":"1.0.0","latest":"1.0.0"}}"#;

fn tool<'a>(
    r: &'a rigg_core::detect::GlobalToolsReport,
    id: &str,
) -> &'a rigg_core::detect::ToolReport {
    r.tools
        .iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no {id}"))
}

#[test]
fn scan_with_fake_node_npm_and_pnpm() {
    let t = TempDir::new().unwrap();
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    batch(&bin, "node.cmd", "echo v22.1.0");
    batch(&bin, "pnpm.cmd", "echo 10.0.0");
    batch(&bin, "yarn.cmd", "echo 1.22.22");
    fake_npm(&bin, r"C:\fake\npm", LS, "{}", 0);
    let _e = Env::with_path(&bin);

    let r = scan_global_tools().unwrap();

    let node = r.node.as_ref().expect("node summary");
    assert_eq!(node.version, "22.1.0");
    assert_eq!(node.path, bin.join("node.cmd").to_string_lossy());
    assert_eq!(node.source, ToolSource::Other);
    assert_eq!(r.npm_prefix.as_deref(), Some(r"C:\fake\npm"));

    assert_eq!(tool(&r, "npm").version.as_deref(), Some("10.9.0"));
    assert_eq!(tool(&r, "npm").kind, ToolKind::Bundled);
    assert_eq!(tool(&r, "pnpm").version.as_deref(), Some("10.0.0"));
    assert_eq!(tool(&r, "yarn").version.as_deref(), Some("1.22.22"));
    assert!(!tool(&r, "bun").installed);
    assert!(!tool(&r, "npx").installed);

    // npm globals come from `npm ls -g`, not from running them.
    let ts = tool(&r, "typescript");
    assert!(ts.installed && ts.path.is_none());
    assert_eq!(ts.version.as_deref(), Some("5.9.0"));
    assert_eq!(ts.source, Some(ToolSource::NpmGlobal));
    let nx = tool(&r, "nx");
    assert!(nx.installed && nx.version.is_none());

    // Extras follow the catalog entries.
    let lp = tool(&r, "left-pad");
    assert!(!lp.in_catalog && lp.installed);
    assert_eq!(lp.version.as_deref(), Some("1.3.0"));
    assert!(tool(&r, "@scope/thing").path.is_none());
    let first_extra = r.tools.iter().position(|t| !t.in_catalog).unwrap();
    assert!(r.tools[..first_extra].iter().all(|t| t.in_catalog));
    assert!(r.tools[first_extra..].iter().all(|t| !t.in_catalog));
}

#[test]
fn scan_with_an_extra_package_that_has_a_bin_on_path() {
    let t = TempDir::new().unwrap();
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    fake_npm(&bin, r"C:\fake\npm", LS, "{}", 0);
    batch(&bin, "left-pad.cmd", "echo hi");
    let _e = Env::with_path(&bin);
    let r = scan_global_tools().unwrap();
    let lp = tool(&r, "left-pad");
    assert_eq!(
        lp.path.as_deref(),
        Some(bin.join("left-pad.cmd").to_str().unwrap())
    );
    assert_eq!(lp.source, Some(ToolSource::Other));
}

#[test]
fn scan_with_nothing_on_path_reports_everything_missing() {
    let t = TempDir::new().unwrap();
    let empty = t.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let _e = Env::with_path(&empty);
    let r = scan_global_tools().unwrap();
    assert!(r.node.is_none());
    assert_eq!(r.npm_prefix, None);
    assert!(r.tools.iter().all(|t| !t.installed && t.in_catalog));
}

#[test]
fn scan_with_empty_path_variable() {
    let t = TempDir::new().unwrap();
    let _e = Env::with_path(t.path());
    _e.set("PATH", "");
    let r = scan_global_tools().unwrap();
    assert!(r.node.is_none());
    assert!(r.tools.iter().all(|t| !t.installed));
}

#[test]
fn scan_survives_garbage_from_npm_and_version_probes() {
    let t = TempDir::new().unwrap();
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    batch(&bin, "node.cmd", "echo.");
    batch(&bin, "pnpm.cmd", "exit /b 5");
    fake_npm(&bin, "", "this is not json", "{}", 0);
    let _e = Env::with_path(&bin);
    let r = scan_global_tools().unwrap();
    assert!(
        r.node.is_none(),
        "blank --version output means no node summary"
    );
    assert!(tool(&r, "node").installed);
    assert_eq!(tool(&r, "node").version, None);
    assert_eq!(tool(&r, "pnpm").version, None);
    assert_eq!(r.npm_prefix, None, "an empty prefix is not a prefix");
    assert!(
        r.tools.iter().all(|t| t.in_catalog),
        "no packages were parsed"
    );
}

#[test]
fn scan_ignores_a_non_executable_node_image() {
    let t = TempDir::new().unwrap();
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    // `node.exe` that is not a valid executable: found on PATH, but `--version` cannot run.
    fs::write(bin.join("node.exe"), "MZ-not-really").unwrap();
    let _e = Env::with_path(&bin);
    let r = scan_global_tools().unwrap();
    let node = tool(&r, "node");
    assert!(node.installed);
    assert_eq!(node.version, None);
    assert!(r.node.is_none());
}

#[test]
fn scan_reports_shadowed_copies_in_path_order() {
    let t = TempDir::new().unwrap();
    let a = t.path().join("a");
    let b = t.path().join("b dir");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    batch(&a, "node.cmd", "echo v20.0.0");
    batch(&b, "node.cmd", "echo v18.0.0");
    let _e = Env::with_path(&a);
    _e.set("PATH", &format!("{};{}", a.display(), b.display()));
    let r = scan_global_tools().unwrap();
    let node = tool(&r, "node");
    assert_eq!(node.version.as_deref(), Some("20.0.0"));
    assert_eq!(node.shadowed, vec![b.join("node.cmd").to_string_lossy()]);
}

#[test]
fn scan_uses_nvm_and_pnpm_environment_for_sources() {
    let t = TempDir::new().unwrap();
    let nvm = t.path().join("nvm-root");
    fs::create_dir(&nvm).unwrap();
    batch(&nvm, "node.cmd", "echo v21.0.0");
    let _e = Env::with_path(&nvm);
    _e.set("NVM_HOME", nvm.to_str().unwrap());
    let r = scan_global_tools().unwrap();
    assert_eq!(tool(&r, "node").source, Some(ToolSource::NvmWindows));
    assert_eq!(r.node.unwrap().source, ToolSource::NvmWindows);
}

// --- check_global_updates ---------------------------------------------------------------------

#[test]
fn updates_exit_code_one_means_outdated_packages_exist() {
    let t = TempDir::new().unwrap();
    fake_npm(t.path(), r"C:\x", "{}", OUTDATED, 1);
    let _e = Env::with_path(t.path());
    let u = check_global_updates().unwrap();
    assert_eq!(u.updates.len(), 1);
    assert_eq!(u.updates[0].package, "typescript");
    assert_eq!(u.updates[0].current, "5.9.0");
    assert_eq!(u.updates[0].latest, "6.0.0");
}

#[test]
fn updates_exit_code_zero_with_nothing_outdated() {
    let t = TempDir::new().unwrap();
    fake_npm(t.path(), r"C:\x", "{}", "{}", 0);
    let _e = Env::with_path(t.path());
    assert!(check_global_updates().unwrap().updates.is_empty());
}

#[test]
fn updates_garbage_output_is_an_empty_list_not_an_error() {
    let t = TempDir::new().unwrap();
    fake_npm(t.path(), r"C:\x", "{}", "not json at all", 1);
    let _e = Env::with_path(t.path());
    assert!(check_global_updates().unwrap().updates.is_empty());
}

#[test]
fn updates_high_exit_code_without_output_is_a_detect_error() {
    let t = TempDir::new().unwrap();
    batch(t.path(), "npm.cmd", "exit /b 2");
    let _e = Env::with_path(t.path());
    match check_global_updates() {
        Err(Error::Detect(m)) => assert!(m.contains("exited with code 2"), "{m}"),
        other => panic!("expected Detect error, got {other:?}"),
    }
}

#[test]
fn updates_high_exit_code_with_output_is_still_parsed() {
    let t = TempDir::new().unwrap();
    fake_npm(t.path(), r"C:\x", "{}", OUTDATED, 3);
    let _e = Env::with_path(t.path());
    assert_eq!(check_global_updates().unwrap().updates.len(), 1);
}

#[test]
fn updates_without_npm_is_a_clear_error() {
    let t = TempDir::new().unwrap();
    let _e = Env::with_path(t.path());
    match check_global_updates() {
        Err(Error::Detect(m)) => assert!(m.contains("npm was not found on PATH"), "{m}"),
        other => panic!("expected Detect error, got {other:?}"),
    }
}

#[test]
fn updates_with_an_npm_that_cannot_start_is_a_detect_error() {
    let t = TempDir::new().unwrap();
    fs::write(t.path().join("npm.exe"), "not an executable").unwrap();
    let _e = Env::with_path(t.path());
    match check_global_updates() {
        Err(Error::Detect(m)) => assert!(m.contains("failed or timed out"), "{m}"),
        other => panic!("expected Detect error, got {other:?}"),
    }
}
