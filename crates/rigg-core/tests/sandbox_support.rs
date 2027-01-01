//! Helpers shared by the sandbox tests: a fake node.exe and fake "get me a Node" / npm steps.
#![allow(dead_code)]

use rigg_core::detect::toolchains::{Cmd, Host, RealHost, ToolchainsReport, scan_with};
use rigg_core::sandbox::{AddDeps, Sandbox};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Prints the version written in `version.txt` next to itself, like `node -v`.
const FAKE_NODE: &str = r#"
fn main() {
    let exe = std::env::current_exe().unwrap();
    let v = std::fs::read_to_string(exe.parent().unwrap().join("version.txt")).unwrap();
    println!("v{}", v.trim());
}
"#;

pub fn fake_node() -> &'static Path {
    static EXE: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    &EXE.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("fake_node.rs");
        fs::write(&src, FAKE_NODE).unwrap();
        let exe = dir.path().join("fake_node.exe");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let status = Command::new(rustc)
            .args(["--edition", "2021", "-o"])
            .arg(&exe)
            .arg(&src)
            .status()
            .expect("rustc must be available");
        assert!(status.success());
        (dir, exe)
    })
    .1
}

/// Lay out a pretend Node.js version folder.
pub fn write_node(dir: &Path, version: &str) {
    fs::create_dir_all(dir.join("node_modules").join("npm")).unwrap();
    fs::copy(fake_node(), dir.join("node.exe")).unwrap();
    fs::write(dir.join("version.txt"), version).unwrap();
    fs::write(dir.join("npm.cmd"), "@echo off\r\n").unwrap();
    fs::write(
        dir.join("node_modules").join("npm").join("package.json"),
        r#"{"name":"npm","version":"11.0.0"}"#,
    )
    .unwrap();
}

/// Lay out what `npm install -g cowsay semver --prefix <prefix>` leaves behind.
pub fn write_globals(prefix: &Path) {
    for name in ["cowsay", "semver"] {
        let dir = prefix.join("node_modules").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"{name}","version":"1.0.0","bin":"cli.js"}}"#),
        )
        .unwrap();
        // npm writes a launcher for each shell.
        fs::write(prefix.join(name), "#!/bin/sh\n").unwrap();
        fs::write(prefix.join(format!("{name}.cmd")), "@echo off\r\n").unwrap();
    }
}

/// `add` without any network or real npm. The version asked for is the version delivered.
pub fn fake_deps() -> AddDeps {
    AddDeps::new(
        |spec, scratch, _cache| {
            let dir = scratch.join("versions").join("node").join(spec);
            write_node(&dir, spec);
            Ok((spec.to_string(), dir))
        },
        |_node, prefix, _env| {
            write_globals(prefix);
            Ok(())
        },
    )
}

/// A [`Host`] that sees the sandbox's environment without activating it.
pub struct SandboxHost {
    pub env: Vec<(String, OsString)>,
}

impl SandboxHost {
    pub fn new(sb: &Sandbox) -> SandboxHost {
        let machine = sb.load().unwrap();
        SandboxHost {
            env: sb.environment(&machine, std::env::vars_os()),
        }
    }

    pub fn scan(&self) -> ToolchainsReport {
        scan_with(self, "2026-12-01")
    }
}

impl Host for SandboxHost {
    fn env(&self, key: &str) -> Option<String> {
        self.env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.to_string_lossy().into_owned())
    }
    fn is_file(&self, p: &Path) -> bool {
        p.is_file()
    }
    fn file_len(&self, p: &Path) -> Option<u64> {
        RealHost.file_len(p)
    }
    fn list_dirs(&self, p: &Path) -> Vec<PathBuf> {
        RealHost.list_dirs(p)
    }
    fn read_to_string(&self, p: &Path) -> Option<String> {
        RealHost.read_to_string(p)
    }
    fn run(&self, program: &Path, args: &[&str]) -> Option<Cmd> {
        // Only programs inside the sandbox are ever run here.
        if !program.to_string_lossy().contains("sandbox") {
            return None;
        }
        RealHost.run(program, args)
    }
    fn cwd(&self) -> PathBuf {
        std::env::temp_dir()
    }
}
