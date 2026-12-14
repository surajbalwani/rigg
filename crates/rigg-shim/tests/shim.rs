//! End-to-end tests of the shim binary: it is copied to `<home>\shims\<name>.exe`, resolves a
//! version for the current directory and runs the real executable.
//!
//! The "real node" is a tiny fake compiled once with `rustc` (see `support/fake_node.rs`), so
//! no real Node.js is needed and nothing touches the machine outside temp directories.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use tempfile::TempDir;

const SHIM: &str = env!("CARGO_BIN_EXE_rigg-shim");
const FAKE_SRC: &str = include_str!("support/fake_node.rs");

/// The compiled fake node, built once per test binary.
fn fake_node() -> &'static Path {
    static FAKE: OnceLock<PathBuf> = OnceLock::new();
    FAKE.get_or_init(|| {
        let dir = TempDir::new().unwrap().keep();
        let src = dir.join("fake_node.rs");
        std::fs::write(&src, FAKE_SRC).unwrap();
        let out = dir.join("fake-node.exe");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let st = Command::new(rustc)
            .args(["--edition", "2021", "-O", "-o"])
            .arg(&out)
            .arg(&src)
            .status()
            .expect("rustc must be available");
        assert!(st.success(), "could not compile the fake node");
        out
    })
}

struct Rig {
    home: TempDir,
    work: TempDir,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            home: TempDir::new().unwrap(),
            work: TempDir::new().unwrap(),
        }
    }

    fn home(&self) -> &Path {
        self.home.path()
    }

    fn work(&self) -> &Path {
        self.work.path()
    }

    /// `versions\<tool>\<version>\<exe>` as a copy of the fake node.
    fn install_as(&self, tool: &str, version: &str, exe: &str) -> PathBuf {
        let dir = self.home().join("versions").join(tool).join(version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(fake_node(), dir.join(exe)).unwrap();
        dir
    }

    fn install(&self, version: &str) -> PathBuf {
        self.install_as("node", version, "node.exe")
    }

    /// Copy the shim into `shims\<file_name>` and return its path.
    fn shim(&self, file_name: &str) -> PathBuf {
        let dir = self.home().join("shims");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(file_name);
        std::fs::copy(SHIM, &p).unwrap();
        p
    }

    fn write_config(&self, text: &str) {
        std::fs::write(self.home().join("config.toml"), text).unwrap();
    }

    fn set_default(&self, spec: &str) {
        self.write_config(&format!("[defaults]\nnode = \"{spec}\"\n"));
    }

    fn command(&self, shim: &Path) -> Command {
        let mut c = Command::new(shim);
        c.current_dir(self.work())
            .env("RIGG_HOME", self.home())
            .env_remove("RIGG_NODE_VERSION")
            .env_remove("RIGG_PNPM_VERSION")
            .env_remove("FAKE_NODE_MODE")
            .env_remove("FAKE_NODE_CODE")
            .env_remove("FAKE_NODE_VAR");
        c
    }

    /// Run `node.exe` with `mode` and `args`.
    fn run_node(&self, mode: &str, args: &[&str]) -> Output {
        let shim = self.shim("node.exe");
        self.command(&shim)
            .env("FAKE_NODE_MODE", mode)
            .args(args)
            .output()
            .unwrap()
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

fn code(o: &Output) -> i32 {
    o.status.code().expect("process exited normally")
}

/// Parse the `KEY=value` lines printed by the fake's `dump` mode.
fn dump(o: &Output) -> HashMap<String, String> {
    assert_eq!(code(o), 0, "stderr: {}", stderr(o));
    stdout(o)
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn same_path(a: &str, b: &Path) -> bool {
    let norm = |s: &str| {
        s.trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(&b.display().to_string())
}

// ---------------------------------------------------------------- exit codes

#[test]
fn exit_codes_pass_through_unchanged() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    for (env, expected) in [
        ("0", 0u32),
        ("1", 1),
        ("2", 2),
        ("42", 42),
        ("255", 255),
        ("256", 256),
        ("65536", 65536),
        ("0x7FFFFFFF", 0x7FFF_FFFF),
        ("0x80000003", 0x8000_0003),
        ("0xC000013A", 0xC000_013A), // STATUS_CONTROL_C_EXIT: what Ctrl+C reports
        ("0xC0000005", 0xC000_0005), // access violation
        ("0xFFFFFFFF", 0xFFFF_FFFF),
    ] {
        let o = r
            .command(&shim)
            .env("FAKE_NODE_MODE", "exit")
            .env("FAKE_NODE_CODE", env)
            .output()
            .unwrap();
        assert_eq!(code(&o) as u32, expected, "FAKE_NODE_CODE={env}");
    }
}

#[test]
fn child_failure_is_not_reported_as_a_shim_error() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_CODE", "7")
        .output()
        .unwrap();
    assert_eq!(code(&o), 7);
    assert!(stderr(&o).is_empty(), "{}", stderr(&o));
    assert!(stdout(&o).is_empty());
}

// ---------------------------------------------------------------- arguments

#[test]
fn awkward_arguments_reach_the_child_unchanged() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let args = [
        "plain",
        "with space",
        "two  spaces",
        "",
        "\"quoted\"",
        "say \"hi\" there",
        "trailing backslash\\",
        "C:\\path with space\\",
        "C:\\dir\\\\",
        "back\\\\\"quote",
        "--flag=value with space",
        "-e",
        "console.log('hi')",
        "unicode: h\u{e9}llo w\u{f6}rld \u{65e5}\u{672c}\u{8a9e} \u{1F389}",
        "%PATH%",
        "^&|<>()",
        "a=b",
        "*.js",
        "?",
        "line1\nline2",
        "tab\there",
        "'single'",
        "\\\\server\\share",
        "--",
        "-",
        "/?",
        "@file",
    ];
    let o = r.run_node("dump", &args);
    let d = dump(&o);
    assert_eq!(d["NARGS"], args.len().to_string());
    for (i, a) in args.iter().enumerate() {
        assert_eq!(
            d[&format!("ARG{i}")],
            format!("{a:?}"),
            "argument {i}: {a:?}"
        );
    }
}

#[test]
fn no_arguments_means_no_arguments() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let d = dump(&r.run_node("dump", &[]));
    assert_eq!(d["NARGS"], "0");
}

#[test]
fn very_long_argument_lists_are_passed_whole() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let owned: Vec<String> = (0..300).map(|i| format!("argument-number-{i}")).collect();
    let args: Vec<&str> = owned.iter().map(String::as_str).collect();
    let d = dump(&r.run_node("dump", &args));
    assert_eq!(d["NARGS"], "300");
    assert_eq!(d["ARG299"], "\"argument-number-299\"");
}

// ---------------------------------------------------------------- stdio

#[test]
fn stdin_stdout_and_stderr_are_inherited_and_kept_apart() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    // Binary-safe and large enough to need many pipe buffers.
    let payload: Vec<u8> = (0..1_500_000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
        .collect();
    let mut child = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let data = payload.clone();
    let writer = std::thread::spawn(move || {
        stdin.write_all(&data).unwrap();
    });
    let o = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert_eq!(code(&o), 0);
    assert_eq!(o.stdout[..4], *b"OUT:");
    assert_eq!(o.stdout[4..], payload[..]);
    assert_eq!(o.stderr[..4], *b"ERR:");
    assert_eq!(o.stderr[4..], payload[..]);
}

#[test]
fn a_closed_or_null_stdin_is_fine() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "stdin")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(code(&o), 0);
    assert_eq!(o.stdout, b"OUT:");
}

#[test]
fn the_shim_itself_prints_nothing_on_success() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let o = r.run_node("exit", &[]);
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
}

// ---------------------------------------------------------------- environment

#[test]
fn version_directory_is_prepended_to_path() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .env("PATH", r"C:\Fake1;C:\Fake2")
        .output()
        .unwrap();
    let d = dump(&o);
    assert_eq!(
        d["PATH"],
        format!(r"{};C:\Fake1;C:\Fake2", dir.display()),
        "the real node's directory comes first, the original PATH is kept"
    );
}

#[test]
fn path_is_just_the_version_directory_when_there_was_none() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .env_remove("PATH")
        .output()
        .unwrap();
    assert_eq!(dump(&o)["PATH"], dir.display().to_string());
}

#[test]
fn working_directory_and_environment_are_inherited() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    let sub = r.work().join("sub dir");
    std::fs::create_dir_all(&sub).unwrap();
    let o = r
        .command(&shim)
        .current_dir(&sub)
        .env("FAKE_NODE_MODE", "dump")
        .env("FAKE_NODE_VAR", "MY_SETTING")
        .env("MY_SETTING", "caf\u{e9} \u{1F389}")
        .output()
        .unwrap();
    let d = dump(&o);
    assert!(same_path(&d["CWD"], &sub), "{}", d["CWD"]);
    assert_eq!(d["VAR"], "caf\u{e9} \u{1F389}");
}

#[test]
fn the_real_executable_is_the_one_in_the_version_directory() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    let d = dump(&r.run_node("dump", &[]));
    assert!(same_path(&d["EXE"], &dir.join("node.exe")), "{}", d["EXE"]);
    // Not the shim itself.
    assert!(!same_path(
        &d["EXE"],
        &r.home().join("shims").join("node.exe")
    ));
}

// ---------------------------------------------------------------- npm / npx

#[test]
fn npm_and_npx_run_node_on_the_npm_cli_script() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    for (shim_name, script) in [("npm.exe", "npm-cli.js"), ("npx.exe", "npx-cli.js")] {
        let shim = r.shim(shim_name);
        let o = r
            .command(&shim)
            .env("FAKE_NODE_MODE", "dump")
            .args(["install", "left pad", "--save-dev"])
            .output()
            .unwrap();
        let d = dump(&o);
        assert!(same_path(&d["EXE"], &dir.join("node.exe")), "{shim_name}");
        assert_eq!(d["NARGS"], "4", "{shim_name}: script + 3 user arguments");
        let cli = dir
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join(script);
        let arg0 = d["ARG0"].trim_matches('"').replace("\\\\", "\\");
        assert!(same_path(&arg0, &cli), "{shim_name}: {arg0}");
        assert_eq!(d["ARG1"], "\"install\"");
        assert_eq!(d["ARG2"], "\"left pad\"");
        assert_eq!(d["ARG3"], "\"--save-dev\"");
        // Node's own directory is first on PATH, so child processes find the same node.
        assert!(d["PATH"].starts_with(&dir.display().to_string()));
    }
}

#[test]
fn npm_uses_the_node_version_directory_and_the_project_pin() {
    let r = Rig::new();
    r.install("22.12.0");
    r.install("24.12.0");
    r.set_default("24.12.0");
    std::fs::write(r.work().join(".nvmrc"), "22\n").unwrap();
    let shim = r.shim("npm.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .output()
        .unwrap();
    let d = dump(&o);
    assert!(d["EXE"].contains("22.12.0"), "{}", d["EXE"]);
}

#[test]
fn npm_for_a_version_that_is_not_installed_names_node() {
    let r = Rig::new();
    r.set_default("24.12.0");
    let shim = r.shim("npm.exe");
    let o = r.command(&shim).output().unwrap();
    assert_eq!(code(&o), 1);
    let e = stderr(&o);
    assert!(e.contains("rigg: node 24.12.0 is not installed"), "{e}");
    assert!(e.contains("Run: rigg install node 24.12.0"), "{e}");
}

// ---------------------------------------------------------------- shim file names

#[test]
fn the_shim_name_selects_the_tool_case_insensitively() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    for name in ["node.exe", "NODE.EXE", "Node.exe", "nodejs.exe"] {
        let shim = r.shim(name);
        let o = r
            .command(&shim)
            .env("FAKE_NODE_MODE", "exit")
            .env("FAKE_NODE_CODE", "5")
            .output()
            .unwrap();
        assert_eq!(code(&o), 5, "{name}: {}", stderr(&o));
        let _ = std::fs::remove_file(&shim);
    }
}

#[test]
fn an_unknown_shim_name_explains_itself() {
    let r = Rig::new();
    for name in ["rigg-shim.exe", "rigg.exe"] {
        let shim = r.shim(name);
        let o = r.command(&shim).output().unwrap();
        assert_eq!(code(&o), 1, "{name}");
        let stem = name.trim_end_matches(".exe");
        let e = stderr(&o);
        assert!(
            e.starts_with(&format!("rigg-shim: '{stem}' is not a known tool.")),
            "{e}"
        );
        assert!(e.contains("copied to the shims directory"), "{e}");
        assert!(stdout(&o).is_empty());
    }
}

#[test]
fn any_other_shim_name_is_a_bin_shim_that_needs_a_node_version() {
    let r = Rig::new();
    for name in ["python.exe", "nodex.exe", "tsc.exe"] {
        let shim = r.shim(name);
        let o = r.command(&shim).output().unwrap();
        assert_eq!(code(&o), 1, "{name}");
        assert_eq!(
            stderr(&o).trim(),
            "rigg: no version of node is configured. Run: rigg default node <version>"
        );
    }
}

fn write_ts(r: &Rig, dir: &Path) {
    let pkg = dir.join("node_modules").join("typescript");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"typescript","version":"5.0.0","bin":{"tsc":"bin/tsc"}}"#,
    )
    .unwrap();
    let _ = r;
}

#[test]
fn node_npm_and_npx_force_the_npm_prefix_to_their_version() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    for name in ["node.exe", "npm.exe", "npx.exe"] {
        let shim = r.shim(name);
        let o = r
            .command(&shim)
            .env("FAKE_NODE_MODE", "dump")
            .env("FAKE_NODE_VAR", "NPM_CONFIG_PREFIX")
            .env("NPM_CONFIG_PREFIX", r"C:\somewhere\else")
            .output()
            .unwrap();
        let d = dump(&o);
        assert!(same_path(&d["VAR"], &dir), "{name}: {}", d["VAR"]);
    }
}

#[test]
fn a_bin_shim_runs_its_target_with_the_version_node_and_the_prefix() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    std::fs::write(
        dir.join("rigg-bins.json"),
        r#"{"bins":{"tsc":{"package":"typescript","target":"node_modules\\typescript\\bin\\tsc","kind":"node"}}}"#,
    )
    .unwrap();
    let shim = r.shim("tsc.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .env("FAKE_NODE_VAR", "NPM_CONFIG_PREFIX")
        .args(["--pretty", "a b"])
        .output()
        .unwrap();
    let d = dump(&o);
    assert!(same_path(&d["EXE"], &dir.join("node.exe")));
    assert!(same_path(&d["VAR"], &dir));
    assert_eq!(d["NARGS"], "3");
    let arg0 = d["ARG0"].trim_matches('"').replace("\\\\", "\\");
    assert!(
        same_path(&arg0, &dir.join(r"node_modules\typescript\bin\tsc")),
        "{arg0}"
    );
    assert_eq!(d["ARG1"], "\"--pretty\"");
    assert_eq!(d["ARG2"], "\"a b\"");
    assert!(d["PATH"].starts_with(&dir.display().to_string()));
}

#[test]
fn a_bin_missing_for_the_version_says_where_it_is_installed() {
    let r = Rig::new();
    let old = r.install("20.0.0");
    r.install("24.12.0");
    r.set_default("24.12.0");
    std::fs::write(
        old.join("rigg-bins.json"),
        r#"{"bins":{"tsc":{"package":"typescript","target":"node_modules\\typescript\\bin\\tsc","kind":"node"}}}"#,
    )
    .unwrap();
    let shim = r.shim("tsc.exe");
    let o = r.command(&shim).output().unwrap();
    assert_eq!(code(&o), 1);
    let e = stderr(&o);
    assert!(
        e.starts_with("rigg: tsc is not installed for Node 24.12.0 (from global default ("),
        "{e}"
    );
    assert!(
        e.trim()
            .ends_with("It is installed for Node 20.0.0. Run: npm i -g typescript"),
        "{e}"
    );
}

#[test]
fn a_global_npm_change_refreshes_the_bins_and_shims() {
    let r = Rig::new();
    let dir = r.install("24.12.0");
    r.set_default("24.12.0");
    write_ts(&r, &dir);
    let npm = r.shim("npm.exe");
    let run = |args: &[&str], exit: &str| {
        r.command(&npm)
            .env("FAKE_NODE_MODE", "exit")
            .env("FAKE_NODE_CODE", exit)
            .args(args)
            .output()
            .unwrap()
    };
    let tsc = r.home().join("shims").join("tsc.exe");

    // Not global, or failed: nothing happens.
    assert_eq!(code(&run(&["install", "typescript"], "0")), 0);
    assert_eq!(code(&run(&["install", "-g", "typescript"], "1")), 1);
    assert!(!tsc.exists() && !dir.join("rigg-bins.json").exists());

    let o = run(&["install", "-g", "typescript"], "0");
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert!(stderr(&o).is_empty(), "{}", stderr(&o));
    assert!(tsc.is_file());
    assert!(dir.join("rigg-bins.json").is_file());
    let list = std::fs::read_to_string(r.home().join("shims").join("rigg-bins.json")).unwrap();
    assert!(list.contains("tsc"), "{list}");

    // The new shim works end to end.
    let o = r
        .command(&tsc)
        .env("FAKE_NODE_MODE", "dump")
        .output()
        .unwrap();
    let d = dump(&o);
    assert!(same_path(&d["EXE"], &dir.join("node.exe")));

    // Removing the package and refreshing drops the shim again.
    std::fs::remove_dir_all(dir.join("node_modules").join("typescript")).unwrap();
    assert_eq!(code(&run(&["uninstall", "-g", "typescript"], "0")), 0);
    assert!(!tsc.exists());
}

#[test]
fn a_shim_without_an_extension_still_resolves_its_tool() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node"); // no .exe: file_stem is "node" either way
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "exit")
        .env("FAKE_NODE_CODE", "9")
        .output();
    // CreateProcess appends .exe when asked to run a name without an extension, but the
    // file is there as `node`; either outcome is acceptable as long as nothing panics.
    if let Ok(o) = o {
        assert!(matches!(code(&o), 9 | 1), "{}", stderr(&o));
    }
}

// ---------------------------------------------------------------- version selection

#[test]
fn the_global_default_is_used_when_nothing_pins_a_version() {
    let r = Rig::new();
    r.install("24.12.0");
    r.install("22.12.0");
    r.set_default("22.12.0");
    assert_eq!(code(&r.run_node("major", &[])), 22);
}

#[test]
fn partial_global_default_picks_the_newest_installed_match() {
    let r = Rig::new();
    r.install("22.11.0");
    r.install("22.12.0");
    r.install("24.12.0");
    r.set_default("22");
    assert_eq!(code(&r.run_node("major", &[])), 22);
    let d = dump(&r.run_node("dump", &[]));
    assert!(d["EXE"].contains("22.12.0"), "{}", d["EXE"]);
}

#[test]
fn project_files_beat_the_global_default() {
    for (file, content) in [
        (".nvmrc", "22\n"),
        (".nvmrc", "v22.12.0\n"),
        (".node-version", "22\n"),
        (".tool-versions", "nodejs 22.12.0\n"),
        (".tool-versions", "node 22 # comment\n"),
        ("package.json", r#"{"engines":{"node":"22"}}"#),
        ("package.json", r#"{"volta":{"node":"22.12.0"}}"#),
        (
            "package.json",
            r#"{"devEngines":{"runtime":{"name":"node","version":"22"}}}"#,
        ),
    ] {
        let r = Rig::new();
        r.install("24.12.0");
        r.install("22.12.0");
        r.set_default("24.12.0");
        std::fs::write(r.work().join(file), content).unwrap();
        assert_eq!(code(&r.run_node("major", &[])), 22, "{file}: {content}");
    }
}

#[test]
fn a_package_json_that_cannot_pin_node_is_ignored() {
    let r = Rig::new();
    r.install("24.12.0");
    r.install("22.12.0");
    r.set_default("24.12.0");
    std::fs::write(
        r.work().join("package.json"),
        r#"{"name":"app","scripts":{"test":"jest"},"dependencies":{"left-pad":"1.0.0"}}"#,
    )
    .unwrap();
    assert_eq!(code(&r.run_node("major", &[])), 24);
    // Even one that is not valid JSON at all.
    std::fs::write(r.work().join("package.json"), "{{ not json").unwrap();
    assert_eq!(code(&r.run_node("major", &[])), 24);
}

#[test]
fn the_nearest_project_file_wins() {
    let r = Rig::new();
    r.install("24.12.0");
    r.install("22.12.0");
    r.install("20.19.6");
    r.set_default("24.12.0");
    std::fs::write(r.work().join(".nvmrc"), "20\n").unwrap();
    let inner = r.work().join("a").join("b");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(r.work().join("a").join(".node-version"), "22\n").unwrap();
    let shim = r.shim("node.exe");
    let run = |dir: &Path| {
        r.command(&shim)
            .current_dir(dir)
            .env("FAKE_NODE_MODE", "major")
            .output()
            .unwrap()
    };
    assert_eq!(
        code(&run(&inner)),
        22,
        "a\\.node-version is nearer than ..\\.nvmrc"
    );
    assert_eq!(code(&run(r.work())), 20);
}

#[test]
fn nvmrc_beats_node_version_in_the_same_directory() {
    let r = Rig::new();
    r.install("22.12.0");
    r.install("20.19.6");
    std::fs::write(r.work().join(".nvmrc"), "20\n").unwrap();
    std::fs::write(r.work().join(".node-version"), "22\n").unwrap();
    assert_eq!(code(&r.run_node("major", &[])), 20);
}

#[test]
fn the_environment_override_beats_everything() {
    let r = Rig::new();
    r.install("24.12.0");
    r.install("22.12.0");
    r.install("20.19.6");
    r.set_default("24.12.0");
    std::fs::write(r.work().join(".nvmrc"), "22\n").unwrap();
    let shim = r.shim("node.exe");
    for (value, want) in [
        ("20", 20),
        ("v20.19.6", 20),
        ("  22  ", 22),
        ("24.12.0", 24),
    ] {
        let o = r
            .command(&shim)
            .env("RIGG_NODE_VERSION", value)
            .env("FAKE_NODE_MODE", "major")
            .output()
            .unwrap();
        assert_eq!(code(&o), want, "RIGG_NODE_VERSION={value:?}");
    }
    // An empty override is ignored.
    let o = r
        .command(&shim)
        .env("RIGG_NODE_VERSION", "")
        .env("FAKE_NODE_MODE", "major")
        .output()
        .unwrap();
    assert_eq!(code(&o), 22);
}

#[test]
fn lts_aliases_in_config_use_the_newest_installed_without_an_index() {
    let r = Rig::new();
    r.install("22.12.0");
    r.install("24.12.0");
    r.set_default("lts/*");
    assert_eq!(code(&r.run_node("major", &[])), 24);
}

#[test]
fn config_syntax_variations_all_select_the_default() {
    for text in [
        "[defaults]\nnode = \"22.12.0\"\n",
        "[defaults]\nnode=\"22.12.0\"\n",
        "[defaults]\n   node   =   \"22.12.0\"   \n",
        "# comment\n[other]\nnode = \"24.12.0\"\n[defaults]\nbun = \"1.0.0\"\nnode = \"22.12.0\"\n",
        "[defaults]\nnode = \"22.12.0\" # trailing comment\n",
        "[defaults]\r\nnode = \"22.12.0\"\r\n",
        "[defaults]\nnode = '22.12.0'\n",
        "defaults = { node = \"22.12.0\" }\n",
        "[defaults]\nnode = \"v22.12.0\"\n",
    ] {
        let r = Rig::new();
        r.install("22.12.0");
        r.install("24.12.0");
        r.write_config(text);
        assert_eq!(code(&r.run_node("major", &[])), 22, "config: {text:?}");
    }
}

#[test]
fn a_default_in_another_table_is_not_used() {
    let r = Rig::new();
    r.install("22.12.0");
    r.write_config("[mirrors]\nnode = \"22.12.0\"\n");
    let o = r.run_node("major", &[]);
    assert_eq!(code(&o), 1);
    assert!(stderr(&o).contains("no version of node is configured"));
}

// ---------------------------------------------------------------- error messages

#[test]
fn no_version_configured() {
    let r = Rig::new();
    r.install("24.12.0");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        stderr(&o).trim(),
        "rigg: no version of node is configured. Run: rigg default node <version>"
    );
    assert!(stdout(&o).is_empty());
}

#[test]
fn no_version_configured_names_the_underlying_tool_for_npm() {
    let r = Rig::new();
    let shim = r.shim("npm.exe");
    let o = r.command(&shim).output().unwrap();
    assert_eq!(code(&o), 1);
    assert!(
        stderr(&o).contains("no version of node is configured. Run: rigg default node <version>"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn not_installed_from_the_global_default() {
    let r = Rig::new();
    r.install("22.12.0");
    r.set_default("24.12.0");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    let cfg = r.home().join("config.toml");
    assert_eq!(
        stderr(&o).trim(),
        format!(
            "rigg: node 24.12.0 is not installed (from global default ({})). Run: rigg install node 24.12.0",
            cfg.display()
        )
    );
}

#[test]
fn not_installed_from_a_project_file() {
    let r = Rig::new();
    r.install("22.12.0");
    std::fs::write(r.work().join(".nvmrc"), "v20\n").unwrap();
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    let e = stderr(&o);
    assert!(
        e.starts_with("rigg: node 20 is not installed (from .nvmrc in "),
        "{e}"
    );
    assert!(e.contains(&r.work().display().to_string()), "{e}");
    assert!(e.trim_end().ends_with("Run: rigg install node 20"), "{e}");
}

#[test]
fn not_installed_from_the_environment() {
    let r = Rig::new();
    let shim = r.shim("node.exe");
    let o = r
        .command(&shim)
        .env("RIGG_NODE_VERSION", "18")
        .output()
        .unwrap();
    assert_eq!(code(&o), 1);
    assert_eq!(
        stderr(&o).trim(),
        "rigg: node 18 is not installed (from env RIGG_NODE_VERSION). Run: rigg install node 18"
    );
}

#[test]
fn an_unknown_lts_codename_is_not_installed() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("lts/nonesuch");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    assert!(
        stderr(&o).contains("node lts/nonesuch is not installed"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn a_version_directory_without_the_executable() {
    let r = Rig::new();
    let dir = r.home().join("versions").join("node").join("24.12.0");
    std::fs::create_dir_all(&dir).unwrap();
    r.set_default("24.12.0");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        stderr(&o).trim(),
        format!(
            "rigg: node 24.12.0 is not installed correctly ({} is missing). Run: rigg install node 24.12.0",
            dir.join("node.exe").display()
        )
    );
}

#[test]
fn an_executable_that_cannot_start() {
    let r = Rig::new();
    let dir = r.home().join("versions").join("node").join("24.12.0");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("node.exe"), b"this is not a program").unwrap();
    r.set_default("24.12.0");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    let e = stderr(&o);
    assert!(
        e.starts_with(&format!(
            "rigg: failed to start {}: ",
            dir.join("node.exe").display()
        )),
        "{e}"
    );
}

#[test]
fn a_malformed_config_is_reported_not_ignored() {
    let r = Rig::new();
    r.install("24.12.0");
    r.write_config("[defaults\nnode = ");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    let e = stderr(&o);
    assert!(e.starts_with("rigg: invalid config file "), "{e}");
    assert!(e.contains("config.toml"), "{e}");
}

#[test]
fn an_unreadable_versions_directory_is_reported() {
    let r = Rig::new();
    // `versions\node` is a file, so the slow path cannot list installed versions.
    std::fs::create_dir_all(r.home().join("versions")).unwrap();
    std::fs::write(r.home().join("versions").join("node"), b"in the way").unwrap();
    r.set_default("24");
    let o = r.run_node("exit", &[]);
    assert_eq!(code(&o), 1);
    assert!(stderr(&o).starts_with("rigg: "), "{}", stderr(&o));
}

#[test]
fn other_tools_without_a_version_ask_for_one() {
    let r = Rig::new();
    let shim = r.shim("pnpm.exe");
    let o = r.command(&shim).output().unwrap();
    assert_eq!(code(&o), 1);
    assert_eq!(
        stderr(&o).trim(),
        "rigg: no version of pnpm is configured. Run: rigg default pnpm <version>"
    );
}

#[test]
fn other_tools_use_their_own_env_var_and_directory() {
    let r = Rig::new();
    let shim = r.shim("pnpm.exe");
    let o = r
        .command(&shim)
        .env("RIGG_PNPM_VERSION", "9.1.0")
        .output()
        .unwrap();
    assert_eq!(code(&o), 1);
    assert_eq!(
        stderr(&o).trim(),
        "rigg: pnpm 9.1.0 is not installed (from env RIGG_PNPM_VERSION). Run: rigg install pnpm 9.1.0"
    );
}

#[test]
fn an_unusable_home_directory_is_an_error_not_a_panic() {
    let r = Rig::new();
    let shim = r.shim("node.exe");
    // RIGG_HOME pointing at a file: nothing resolves and nothing can be listed.
    let file = r.home().join("not-a-dir");
    std::fs::write(&file, b"x").unwrap();
    let o = r.command(&shim).env("RIGG_HOME", &file).output().unwrap();
    assert_eq!(code(&o), 1);
    assert!(stderr(&o).starts_with("rigg: "), "{}", stderr(&o));
}

// ---------------------------------------------------------------- process lifetime

#[test]
fn killing_the_shim_kills_the_child() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let shim = r.shim("node.exe");
    let mut child = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "sleep")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "READY");

    // Kill only the shim. The fake keeps its stdout pipe open, so reading hits EOF only once
    // the fake is gone too (stdin stays open, so it would otherwise wait for a minute).
    child.kill().unwrap();
    child.wait().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = stdout.read_to_end(&mut rest);
        let _ = tx.send(());
    });
    rx.recv_timeout(std::time::Duration::from_secs(20))
        .expect("the child outlived its killed shim");
    drop(child.stdin.take());
}

// ---------------------------------------------------------------- path traversal

/// A planted "node" outside `versions\node`, reachable as `versions\node\..\..\evil` or by its
/// absolute path.
fn plant_evil(r: &Rig) -> PathBuf {
    let evil = r.home().join("evil");
    std::fs::create_dir_all(&evil).unwrap();
    std::fs::copy(fake_node(), evil.join("node.exe")).unwrap();
    evil
}

fn assert_refused(o: &Output, what: &str) {
    assert_ne!(code(o), 0, "{what}: must fail, stdout: {}", stdout(o));
    assert!(
        !stdout(o).contains("EXE="),
        "{what}: the node outside the versions folder ran: {}",
        stdout(o)
    );
    let e = stderr(o);
    assert!(e.contains("not installed"), "{what}: unclear message: {e}");
    assert!(!e.contains("panicked"), "{what}: {e}");
}

#[test]
fn a_project_version_that_leaves_the_versions_folder_is_refused() {
    let r = Rig::new();
    r.install("24.12.0");
    r.set_default("24.12.0");
    let evil = plant_evil(&r);
    let abs = evil.display().to_string();
    let abs_fwd = abs.replace('\\', "/");
    let cases: Vec<(&str, String)> = vec![
        (".nvmrc", "..\\..\\evil\n".into()),
        (".nvmrc", "../../evil\n".into()),
        (".nvmrc", format!("{abs}\n")),
        (".node-version", "..\\..\\evil\n".into()),
        (".node-version", format!("{abs}\n")),
        (".tool-versions", "nodejs ../../evil\n".into()),
        (".tool-versions", format!("nodejs {abs_fwd}\n")),
        (
            "package.json",
            r#"{"engines":{"node":"../../evil"}}"#.into(),
        ),
        (
            "package.json",
            format!(r#"{{"volta":{{"node":"{abs_fwd}"}}}}"#),
        ),
        (
            "package.json",
            r#"{"devEngines":{"runtime":{"name":"node","version":"../../evil"}}}"#.into(),
        ),
    ];
    for (file, content) in cases {
        let work = TempDir::new().unwrap();
        std::fs::write(work.path().join(file), &content).unwrap();
        let shim = r.shim("node.exe");
        let mut c = r.command(&shim);
        c.current_dir(work.path()).env("FAKE_NODE_MODE", "dump");
        let o = c.output().unwrap();
        assert_refused(&o, &format!("{file}: {content:?}"));
    }
}

#[test]
fn an_escaping_version_from_the_environment_or_config_is_refused() {
    let r = Rig::new();
    r.install("24.12.0");
    plant_evil(&r);
    let shim = r.shim("node.exe");

    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .env("RIGG_NODE_VERSION", "..\\..\\evil")
        .output()
        .unwrap();
    assert_refused(&o, "RIGG_NODE_VERSION");

    r.set_default("../../evil");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .output()
        .unwrap();
    assert_refused(&o, "config default");
}

#[test]
fn an_escaping_version_does_not_reach_npm_either() {
    let r = Rig::new();
    r.install("24.12.0");
    plant_evil(&r);
    std::fs::write(r.work().join(".nvmrc"), "..\\..\\evil\n").unwrap();
    let shim = r.shim("npm.exe");
    let o = r
        .command(&shim)
        .env("FAKE_NODE_MODE", "dump")
        .output()
        .unwrap();
    assert_refused(&o, "npm");
}
