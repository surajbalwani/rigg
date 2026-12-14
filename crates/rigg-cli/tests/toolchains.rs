//! `rigg toolchains` and `rigg tools` against fake tools (batch files) on a private PATH.
//! Nothing here runs a real toolchain; every directory variable points into a temp dir.

#![cfg(windows)]

use std::fs;
use std::process::{Command, Output};
use tempfile::TempDir;

const RIGG: &str = env!("CARGO_BIN_EXE_rigg");

struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    fn new() -> Sandbox {
        let s = Sandbox {
            root: TempDir::new().unwrap(),
        };
        fs::create_dir_all(s.bin()).unwrap();
        s
    }

    fn bin(&self) -> std::path::PathBuf {
        self.root.path().join("bin")
    }

    fn tool(&self, name: &str, body: &str) {
        fs::write(self.bin().join(name), format!("@echo off\r\n{body}\r\n")).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        let r = self.root.path();
        let mut c = Command::new(RIGG);
        // Start from an empty environment so no variable of the real machine leaks in
        // (JAVA_HOME, CARGO_HOME, a second `PROGRAMFILES` spelling, ...). `cmd` needs the
        // system variables to run the fake batch tools.
        c.env_clear();
        for v in [
            "SystemRoot",
            "windir",
            "ComSpec",
            "TEMP",
            "TMP",
            "LLVM_PROFILE_FILE", // keeps `cargo llvm-cov` coverage of the spawned binary
        ] {
            if let Some(val) = std::env::var_os(v) {
                c.env(v, val);
            }
        }
        c.args(args)
            .current_dir(r)
            .env("PATH", self.bin())
            .env("PATHEXT", ".COM;.EXE;.BAT;.CMD")
            .env("RIGG_HOME", r.join("rigg-home"))
            .env("LOCALAPPDATA", r.join("LocalAppData"))
            .env("USERPROFILE", r.join("User"))
            .env("ProgramFiles", r.join("PF"))
            .env("ProgramFiles(x86)", r.join("PF86"))
            .env("NO_COLOR", "1");
        for v in [
            "JAVA_HOME",
            "GOROOT",
            "CARGO_HOME",
            "NVM_HOME",
            "NVM_SYMLINK",
        ] {
            c.env_remove(v);
        }
        c.output().unwrap()
    }
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn fake_machine(s: &Sandbox) {
    s.tool("go.cmd", "echo go version go1.25.4 windows/amd64");
    s.tool("bun.cmd", "echo 1.3.5");
    s.tool(
        "java.cmd",
        "echo java version \"1.8.0_421\" 1>&2\r\necho Java(TM) SE Runtime Environment (build 1.8.0_421-b09) 1>&2",
    );
    s.tool("cargo.cmd", "echo ripgrep v14.1.0:\r\necho     rg.exe");
    s.tool(
        "pipx.cmd",
        r#"echo {"venvs":{"black":{"metadata":{"main_package":{"package":"black","package_version":"24.1.0","apps":["black.exe"]}}}}}"#,
    );
}

#[test]
fn toolchains_json_lists_all_eight_in_order_with_detected_ones_filled_in() {
    let s = Sandbox::new();
    fake_machine(&s);
    let o = s.run(&["toolchains", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let j: serde_json::Value = serde_json::from_str(&text(&o)).unwrap();
    let t = j["toolchains"].as_array().unwrap();
    let ids: Vec<&str> = t.iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "node", "dotnet", "python", "java", "go", "rust", "bun", "deno"
        ]
    );
    let by = |id: &str| t.iter().find(|x| x["id"] == id).unwrap();
    assert_eq!(by("go")["management"], "detected");
    assert_eq!(by("go")["active"]["version"], "1.25.4");
    assert_eq!(by("go")["active"]["kind"], "sdk");
    assert_eq!(by("bun")["active"]["version"], "1.3.5");
    assert_eq!(by("java")["installed"][0]["version"], "1.8.0_421");
    assert_eq!(by("node")["management"], "absent");
    assert_eq!(by("deno")["management"], "absent");
    assert!(j["scanDir"].is_string() && j["scannedMs"].is_number());
}

#[test]
fn toolchains_human_output_lists_only_what_exists() {
    let s = Sandbox::new();
    fake_machine(&s);
    let o = s.run(&["toolchains"]);
    assert!(o.status.success());
    let out = text(&o);
    assert!(
        out.contains("TOOLCHAIN") && out.contains("MANAGEMENT"),
        "{out}"
    );
    for found in ["go", "bun", "java"] {
        assert!(out.lines().any(|l| l.starts_with(found)), "{found}: {out}");
    }
    assert!(out.contains("1.25.4") && out.contains("detected"));
    // Not installed means not listed.
    for missing in ["deno", "dotnet", "python", "node"] {
        assert!(
            !out.lines().any(|l| l.starts_with(missing)),
            "{missing}: {out}"
        );
    }
}

#[test]
fn toolchains_human_output_with_nothing_installed() {
    let s = Sandbox::new();
    let o = s.run(&["toolchains"]);
    assert!(o.status.success());
    assert_eq!(text(&o).trim(), "No toolchains found on this PC.");
}

#[test]
fn toolchains_human_output_shows_issues_and_fixes() {
    let s = Sandbox::new();
    // Two Pythons from two sources via the launcher: raises python.multiple-sources.
    let org = s
        .root
        .path()
        .join("LocalAppData/Programs/Python/Python312/python.cmd");
    let uv = s
        .root
        .path()
        .join("Roaming/uv/python/cpython-3.14.7/python.cmd");
    for (p, v) in [(&org, "3.12.10"), (&uv, "3.14.7")] {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, format!("@echo off\r\necho Python {v}\r\n")).unwrap();
    }
    s.tool(
        "py.cmd",
        &format!(
            "echo  -V:3.12 * {}\r\necho  -V:Astral/CPython3.14.7 {}",
            org.display(),
            uv.display()
        ),
    );
    let o = s.run(&["toolchains"]);
    let out = text(&o);
    assert!(out.lines().any(|l| l.starts_with("python")), "{out}");
    assert!(out.contains("warn"), "{out}");
    assert!(out.contains("python.org and uv"), "{out}");
    assert!(out.contains("fix: "), "{out}");
}

#[test]
fn a_tool_that_cannot_be_queried_shows_an_info_issue_not_an_error() {
    let s = Sandbox::new();
    s.tool("go.cmd", "exit /b 1"); // no output at all
    let o = s.run(&["toolchains", "--json"]);
    assert!(o.status.success());
    let j: serde_json::Value = serde_json::from_str(&text(&o)).unwrap();
    let go = j["toolchains"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "go")
        .unwrap();
    assert_eq!(go["management"], "absent");
    assert_eq!(go["issues"][0]["id"], "go.detect-failed");
    assert_eq!(go["issues"][0]["severity"], "info");
    let human = text(&s.run(&["toolchains"]));
    assert!(human.contains("info"), "{human}");
}

#[test]
fn tools_json_has_ecosystems_and_v2_fields() {
    let s = Sandbox::new();
    fake_machine(&s);
    let o = s.run(&["tools", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let j: serde_json::Value = serde_json::from_str(&text(&o)).unwrap();
    let tools = j["tools"].as_array().unwrap();
    let rg = tools.iter().find(|t| t["id"] == "cargo:ripgrep").unwrap();
    assert_eq!(rg["ecosystem"], "cargo");
    assert_eq!(rg["toolchain"], "rust");
    assert_eq!(rg["version"], "14.1.0");
    let black = tools.iter().find(|t| t["id"] == "pipx:black").unwrap();
    assert_eq!(black["toolchain"], "python");
    let eco = j["ecosystems"].as_array().unwrap();
    let cargo = eco.iter().find(|e| e["id"] == "cargo").unwrap();
    assert_eq!(cargo["available"], true);
    assert_eq!(cargo["count"], 1);
    let npm = eco.iter().find(|e| e["id"] == "npm").unwrap();
    assert_eq!(npm["available"], false);
}

#[test]
fn tools_human_output_lists_installed_tools_by_ecosystem() {
    let s = Sandbox::new();
    fake_machine(&s);
    let out = text(&s.run(&["tools"]));
    assert!(
        out.contains("ECOSYSTEM") && out.contains("VERSION"),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|l| l.starts_with("cargo") && l.contains("ripgrep") && l.contains("14.1.0")),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|l| l.starts_with("pipx") && l.contains("black")),
        "{out}"
    );
    assert!(
        !out.contains("angular"),
        "uninstalled catalog entries stay hidden: {out}"
    );
}

#[test]
fn tools_human_output_with_nothing_installed() {
    let s = Sandbox::new();
    let o = s.run(&["tools"]);
    assert!(o.status.success());
    assert_eq!(text(&o).trim(), "No global tools found.");
}

#[test]
fn help_lists_the_new_commands() {
    let s = Sandbox::new();
    let out = text(&s.run(&["--help"]));
    assert!(out.contains("toolchains") && out.contains("tools"), "{out}");
}
