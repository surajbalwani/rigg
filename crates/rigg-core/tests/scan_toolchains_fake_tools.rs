//! `scan_toolchains` and `scan_global_tools` (v2 ecosystems) against fake tools (batch files)
//! on a private PATH. No real tool is run and nothing touches the network.

#![cfg(windows)]

use rigg_core::detect::toolchains::{InstallSource, Management, Phase, Severity, ToolchainId};
use rigg_core::detect::{Ecosystem, scan_global_tools, scan_toolchains};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use tempfile::TempDir;

static LOCK: Mutex<()> = Mutex::new(());

const VARS: [&str; 12] = [
    "PATH",
    "PATHEXT",
    "RIGG_HOME",
    "LOCALAPPDATA",
    "USERPROFILE",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "JAVA_HOME",
    "GOROOT",
    "CARGO_HOME",
    "NVM_HOME",
    "NVM_SYMLINK",
];

struct Env {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl Env {
    /// Lock the environment and point everything at `root`, so no real install is visible.
    fn sandbox(root: &Path, path: &Path) -> Env {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = VARS.iter().map(|v| (*v, std::env::var_os(v))).collect();
        // SAFETY: serialized by LOCK; this test binary has no other environment readers running.
        unsafe {
            std::env::set_var("PATH", path);
            std::env::set_var("PATHEXT", ".COM;.EXE;.BAT;.CMD");
            std::env::set_var("RIGG_HOME", root.join("rigg-home"));
            std::env::set_var("LOCALAPPDATA", root.join("LocalAppData"));
            std::env::set_var("USERPROFILE", root.join("User"));
            std::env::set_var("ProgramFiles", root.join("PF"));
            std::env::set_var("ProgramFiles(x86)", root.join("PF86"));
            for v in [
                "JAVA_HOME",
                "GOROOT",
                "CARGO_HOME",
                "NVM_HOME",
                "NVM_SYMLINK",
            ] {
                std::env::remove_var(v);
            }
        }
        Env {
            _guard: guard,
            saved,
        }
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

fn batch(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("@echo off\r\n{body}\r\n")).unwrap();
}

fn tc(
    r: &rigg_core::detect::ToolchainsReport,
    id: ToolchainId,
) -> &rigg_core::detect::toolchains::Toolchain {
    r.toolchains.iter().find(|t| t.id == id).unwrap()
}

#[test]
fn nothing_installed_reports_eight_absent_toolchains() {
    let t = TempDir::new().unwrap();
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let _env = Env::sandbox(t.path(), &bin);
    let r = scan_toolchains().unwrap();
    assert_eq!(r.toolchains.len(), 8);
    for x in &r.toolchains {
        assert_eq!(x.management, Management::Absent, "{:?}", x.id);
        assert!(x.installed.is_empty() && x.issues.is_empty());
    }
}

#[test]
fn fake_tools_are_detected_with_versions_sources_and_issues() {
    let t = TempDir::new().unwrap();
    let root = t.path();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let pf = root.join("PF");
    let local = root.join("LocalAppData");

    // .NET: SDK 10, runtimes 8.0.21 (end of life since 2026-11-10) and 10.0.12.
    let dotnet_dir = pf.join("dotnet");
    batch(
        &dotnet_dir.join("dotnet.cmd"),
        &format!(
            "if \"%1\"==\"--list-sdks\" echo 10.0.401 [{d}\\sdk]\r\n\
             if \"%1\"==\"--list-runtimes\" echo Microsoft.NETCore.App 8.0.21 [{d}\\shared\\Microsoft.NETCore.App]\r\n\
             if \"%1\"==\"--list-runtimes\" echo Microsoft.NETCore.App 10.0.12 [{d}\\shared\\Microsoft.NETCore.App]\r\n\
             if \"%1\"==\"--version\" echo 10.0.401\r\n\
             if \"%1\"==\"tool\" echo Package Id   Version   Commands\r\n\
             if \"%1\"==\"tool\" echo -----------------------------\r\n\
             if \"%1\"==\"tool\" echo dotnet-ef    9.0.0     dotnet-ef",
            d = dotnet_dir.display()
        ),
    );

    // Python: python.org 3.12 and uv 3.14, listed by the py launcher.
    let py312 = local.join("Programs/Python/Python312/python.cmd");
    let uv = root.join("Roaming/uv/python/cpython-3.14.7-windows-x86_64-none/python.cmd");
    batch(&py312, "echo Python 3.12.10");
    batch(&uv, "echo Python 3.14.7");
    batch(
        &bin.join("py.cmd"),
        &format!(
            "echo  -V:3.12 *        {}\r\necho  -V:Astral/CPython3.14.7 {}",
            py312.display(),
            uv.display()
        ),
    );

    // Java prints its version to stderr.
    batch(
        &bin.join("java.cmd"),
        "echo openjdk version \"21.0.5\" 2024-10-15 LTS 1>&2\r\necho OpenJDK Runtime Environment Temurin-21.0.5+11 1>&2",
    );
    batch(
        &bin.join("go.cmd"),
        "echo go version go1.25.4 windows/amd64",
    );
    batch(&bin.join("bun.cmd"), "echo 1.3.5");
    batch(
        &bin.join("deno.cmd"),
        "echo deno 2.5.1 (stable, release, x86_64-pc-windows-msvc)",
    );
    batch(
        &bin.join("rustup.cmd"),
        &format!(
            "echo stable-x86_64-pc-windows-msvc (active, default) {}",
            root.join("rt/stable-x86_64-pc-windows-msvc").display()
        ),
    );
    batch(
        &bin.join("cargo.cmd"),
        "echo cargo-llvm-cov v0.9.2:\r\necho     cargo-llvm-cov.exe",
    );
    batch(&bin.join("uv.cmd"), "echo No tools installed");
    batch(
        &bin.join("pipx.cmd"),
        r#"echo {"venvs":{"black":{"metadata":{"main_package":{"package":"black","package_version":"24.1.0","apps":["black.exe"]}}}}}"#,
    );

    let path = format!(
        "{};{};{}",
        bin.display(),
        dotnet_dir.display(),
        root.display()
    );
    let _env = Env::sandbox(root, Path::new(&path));
    let r = scan_toolchains().unwrap();

    let dotnet = tc(&r, ToolchainId::Dotnet);
    assert_eq!(dotnet.management, Management::Detected);
    assert_eq!(dotnet.active.as_ref().unwrap().version, "10.0.401");
    // The fake lives in a temp dir, not under `Program Files\dotnet`, so the path rules say "other".
    assert_eq!(dotnet.active.as_ref().unwrap().source, InstallSource::Other);
    let eol = dotnet
        .installed
        .iter()
        .find(|v| v.version == "8.0.21")
        .unwrap();
    assert_eq!(eol.phase, Phase::Eol);
    assert_eq!(eol.eol_date.as_deref(), Some("2026-11-10"));
    assert!(
        dotnet
            .issues
            .iter()
            .any(|i| i.id == "dotnet.eol-installed.8.0.21" && i.severity == Severity::Warn)
    );

    let python = tc(&r, ToolchainId::Python);
    assert_eq!(python.installed.len(), 2);
    let sources: Vec<InstallSource> = python.installed.iter().map(|v| v.source).collect();
    assert!(sources.contains(&InstallSource::PythonOrg) && sources.contains(&InstallSource::Uv));
    assert!(
        python
            .issues
            .iter()
            .any(|i| i.id == "python.multiple-sources")
    );
    assert_eq!(python.active.as_ref().unwrap().version, "3.12.10");

    assert_eq!(tc(&r, ToolchainId::Java).installed[0].version, "21.0.5");
    assert_eq!(tc(&r, ToolchainId::Go).installed[0].version, "1.25.4");
    assert_eq!(tc(&r, ToolchainId::Bun).installed[0].version, "1.3.5");
    assert_eq!(tc(&r, ToolchainId::Deno).installed[0].version, "2.5.1");
    let rust = tc(&r, ToolchainId::Rust);
    assert_eq!(rust.management, Management::Delegated);
    assert_eq!(rust.manager.as_deref(), Some("rustup"));
    assert_eq!(tc(&r, ToolchainId::Node).management, Management::Absent);

    // Global tools v2 over the same fake PATH.
    let g = scan_global_tools().unwrap();
    let by = |id: &str| g.tools.iter().find(|t| t.id == id).unwrap();
    assert_eq!(
        by("dotnet-tool:dotnet-ef").version.as_deref(),
        Some("9.0.0")
    );
    assert_eq!(by("dotnet-tool:dotnet-ef").toolchain, ToolchainId::Dotnet);
    assert_eq!(by("pipx:black").ecosystem, Ecosystem::Pipx);
    assert_eq!(by("cargo:cargo-llvm-cov").version.as_deref(), Some("0.9.2"));
    let eco = |e: Ecosystem| g.ecosystems.iter().find(|i| i.id == e).unwrap();
    assert!(eco(Ecosystem::Cargo).available && eco(Ecosystem::Cargo).count == 1);
    assert!(eco(Ecosystem::UvTool).available && eco(Ecosystem::UvTool).count == 0);
    assert!(!eco(Ecosystem::Npm).available);
}
