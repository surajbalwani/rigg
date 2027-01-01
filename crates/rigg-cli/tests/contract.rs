//! One test per line of `docs/api/cli.md` that `cli.rs` does not already cover: every flag,
//! every `--json` shape, exit codes, color, progress output, unsupported tools and argument
//! disambiguation. Drives the built binary against a temporary `RIGG_HOME`.
//!
//! Offline by construction: the release index comes from the rigg-core fixture, and the few
//! tests that reach for the network point the HTTP proxy at a closed port so the attempt
//! fails immediately. `rigg setup` is only ever run with `--dry-run`.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

const RIGG: &str = env!("CARGO_BIN_EXE_rigg");

/// A proxy address nobody listens on: network attempts fail at once with "refused".
fn dead_proxy() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", l.local_addr().unwrap())
}

struct Sandbox {
    home: TempDir,
    work: TempDir,
    proxy: String,
}

impl Sandbox {
    fn new() -> Self {
        Sandbox {
            home: TempDir::new().unwrap(),
            work: TempDir::new().unwrap(),
            proxy: dead_proxy(),
        }
    }

    fn home(&self) -> &Path {
        self.home.path()
    }

    fn work(&self) -> &Path {
        self.work.path()
    }

    fn cmd(&self, exe: &Path, cwd: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(exe);
        c.args(args)
            .current_dir(cwd)
            .env("RIGG_HOME", self.home())
            .env("NO_COLOR", "1")
            .env_remove("RIGG_NODE_VERSION")
            .env("HTTP_PROXY", &self.proxy)
            .env("HTTPS_PROXY", &self.proxy)
            .env("http_proxy", &self.proxy)
            .env("https_proxy", &self.proxy)
            .env_remove("ALL_PROXY");
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd(Path::new(RIGG), self.work(), args)
            .output()
            .unwrap()
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = self.cmd(Path::new(RIGG), self.work(), args);
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().unwrap()
    }

    fn fake_install(&self, version: &str) {
        let dir = self.version_dir(version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("node.exe"), b"fake node").unwrap();
    }

    fn version_dir(&self, v: &str) -> PathBuf {
        self.home().join("versions").join("node").join(v)
    }

    fn fixture() -> Vec<u8> {
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../rigg-core/src/install/fixtures/index.json"),
        )
        .unwrap()
    }

    /// `cache\index.json` written now (fresh: no network is attempted).
    fn seed_index(&self) {
        let cache = self.home().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("index.json"), Self::fixture()).unwrap();
    }

    /// Same, but `age` old, so rigg tries to refresh it.
    fn seed_stale_index(&self, age: Duration) {
        self.seed_index();
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(self.home().join("cache").join("index.json"))
            .unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    fn seed_install_cache(&self) {
        let cache = self.home().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("node-index.json"), Self::fixture()).unwrap();
    }

    fn set_default(&self, v: &str) {
        std::fs::write(
            self.home().join("config.toml"),
            format!("[defaults]\nnode = \"{v}\"\n"),
        )
        .unwrap();
    }

    fn config(&self) -> String {
        std::fs::read_to_string(self.home().join("config.toml")).unwrap_or_default()
    }

    fn pin(&self, spec: &str) {
        std::fs::write(self.work().join(".nvmrc"), format!("{spec}\n")).unwrap();
    }
}

/// A private copy of rigg.exe with a fake rigg-shim.exe next to it.
fn rigg_with_shim() -> (TempDir, PathBuf) {
    let bin = TempDir::new().unwrap();
    let rigg = bin.path().join("rigg.exe");
    std::fs::copy(RIGG, &rigg).unwrap();
    std::fs::write(bin.path().join("rigg-shim.exe"), b"fake shim v1").unwrap();
    (bin, rigg)
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn json(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", out(o)))
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// No key anywhere in the document is snake_case (the contract says camelCase).
fn assert_camel_case(v: &Value) {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                // `source` objects use serde's snake_case *values*, not keys, so keys are safe.
                assert!(!k.contains('_'), "snake_case key {k}");
                assert_camel_case(val);
            }
        }
        Value::Array(a) => a.iter().for_each(assert_camel_case),
        _ => {}
    }
}

// ================================================================ global behavior

#[test]
fn help_and_version_exit_zero() {
    let s = Sandbox::new();
    let o = s.run(&["--help"]);
    assert_eq!(code(&o), 0);
    let text = out(&o);
    for cmd in [
        "install",
        "uninstall",
        "use",
        "default",
        "list",
        "ls-remote",
        "current",
        "which",
        "env",
        "setup",
        "doctor",
    ] {
        assert!(text.contains(cmd), "help lists {cmd}: {text}");
    }
    let o = s.run(&["--version"]);
    assert_eq!(code(&o), 0);
    assert!(out(&o).starts_with("rigg "), "{}", out(&o));
    for cmd in ["install", "ls-remote", "env", "setup", "doctor"] {
        let o = s.run(&[cmd, "--help"]);
        assert_eq!(code(&o), 0, "{cmd} --help");
    }
}

#[test]
fn clap_usage_errors_exit_2_and_touch_nothing() {
    let s = Sandbox::new();
    for args in [
        &[][..],
        &["bogus"],
        &["list", "--bogus"],
        &["list", "notatool"],
        &["ls-remote", "--major"],
        &["ls-remote", "--major", "abc"],
        &["ls-remote", "--major", "-1"],
        &["env", "--shell", "zsh"],
        &["env", "--shell"],
        &["install", "a", "b", "c"],
        &["uninstall"],
        &["uninstall", "a", "b", "c"],
        &["use"],
        &["default"],
        &["setup", "--bogus"],
        &["doctor", "--dry-run"],
        &["current", "node", "extra"],
    ] {
        let o = s.run(args);
        assert_eq!(code(&o), 2, "{args:?}: {}", err(&o));
        assert!(out(&o).is_empty(), "{args:?}");
        assert!(!err(&o).is_empty(), "{args:?} explains itself on stderr");
    }
    assert!(!s.home().join("config.toml").exists());
}

#[test]
fn rigg_usage_errors_exit_2_with_the_rigg_prefix() {
    let s = Sandbox::new();
    // `[tool] <spec>` with two arguments and an unknown tool.
    for args in [
        &["install", "bogus", "22"][..],
        &["install", "22", "node"],
        &["default", "22", "22"],
        &["uninstall", "22", "22"],
        &["use", "22", "22"],
    ] {
        let o = s.run(args);
        assert_eq!(code(&o), 2, "{args:?}: {}", err(&o));
        assert!(err(&o).starts_with("rigg: "), "{args:?}: {}", err(&o));
    }
    // A spec that is only whitespace.
    let o = s.run(&["use", "  "]);
    assert_eq!(code(&o), 2);
    assert_eq!(err(&o).trim(), "rigg: missing version spec");
    assert!(!s.work().join(".node-version").exists());
}

#[test]
fn failures_exit_1_with_a_rigg_prefixed_message_on_stderr() {
    let s = Sandbox::new();
    for args in [
        &["which"][..],
        &["env"],
        &["current"],
        &["default", "22"],
        &["uninstall", "22"],
    ] {
        let o = s.run(args);
        assert_eq!(code(&o), 1, "{args:?}");
        assert!(out(&o).is_empty(), "{args:?}: {}", out(&o));
        assert!(!err(&o).trim().is_empty(), "{args:?}");
    }
    for args in [
        &["which"][..],
        &["env"],
        &["default", "22"],
        &["uninstall", "22"],
    ] {
        assert!(err(&s.run(args)).starts_with("rigg: "), "{args:?}");
    }
}

#[test]
fn rigg_home_decides_where_everything_lives() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let o = s.run(&["default", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(s.home().join("config.toml").is_file());

    // Without RIGG_HOME the default is %LOCALAPPDATA%\rigg.
    let local = TempDir::new().unwrap();
    let data = local.path().join("rigg");
    let v = data.join("versions").join("node").join("20.19.6");
    std::fs::create_dir_all(&v).unwrap();
    std::fs::write(v.join("node.exe"), b"x").unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["default", "20"])
        .env_remove("RIGG_HOME")
        .env("LOCALAPPDATA", local.path())
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        std::fs::read_to_string(data.join("config.toml"))
            .unwrap()
            .contains("20.19.6")
    );
    // An empty RIGG_HOME counts as unset.
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["list", "--json"])
        .env("RIGG_HOME", "")
        .env("LOCALAPPDATA", local.path())
        .output()
        .unwrap();
    assert_eq!(json(&o)["versions"][0]["version"], "20.19.6");
}

#[test]
fn color_is_never_used_when_stdout_is_not_a_terminal() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    s.pin("22");
    // Even without NO_COLOR, piped output stays plain.
    for no_color in [true, false] {
        for args in [&["list"][..], &["doctor"], &["ls-remote"], &["current"]] {
            let mut c = s.cmd(Path::new(RIGG), s.work(), args);
            if !no_color {
                c.env_remove("NO_COLOR");
            }
            let o = c.output().unwrap();
            assert!(!out(&o).contains('\u{1b}'), "{args:?} NO_COLOR={no_color}");
            assert!(!err(&o).contains('\u{1b}'));
        }
    }
    let o = s.run_env(&["list"], &[("NO_COLOR", "")]);
    assert!(!out(&o).contains('\u{1b}'));
}

#[test]
fn json_documents_are_a_single_value_on_stdout_with_camel_case_keys() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    s.pin("22");
    for args in [
        &["list", "--json"][..],
        &["ls-remote", "--json"],
        &["ls-remote", "--json", "--latest-per-major"],
        &["current", "--json"],
        &["env", "--json"],
        &["doctor", "--json"],
    ] {
        let o = s.run(args);
        let text = out(&o);
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{args:?}: {e}"));
        assert_camel_case(&v);
        // Exactly one document, nothing else on stdout.
        assert_eq!(text.trim_end().lines().next().unwrap().trim(), "{");
        assert!(text.trim_end().ends_with('}'), "{args:?}");
        assert!(err(&o).is_empty(), "{args:?}: {}", err(&o));
    }
}

// ================================================================ install

#[test]
fn install_exact_version_already_on_disk_needs_no_network_or_index() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    let o = s.run(&["install", "24.12.0"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(
        out(&o).lines().next().unwrap(),
        "node v24.12.0 is already installed"
    );
    // `v` prefix and an explicit tool give the same answer.
    for args in [
        &["install", "v24.12.0"][..],
        &["install", "node", "24.12.0"],
    ] {
        let o = s.run(args);
        assert_eq!(code(&o), 0, "{args:?}");
        assert!(
            out(&o).contains("node v24.12.0 is already installed"),
            "{args:?}"
        );
    }
    assert!(!s.home().join("cache").exists(), "no index was fetched");
}

#[test]
fn install_sets_the_first_default_and_never_replaces_one() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    s.fake_install("22.12.0");
    let o = s.run(&["install", "24.12.0"]);
    assert!(out(&o).contains("Set as default"), "{}", out(&o));
    assert!(s.config().contains("24.12.0"));

    let o = s.run(&["install", "22.12.0"]);
    assert_eq!(code(&o), 0);
    assert!(!out(&o).contains("Set as default"), "{}", out(&o));
    assert!(s.config().contains("24.12.0") && !s.config().contains("22.12.0"));
}

#[test]
fn install_keeps_other_config_keys_when_setting_the_default() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    std::fs::write(
        s.home().join("config.toml"),
        "theme = \"dark\"\n[defaults]\nbun = \"1.2.0\"\n",
    )
    .unwrap();
    s.run(&["install", "24.12.0"]);
    let cfg = s.config();
    assert!(
        cfg.contains("theme") && cfg.contains("bun") && cfg.contains("24.12.0"),
        "{cfg}"
    );
}

#[test]
fn install_ensures_shims_exist_but_never_touches_the_path() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    let (bin, rigg) = rigg_with_shim();
    let o = s
        .cmd(&rigg, s.work(), &["install", "24.12.0"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(err(&o).is_empty(), "{}", err(&o));
    for n in ["node.exe", "npm.exe", "npx.exe"] {
        assert_eq!(
            std::fs::read(s.home().join("bin").join(n)).unwrap(),
            b"fake shim v1",
            "{n}"
        );
    }
    let text = out(&o);
    assert!(
        !text.contains("PATH") && !text.contains("terminal"),
        "{text}"
    );

    // A newer rigg-shim.exe replaces the copies on the next install.
    std::fs::write(bin.path().join("rigg-shim.exe"), b"fake shim v2 (longer)").unwrap();
    s.cmd(&rigg, s.work(), &["install", "24.12.0"])
        .output()
        .unwrap();
    assert_eq!(
        std::fs::read(s.home().join("bin").join("npx.exe")).unwrap(),
        b"fake shim v2 (longer)"
    );
}

#[test]
fn install_without_a_shim_binary_warns_but_succeeds() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    let bin = TempDir::new().unwrap();
    let rigg = bin.path().join("rigg.exe");
    std::fs::copy(RIGG, &rigg).unwrap();
    let o = s
        .cmd(&rigg, s.work(), &["install", "24.12.0"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0);
    assert!(
        err(&o).contains(
            "rigg: warning: could not put rigg's files in place: rigg-shim.exe was not found next to rigg"
        ),
        "{}",
        err(&o)
    );
    assert!(s.config().contains("24.12.0"), "the default is still set");
    assert!(!s.home().join("bin").exists());
}

#[test]
fn install_without_a_spec_uses_the_project_pin() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.pin("22");
    let o = s.run(&["install"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        out(&o).contains("node v22.12.0 is already installed"),
        "{}",
        out(&o)
    );
    // `rigg install node` (tool only) does the same.
    let o = s.run(&["install", "node"]);
    assert!(
        out(&o).contains("node v22.12.0 is already installed"),
        "{}",
        out(&o)
    );
}

#[test]
fn install_without_a_spec_or_pin_falls_back_to_lts() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("26.13.1"); // `lts/*` in the fixture
    let o = s.run(&["install"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        out(&o).contains("node v26.13.1 is already installed"),
        "{}",
        out(&o)
    );
}

#[test]
fn install_disambiguates_spec_only_from_tool_and_spec() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    let a = s.run(&["install", "22"]);
    let b = s.run(&["install", "node", "22"]);
    let c = s.run(&["install", "nodejs", "22"]);
    let d = s.run(&["install", "NODE", "22"]);
    for o in [&a, &b, &c, &d] {
        assert_eq!(code(o), 0, "{}", err(o));
        assert!(
            out(o).contains("node v22.12.0 is already installed"),
            "{}",
            out(o)
        );
    }
    // A lone argument that names a tool is the tool, not a spec.
    let o = s.run(&["install", "bun"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("bun is not supported yet (planned: M3)"));
    // The same word is a (useless) spec when it is the second argument.
    let o = s.run(&["install", "node", "bun"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("no Node.js release matches 'bun'"),
        "{}",
        err(&o)
    );
}

#[test]
fn install_alias_specs_resolve_through_the_index_to_installed_versions() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("24.12.0");
    s.fake_install("22.12.0");
    for (spec, want) in [
        ("lts/krypton", "24.12.0"),
        ("LTS/Jod", "22.12.0"),
        ("24", "24.12.0"),
    ] {
        let o = s.run(&["install", spec]);
        assert_eq!(code(&o), 0, "{spec}: {}", err(&o));
        assert!(
            out(&o).contains(&format!("node v{want} is already installed")),
            "{spec}: {}",
            out(&o)
        );
    }
}

#[test]
fn install_of_an_unknown_spec_fails_without_downloading() {
    let s = Sandbox::new();
    s.seed_index();
    for spec in ["99", "lts/nonesuch", "banana", "24.99.0"] {
        let o = s.run(&["install", spec]);
        assert_eq!(code(&o), 1, "{spec}");
        assert!(err(&o).starts_with("rigg: "), "{spec}");
        assert!(out(&o).is_empty(), "{spec}");
    }
    assert!(err(&s.run(&["install", "99"])).contains("no Node.js release matches '99'"));
}

#[test]
fn install_progress_is_one_line_per_stage_when_stderr_is_not_a_terminal() {
    let s = Sandbox::new();
    s.seed_index(); // fresh: resolves 24 -> 24.12.0
    s.seed_install_cache(); // lets the installer's own index step succeed offline
    let o = s.run(&["install", "24"]);
    // The signed checksum list cannot be fetched offline, so the install stops there.
    assert_eq!(code(&o), 1);
    let e = err(&o);
    assert!(!e.contains('\r'), "no carriage returns when piped: {e:?}");
    let lines: Vec<&str> = e.lines().collect();
    assert_eq!(lines[0], "Fetching release index\u{2026}", "{e}");
    assert_eq!(lines[1], "Checking release signature\u{2026}", "{e}");
    assert!(lines[2].starts_with("rigg: "), "{e}");
    assert!(lines[2].contains("SHASUMS256.txt"), "{e}");
    assert!(
        out(&o).is_empty(),
        "no 'Installed' line on failure: {}",
        out(&o)
    );
    assert!(
        !s.home()
            .join("versions")
            .join("node")
            .join("24.12.0")
            .exists()
    );
    assert!(
        !s.config().contains("24.12.0"),
        "no default is set after a failed install"
    );
}

#[test]
fn install_fails_cleanly_when_the_index_cannot_be_fetched_at_all() {
    let s = Sandbox::new();
    s.seed_index(); // rigg's own index resolves the spec; the installer has no cache
    let o = s.run(&["install", "24"]);
    assert_eq!(code(&o), 1);
    let e = err(&o);
    assert!(e.starts_with("Fetching release index\u{2026}\n"), "{e}");
    assert!(e.contains("rigg: download failed:"), "{e}");
    assert!(!s.home().join("bin").exists());
}

#[test]
fn install_with_no_index_and_no_network_says_so() {
    let s = Sandbox::new();
    let o = s.run(&["install", "24"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("rigg: could not fetch the release index"),
        "{}",
        err(&o)
    );
}

#[test]
fn install_with_a_stale_index_notes_it_and_continues() {
    let s = Sandbox::new();
    s.seed_stale_index(Duration::from_secs(3 * 3600));
    s.fake_install("24.12.0");
    let o = s.run(&["install", "24"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        err(&o).contains("rigg: could not refresh the release index (")
            && err(&o).contains("using the cached copy from 180 min ago"),
        "{}",
        err(&o)
    );
    assert!(out(&o).contains("already installed"));
}

#[test]
fn install_of_other_tools_is_not_supported() {
    let s = Sandbox::new();
    for tool in ["bun", "dotnet", "pnpm", "yarn"] {
        let o = s.run(&["install", tool, "1"]);
        assert_eq!(code(&o), 1, "{tool}");
        assert_eq!(
            err(&o).trim(),
            format!("rigg: {tool} is not supported yet (planned: M3)")
        );
        assert!(out(&o).is_empty());
    }
}

// ================================================================ uninstall

#[test]
fn uninstall_resolves_partial_specs_to_the_newest_match() {
    let s = Sandbox::new();
    s.fake_install("22.11.0");
    s.fake_install("22.12.0");
    let o = s.run(&["uninstall", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(out(&o).trim(), "Uninstalled node v22.12.0");
    assert!(s.version_dir("22.11.0").is_dir() && !s.version_dir("22.12.0").exists());
    let o = s.run(&["uninstall", "node", "22.11"]);
    assert_eq!(out(&o).trim(), "Uninstalled node v22.11.0");
}

#[test]
fn uninstall_unknown_spec_lists_what_is_installed() {
    let s = Sandbox::new();
    let o = s.run(&["uninstall", "20"]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        err(&o).trim(),
        "rigg: node 20 is not installed. Installed versions: none"
    );
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    let o = s.run(&["uninstall", "20"]);
    assert_eq!(
        err(&o).trim(),
        "rigg: node 20 is not installed. Installed versions: v24.12.0, v22.12.0"
    );
    assert!(s.version_dir("22.12.0").is_dir() && s.version_dir("24.12.0").is_dir());
}

#[test]
fn uninstall_refuses_the_default_without_force_and_names_the_remedy() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    let o = s.run(&["uninstall", "22"]);
    assert_eq!(code(&o), 1);
    let e = err(&o);
    assert!(e.contains("node v22.12.0 is the global default"), "{e}");
    assert!(
        e.contains("--force") && e.contains("rigg default node <version>"),
        "{e}"
    );
    assert!(s.version_dir("22.12.0").is_dir());
}

#[test]
fn uninstall_force_clears_the_default_and_keeps_other_config() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    std::fs::write(
        s.home().join("config.toml"),
        "theme = \"dark\"\n[defaults]\nnode = \"22.12.0\"\nbun = \"1.2.0\"\n",
    )
    .unwrap();
    let o = s.run(&["uninstall", "--force", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    assert!(text.contains("Cleared the global default"), "{text}");
    assert!(
        text.trim_end().ends_with("Uninstalled node v22.12.0"),
        "{text}"
    );
    let cfg = s.config();
    assert!(
        !cfg.contains("22.12.0") && cfg.contains("bun") && cfg.contains("theme"),
        "{cfg}"
    );
    // Flag position does not matter.
    s.fake_install("20.19.6");
    s.set_default("20.19.6");
    assert_eq!(code(&s.run(&["uninstall", "20", "--force"])), 0);
}

#[test]
fn uninstall_a_non_default_version_leaves_the_default_alone() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    s.set_default("24.12.0");
    let o = s.run(&["uninstall", "22"]);
    assert_eq!(code(&o), 0);
    assert!(!out(&o).contains("Cleared"));
    assert!(s.config().contains("24.12.0"));
}

#[test]
fn uninstall_removes_a_whole_directory_tree() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let deep = s
        .version_dir("22.12.0")
        .join("node_modules")
        .join("npm")
        .join("lib");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("x.js"), b"x").unwrap();
    assert_eq!(code(&s.run(&["uninstall", "22.12.0"])), 0);
    assert!(!s.version_dir("22.12.0").exists());
}

#[test]
fn uninstall_of_other_tools_is_not_supported() {
    let s = Sandbox::new();
    let o = s.run(&["uninstall", "bun", "1"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("bun is not supported yet (planned: M3)"));
}

// ================================================================ default

#[test]
fn default_install_flag_sets_an_installed_version_without_installing() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let o = s.run(&["default", "--install", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(out(&o).trim(), "Default node set to v22.12.0");
    assert!(s.config().contains("22.12.0"));
}

#[test]
fn default_install_flag_attempts_the_install_when_missing_and_changes_nothing_on_failure() {
    let s = Sandbox::new();
    s.seed_index();
    let o = s.run(&["default", "--install", "24"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).starts_with("Fetching release index"), "{}", err(&o));
    assert!(!s.home().join("config.toml").exists());
    // Without the flag the failure is the documented hint.
    let o = s.run(&["default", "24"]);
    assert_eq!(
        err(&o).trim(),
        "rigg: node 24 is not installed. Run: rigg install node 24"
    );
}

#[test]
fn default_install_flag_when_the_spec_is_installed_per_the_index() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("24.12.0");
    let o = s.run(&["default", "--install", "lts/krypton"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(s.config().contains("24.12.0"));
}

#[test]
fn default_accepts_aliases_and_writes_the_exact_version() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    let o = s.run(&["default", "lts/jod"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(s.config().contains("\"22.12.0\""), "{}", s.config());
    s.run(&["default", "latest"]);
    assert!(s.config().contains("\"24.12.0\""), "{}", s.config());
    s.run(&["default", "node", "v22.12.0"]);
    assert!(s.config().contains("\"22.12.0\""));
}

#[test]
fn default_replaces_an_existing_default() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    s.set_default("24.12.0");
    s.run(&["default", "22"]);
    let cfg = s.config();
    assert!(cfg.contains("22.12.0") && !cfg.contains("24.12.0"), "{cfg}");
}

#[test]
fn default_with_a_broken_config_fails_without_overwriting_it() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    std::fs::write(s.home().join("config.toml"), "[defaults\nnode =").unwrap();
    let o = s.run(&["default", "22"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("invalid config file"), "{}", err(&o));
    assert_eq!(s.config(), "[defaults\nnode =");
}

// ================================================================ use

#[test]
fn use_writes_the_spec_as_given_on_one_lf_line() {
    let s = Sandbox::new();
    for spec in ["22", "lts/*", "24.11.0", "v22.1.0", "lts/jod", "latest"] {
        let _ = std::fs::remove_file(s.work().join(".node-version"));
        let o = s.run(&["use", spec]);
        assert_eq!(code(&o), 0, "{spec}: {}", err(&o));
        let bytes = std::fs::read(s.work().join(".node-version")).unwrap();
        assert_eq!(bytes, format!("{spec}\n").into_bytes(), "{spec}");
        assert!(
            out(&o).starts_with(&format!("Pinned node {spec} for ")),
            "{}",
            out(&o)
        );
    }
}

#[test]
fn use_message_names_the_directory_and_file() {
    let s = Sandbox::new();
    let o = s.run(&["use", "node", "22"]);
    assert_eq!(
        out(&o).trim(),
        format!("Pinned node 22 for {} (.node-version)", s.work().display())
    );
    assert_eq!(
        err(&o).trim(),
        "node 22 isn't installed yet. Run: rigg install"
    );
}

#[test]
fn use_does_not_warn_when_the_spec_matches_an_installed_version() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    for spec in ["22", "22.12.0", "lts/jod"] {
        let o = s.run(&["use", spec]);
        assert_eq!(code(&o), 0);
        assert!(err(&o).is_empty(), "{spec}: {}", err(&o));
    }
}

#[test]
fn use_updates_nvmrc_when_both_files_exist_and_leaves_node_version_alone() {
    let s = Sandbox::new();
    std::fs::write(s.work().join(".nvmrc"), "18\n").unwrap();
    std::fs::write(s.work().join(".node-version"), "16\n").unwrap();
    let o = s.run(&["use", "20"]);
    assert!(out(&o).contains("(.nvmrc)"));
    assert_eq!(
        std::fs::read_to_string(s.work().join(".nvmrc")).unwrap(),
        "20\n"
    );
    assert_eq!(
        std::fs::read_to_string(s.work().join(".node-version")).unwrap(),
        "16\n"
    );
}

#[test]
fn use_replaces_the_old_pin_entirely() {
    let s = Sandbox::new();
    std::fs::write(s.work().join(".node-version"), "# old\n18\nextra\n").unwrap();
    s.run(&["use", "20"]);
    assert_eq!(
        std::fs::read_to_string(s.work().join(".node-version")).unwrap(),
        "20\n"
    );
}

#[test]
fn use_trims_the_spec() {
    let s = Sandbox::new();
    s.run(&["use", "  22  "]);
    assert_eq!(
        std::fs::read_to_string(s.work().join(".node-version")).unwrap(),
        "22\n"
    );
}

#[test]
fn use_pins_the_current_directory_not_a_parent() {
    let s = Sandbox::new();
    let sub = s.work().join("pkg");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(s.work().join(".nvmrc"), "18\n").unwrap();
    let o = s
        .cmd(Path::new(RIGG), &sub, &["use", "20"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0);
    assert!(sub.join(".node-version").is_file());
    assert_eq!(
        std::fs::read_to_string(s.work().join(".nvmrc")).unwrap(),
        "18\n"
    );
}

#[test]
fn use_global_not_installed_fails_like_default() {
    let s = Sandbox::new();
    let o = s.run(&["use", "--global", "22"]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        err(&o).trim(),
        "rigg: node 22 is not installed. Run: rigg install node 22"
    );
    assert!(!s.work().join(".node-version").exists());
}

#[test]
fn use_for_other_tools_is_not_supported() {
    let s = Sandbox::new();
    let o = s.run(&["use", "bun", "1"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("bun is not supported yet (planned: M3)"));
    assert!(!s.work().join(".node-version").exists());
}

// ================================================================ list

#[test]
fn list_sorts_newest_first_and_handles_odd_directory_names() {
    let s = Sandbox::new();
    for v in ["9.0.0", "22.12.0", "22.9.0", "24.12.0", "20.19.6"] {
        s.fake_install(v);
    }
    std::fs::write(
        s.home().join("versions").join("node").join("stray.txt"),
        b"x",
    )
    .unwrap();
    let v = json(&s.run(&["list", "--json"]));
    let got: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["version"].as_str().unwrap())
        .collect();
    assert_eq!(got, ["24.12.0", "22.12.0", "22.9.0", "20.19.6", "9.0.0"]);
}

#[test]
fn list_json_shape_and_nulls_without_an_index() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let v = json(&s.run(&["list", "--json"]));
    assert_eq!(keys(&v), set(&["tool", "versions"]));
    assert_eq!(v["tool"], "node");
    let e = &v["versions"][0];
    assert_eq!(
        keys(e),
        set(&["version", "lts", "isDefault", "isCurrent", "path"])
    );
    assert_eq!(e["lts"], Value::Null);
    assert_eq!(e["isDefault"], false);
    assert_eq!(e["isCurrent"], false);
    assert!(
        e["path"]
            .as_str()
            .unwrap()
            .ends_with(r"versions\node\22.12.0")
    );
}

#[test]
fn list_marks_current_over_default_and_prints_tags() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    s.pin("22");
    let text = out(&s.run(&["list"]));
    let line = text.lines().next().unwrap();
    assert!(line.starts_with("\u{2192} v22.12.0"), "{line}");
    assert!(
        line.contains("(Jod)") && line.ends_with("default"),
        "{line}"
    );
}

#[test]
fn list_accepts_node_npm_and_the_ls_alias() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let a = out(&s.run(&["list"]));
    for args in [
        &["ls"][..],
        &["list", "node"],
        &["ls", "node"],
        &["list", "npm"],
        &["list", "npx"],
    ] {
        let o = s.run(args);
        assert_eq!(code(&o), 0, "{args:?}: {}", err(&o));
        assert_eq!(out(&o), a, "{args:?}");
    }
}

#[test]
fn list_without_a_default_or_pin_has_no_markers() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let text = out(&s.run(&["list"]));
    assert!(text.starts_with("  v22.12.0"), "{text:?}");
    assert!(!text.contains("default"));
}

#[test]
fn list_ignores_a_default_that_is_not_installed() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("20.19.6");
    let v = json(&s.run(&["list", "--json"]));
    assert_eq!(v["versions"][0]["isDefault"], false);
}

#[test]
fn list_for_other_tools_is_not_supported() {
    let s = Sandbox::new();
    for tool in ["bun", "dotnet", "pnpm", "yarn"] {
        let o = s.run(&["list", tool]);
        assert_eq!(code(&o), 1, "{tool}");
        assert!(err(&o).contains(&format!("{tool} is not supported yet (planned: M3)")));
    }
}

#[test]
fn list_with_a_broken_config_fails() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    std::fs::write(s.home().join("config.toml"), "[defaults\n").unwrap();
    let o = s.run(&["list"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("invalid config file"), "{}", err(&o));
}

// ================================================================ ls-remote

fn versions_of(o: &Output) -> Vec<String> {
    json(o)["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["version"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn ls_remote_is_newest_first() {
    let s = Sandbox::new();
    s.seed_index();
    let all = versions_of(&s.run(&["ls-remote", "--json"]));
    assert!(all.len() > 10);
    let parsed: Vec<semver::Version> = all.iter().map(|v| v.parse().unwrap()).collect();
    assert!(parsed.windows(2).all(|w| w[0] > w[1]), "{all:?}");
}

#[test]
fn ls_remote_pre_adds_prereleases_only() {
    let s = Sandbox::new();
    s.seed_index();
    let plain = versions_of(&s.run(&["ls-remote", "--json"]));
    let pre = versions_of(&s.run(&["ls-remote", "--json", "--pre"]));
    assert!(plain.iter().all(|v| !v.contains('-')));
    assert!(pre.iter().any(|v| v.contains("alpha")));
    let stable: Vec<_> = pre.iter().filter(|v| !v.contains('-')).cloned().collect();
    assert_eq!(stable, plain);
}

#[test]
fn ls_remote_lts_and_major_combine() {
    let s = Sandbox::new();
    s.seed_index();
    let v = json(&s.run(&["ls-remote", "--json", "--lts", "--major", "24"]));
    let list = v["versions"].as_array().unwrap();
    assert!(!list.is_empty());
    for e in list {
        assert!(e["version"].as_str().unwrap().starts_with("24."));
        assert!(e["lts"].is_string());
    }
    // 24.10.0 is not LTS in the fixture.
    assert!(list.iter().all(|e| e["version"] != "24.10.0"));
    let none = s.run(&["ls-remote", "--major", "9999"]);
    assert_eq!(code(&none), 0);
    assert!(out(&none).is_empty());
    let none = json(&s.run(&["ls-remote", "--major", "9999", "--json"]));
    assert_eq!(none["versions"], serde_json::json!([]));
}

#[test]
fn ls_remote_pre_major_selects_a_prerelease_only_major() {
    let s = Sandbox::new();
    s.seed_index();
    assert!(out(&s.run(&["ls-remote", "--major", "27"])).is_empty());
    let text = out(&s.run(&["ls-remote", "--major", "27", "--pre"]));
    assert!(text.starts_with("v27.0.0-alpha"), "{text}");
}

#[test]
fn ls_remote_latest_per_major_text_and_json() {
    let s = Sandbox::new();
    s.seed_index();
    let o = s.run(&["ls-remote", "--latest-per-major", "--json"]);
    let v = json(&o);
    let list = v["versions"].as_array().unwrap();
    let mut majors = BTreeSet::new();
    for e in list {
        let ver: semver::Version = e["version"].as_str().unwrap().parse().unwrap();
        assert!(majors.insert(ver.major), "major {} repeated", ver.major);
        assert!(
            ["current", "active", "maintenance", "eol"].contains(&e["lifecycle"].as_str().unwrap())
        );
    }
    assert!(
        list.iter().any(|e| e["lifecycle"] == "eol"),
        "old majors are EOL"
    );
    assert_eq!(list[0]["version"], "26.13.1");
    assert_eq!(list[0]["lts"], "Lithium");

    // Without the flag there is no lifecycle key.
    let plain = json(&s.run(&["ls-remote", "--json"]));
    assert!(plain["versions"][0].get("lifecycle").is_none());

    // The text form fills in the codename for a line whose newest release is not LTS itself.
    let text = out(&s.run(&["ls-remote", "--latest-per-major"]));
    let l24 = text.lines().find(|l| l.starts_with("v24.")).unwrap();
    assert!(l24.contains("(Krypton)"), "{l24}");
}

#[test]
fn ls_remote_latest_per_major_combines_with_pre_lts_and_major() {
    let s = Sandbox::new();
    s.seed_index();
    let pre = versions_of(&s.run(&["ls-remote", "--latest-per-major", "--pre", "--json"]));
    assert!(pre[0].starts_with("27.0.0-alpha"), "{pre:?}");
    let lts = versions_of(&s.run(&["ls-remote", "--latest-per-major", "--lts", "--json"]));
    assert!(!lts.is_empty() && lts.iter().all(|v| !v.contains('-')));
    let m = versions_of(&s.run(&["ls-remote", "--latest-per-major", "--major", "22", "--json"]));
    assert_eq!(m.len(), 1);
    assert!(m[0].starts_with("22."));
}

#[test]
fn ls_remote_json_shape() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("24.12.0");
    let v = json(&s.run(&["ls-remote", "--json"]));
    assert_eq!(keys(&v), set(&["tool", "versions"]));
    for e in v["versions"].as_array().unwrap() {
        assert_eq!(
            keys(e),
            set(&["version", "date", "lts", "security", "installed"])
        );
        assert!(e["lts"].is_string() || e["lts"].is_null());
        assert!(e["security"].is_boolean() && e["installed"].is_boolean());
        assert!(
            !e["version"].as_str().unwrap().starts_with('v'),
            "bare version"
        );
    }
}

#[test]
fn ls_remote_text_lines_carry_date_security_and_installed() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("26.13.1");
    let text = out(&s.run(&["ls-remote"]));
    let first = text.lines().next().unwrap();
    assert!(first.starts_with("v26.13.1"), "{first}");
    assert!(
        first.contains("2026-11-10") && first.contains("security") && first.ends_with("installed"),
        "{first}"
    );
}

#[test]
fn ls_remote_accepts_node_npm_and_rejects_other_tools() {
    let s = Sandbox::new();
    s.seed_index();
    let a = out(&s.run(&["ls-remote"]));
    assert_eq!(out(&s.run(&["ls-remote", "node"])), a);
    assert_eq!(out(&s.run(&["ls-remote", "npm"])), a);
    let o = s.run(&["ls-remote", "bun"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("bun is not supported yet (planned: M3)"));
}

#[test]
fn ls_remote_fresh_cache_needs_no_network_and_prints_no_note() {
    let s = Sandbox::new();
    s.seed_index();
    let o = s.run(&["ls-remote", "--lts"]);
    assert_eq!(code(&o), 0);
    assert!(err(&o).is_empty(), "{}", err(&o));
}

#[test]
fn ls_remote_offline_with_a_stale_cache_uses_it_and_says_so_on_stderr() {
    let s = Sandbox::new();
    s.seed_stale_index(Duration::from_secs(2 * 3600));
    let o = s.run(&["ls-remote", "--json"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let e = err(&o);
    assert!(
        e.starts_with("rigg: could not refresh the release index ("),
        "{e}"
    );
    assert!(e.contains("using the cached copy from 120 min ago"), "{e}");
    // The JSON on stdout is untouched by the note.
    assert!(json(&o)["versions"].as_array().unwrap().len() > 10);
}

#[test]
fn ls_remote_offline_without_a_cache_fails() {
    let s = Sandbox::new();
    let o = s.run(&["ls-remote"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).starts_with("rigg: could not fetch the release index"),
        "{}",
        err(&o)
    );
    assert!(out(&o).is_empty());
}

#[test]
fn ls_remote_with_a_corrupt_stale_cache_and_no_network_fails() {
    let s = Sandbox::new();
    let cache = s.home().join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("index.json"), b"not json").unwrap();
    let o = s.run(&["ls-remote"]);
    assert_eq!(code(&o), 1);
}

#[test]
fn ls_remote_skips_releases_without_a_zip_for_this_machine() {
    let s = Sandbox::new();
    let cache = s.home().join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(
        cache.join("index.json"),
        r#"[{"version":"v30.0.0","date":"2030-01-01","files":["linux-x64"],"lts":false},
            {"version":"v29.0.0","date":"2029-01-01","files":["win-x64-zip","win-arm64-zip"],"lts":false}]"#,
    )
    .unwrap();
    assert_eq!(versions_of(&s.run(&["ls-remote", "--json"])), ["29.0.0"]);
}

// ================================================================ current / which

#[test]
fn current_json_shape_for_each_source() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let keyset = set(&[
        "tool",
        "spec",
        "version",
        "source",
        "sourceLabel",
        "installed",
    ]);

    // File.
    s.pin("22");
    let v = json(&s.run(&["current", "--json"]));
    assert_eq!(keys(&v), keyset);
    assert_eq!(keys(&v["source"]), set(&["type", "kind", "path"]));
    assert_eq!(v["source"]["kind"], "nvmrc");

    // Environment.
    let o = s.run_env(&["current", "--json"], &[("RIGG_NODE_VERSION", "v22.12.0")]);
    let v = json(&o);
    assert_eq!(keys(&v), keyset);
    assert_eq!(
        v["source"],
        serde_json::json!({"type": "env", "var": "RIGG_NODE_VERSION"})
    );
    assert_eq!(v["sourceLabel"], "from env RIGG_NODE_VERSION");
    assert_eq!(v["spec"], "22.12.0");
    assert_eq!(v["version"], "22.12.0");

    // Global default.
    std::fs::remove_file(s.work().join(".nvmrc")).unwrap();
    s.set_default("22.12.0");
    let v = json(&s.run(&["current", "--json"]));
    assert_eq!(keys(&v), keyset);
    assert_eq!(keys(&v["source"]), set(&["type", "path"]));
    assert_eq!(v["source"]["type"], "global");
    assert!(
        v["sourceLabel"]
            .as_str()
            .unwrap()
            .starts_with("from global default (")
    );
}

#[test]
fn current_json_when_nothing_resolves_has_all_keys_as_null() {
    let s = Sandbox::new();
    let o = s.run(&["current", "--json"]);
    assert_eq!(code(&o), 1);
    let v = json(&o);
    assert_eq!(
        v,
        serde_json::json!({"tool":"node","spec":null,"version":null,"source":null,"sourceLabel":null,"installed":false})
    );
}

#[test]
fn current_text_forms() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let o = s.run_env(&["current"], &[("RIGG_NODE_VERSION", "22")]);
    assert_eq!(out(&o).trim(), "node 22.12.0 (from env RIGG_NODE_VERSION)");
    let o = s.run_env(&["current"], &[("RIGG_NODE_VERSION", "18")]);
    assert_eq!(code(&o), 0);
    assert_eq!(
        out(&o).trim(),
        "node 18 (from env RIGG_NODE_VERSION, not installed)"
    );
    let o = s.run(&["current"]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        err(&o).trim(),
        "no version of node is configured for this directory"
    );
    assert!(out(&o).is_empty());
}

#[test]
fn current_walks_up_to_the_nearest_project_file() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.fake_install("20.19.6");
    s.pin("20");
    let sub = s.work().join("a").join("b");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(s.work().join("a").join(".node-version"), "22\n").unwrap();
    let o = s.cmd(Path::new(RIGG), &sub, &["current"]).output().unwrap();
    assert!(
        out(&o).starts_with("node 22.12.0 (from .node-version in "),
        "{}",
        out(&o)
    );
    let o = s.run(&["current"]);
    assert!(
        out(&o).starts_with("node 20.19.6 (from .nvmrc in "),
        "{}",
        out(&o)
    );
}

#[test]
fn current_reads_every_kind_of_project_file() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    for (file, content, label) in [
        (".tool-versions", "nodejs 22.12.0\n", ".tool-versions"),
        (
            "package.json",
            r#"{"engines":{"node":"22"}}"#,
            "package.json",
        ),
    ] {
        let t = TempDir::new().unwrap();
        std::fs::write(t.path().join(file), content).unwrap();
        let o = s
            .cmd(Path::new(RIGG), t.path(), &["current"])
            .output()
            .unwrap();
        assert!(
            out(&o).starts_with(&format!("node 22.12.0 (from {label} in ")),
            "{file}: {}",
            out(&o)
        );
    }
}

#[test]
fn current_accepts_node_npm_and_rejects_others() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.pin("22");
    let a = out(&s.run(&["current"]));
    assert_eq!(out(&s.run(&["current", "node"])), a);
    assert_eq!(out(&s.run(&["current", "npm"])), a);
    let o = s.run(&["current", "pnpm"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("pnpm is not supported yet (planned: M3)"));
}

#[test]
fn which_prints_one_path_and_exits_1_when_missing() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.pin("22");
    let o = s.run(&["which"]);
    assert_eq!(out(&o).lines().count(), 1);
    assert!(out(&o).trim().ends_with(r"versions\node\22.12.0\node.exe"));
    let o = s.run(&["which", "npm"]);
    assert_eq!(code(&o), 0);
    assert!(
        out(&o).trim().ends_with(r"versions\node\22.12.0\npm.cmd"),
        "{}",
        out(&o)
    );

    s.pin("20");
    let o = s.run(&["which"]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        err(&o).trim(),
        "rigg: node 20 is not installed. Run: rigg install node 20"
    );
    std::fs::remove_file(s.work().join(".nvmrc")).unwrap();
    let o = s.run(&["which"]);
    assert_eq!(
        err(&o).trim(),
        "rigg: no version of node is configured for this directory"
    );
}

#[test]
fn which_for_other_tools_is_not_supported() {
    let s = Sandbox::new();
    let o = s.run(&["which", "bun"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("bun is not supported yet (planned: M3)"));
}

// ================================================================ env

#[test]
fn env_json_shape_and_it_overrides_the_shell_flag() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    for args in [
        &["env", "--json"][..],
        &["env", "--json", "--shell", "cmd"],
        &["env", "--shell", "bash", "--json"],
        &["env", "npm", "--json"],
    ] {
        let v = json(&s.run(args));
        assert_eq!(keys(&v), set(&["tool", "version", "binDir"]), "{args:?}");
        assert_eq!(v["tool"], "node");
        assert_eq!(v["version"], "22.12.0");
        assert!(
            v["binDir"]
                .as_str()
                .unwrap()
                .ends_with(r"versions\node\22.12.0")
        );
    }
}

#[test]
fn env_default_shell_is_powershell_and_is_one_line() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    let a = out(&s.run(&["env"]));
    assert!(a.starts_with("$env:PATH = \""), "{a}");
    assert_eq!(a.lines().count(), 1);
    assert_eq!(a, out(&s.run(&["env", "--shell", "powershell"])));
    assert_eq!(a, out(&s.run(&["env", "node"])));
    for (shell, start) in [("cmd", "set \"PATH="), ("bash", "export PATH=\"/")] {
        let o = out(&s.run(&["env", "--shell", shell]));
        assert!(o.starts_with(start), "{shell}: {o}");
        assert_eq!(o.lines().count(), 1);
    }
}

#[test]
fn env_follows_the_project_pin_over_the_default() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    s.set_default("24.12.0");
    s.pin("22");
    let v = json(&s.run(&["env", "--json"]));
    assert_eq!(v["version"], "22.12.0");
}

#[test]
fn env_errors() {
    let s = Sandbox::new();
    let o = s.run(&["env"]);
    assert_eq!(code(&o), 1);
    assert_eq!(
        err(&o).trim(),
        "rigg: no version of node is configured for this directory"
    );
    s.pin("20");
    assert_eq!(
        err(&s.run(&["env"])).trim(),
        "rigg: node 20 is not installed. Run: rigg install node 20"
    );
    let o = s.run(&["env", "bun"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("bun is not supported yet (planned: M3)"));
}

#[test]
fn env_script_is_safe_for_paths_with_special_characters() {
    let s = Sandbox::new();
    // A RIGG_HOME with a space and a dollar sign.
    let weird = TempDir::new().unwrap().path().join("my $home `x`");
    let dir = weird.join("versions").join("node").join("22.12.0");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("node.exe"), b"x").unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["env", "--shell", "powershell"])
        .env("RIGG_HOME", &weird)
        .env("RIGG_NODE_VERSION", "22")
        .output()
        .unwrap();
    let text = out(&o);
    assert!(text.contains("my `$home ``x``"), "{text}");
    assert!(!text.contains("my $home"), "{text}");
}

// ================================================================ setup / doctor

fn shim_names() -> [&'static str; 3] {
    ["node.exe", "npm.exe", "npx.exe"]
}

#[test]
fn setup_dry_run_reports_created_updated_and_up_to_date() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let (bin, rigg) = rigg_with_shim();
    let shims = s.home().join("bin");
    std::fs::create_dir_all(&shims).unwrap();
    // node.exe: a faithful copy (same size and time) -> up to date.
    std::fs::copy(bin.path().join("rigg-shim.exe"), shims.join("node.exe")).unwrap();
    // npm.exe: different content -> updated. npx.exe: absent -> created.
    std::fs::write(shims.join("npm.exe"), b"old shim").unwrap();

    let o = s
        .cmd(&rigg, s.work(), &["setup", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    assert!(text.contains("node.exe   up to date"), "{text}");
    assert!(text.contains("npm.exe    would update"), "{text}");
    assert!(text.contains("npx.exe    would create"), "{text}");
    assert!(text.contains("Dry run: nothing was changed."));
    assert!(
        !text.contains("Open a new terminal"),
        "the hint is for real runs"
    );
    // Nothing changed on disk.
    assert_eq!(std::fs::read(shims.join("npm.exe")).unwrap(), b"old shim");
    assert!(!shims.join("npx.exe").exists());
}

#[test]
fn setup_dry_run_with_everything_current_changes_no_files() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let (bin, rigg) = rigg_with_shim();
    let shims = s.home().join("bin");
    std::fs::create_dir_all(&shims).unwrap();
    for n in shim_names() {
        std::fs::copy(bin.path().join("rigg-shim.exe"), shims.join(n)).unwrap();
    }
    let o = s
        .cmd(&rigg, s.work(), &["setup", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0);
    let text = out(&o);
    assert_eq!(text.matches("up to date").count(), 3, "{text}");
    assert!(text.contains("Folder: "));
}

#[test]
fn setup_dry_run_shows_old_and_new_path_with_the_shims_dir_first() {
    let s = Sandbox::new();
    let (_bin, rigg) = rigg_with_shim();
    let o = s
        .cmd(&rigg, s.work(), &["setup", "--dry-run"])
        .output()
        .unwrap();
    let text = out(&o);
    let shims = s.home().join("bin").display().to_string();
    let new = text
        .lines()
        .find(|l| l.trim_start().starts_with("new: "))
        .unwrap_or_else(|| {
            // Only absent when the user PATH already starts with this (temporary) directory.
            panic!("{text}")
        });
    assert!(
        new.trim_start().starts_with(&format!("new: {shims}")),
        "{new}"
    );
    assert!(text.contains("Would change your PATH"), "{text}");
}

fn check<'a>(v: &'a Value, id: &str) -> Vec<&'a Value> {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["id"] == id)
        .collect()
}

fn doctor(s: &Sandbox, rigg: &Path) -> Value {
    json(
        &s.cmd(rigg, s.work(), &["doctor", "--json"])
            .output()
            .unwrap(),
    )
}

#[test]
fn doctor_shims_check_covers_missing_directory_missing_files_outdated_and_ok() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let (bin, rigg) = rigg_with_shim();
    let shims = s.home().join("bin");

    let v = doctor(&s, &rigg);
    let c = check(&v, "shims")[0];
    assert_eq!(c["status"], "fail");
    assert!(c["message"].as_str().unwrap().contains("does not exist"));
    assert_eq!(c["fix"], "Run: rigg setup");

    std::fs::create_dir_all(&shims).unwrap();
    std::fs::copy(bin.path().join("rigg-shim.exe"), shims.join("node.exe")).unwrap();
    let v = doctor(&s, &rigg);
    let c = check(&v, "shims")[0];
    assert_eq!(c["status"], "fail");
    assert_eq!(
        c["message"],
        "some of rigg's files are missing: npm.exe, npx.exe"
    );

    std::fs::write(shims.join("npm.exe"), b"stale").unwrap();
    std::fs::write(shims.join("npx.exe"), b"stale").unwrap();
    let v = doctor(&s, &rigg);
    let c = check(&v, "shims")[0];
    assert_eq!(c["status"], "warn");
    assert_eq!(c["message"], "some of rigg's files are out of date");

    for n in shim_names() {
        std::fs::copy(bin.path().join("rigg-shim.exe"), shims.join(n)).unwrap();
    }
    let v = doctor(&s, &rigg);
    let c = check(&v, "shims")[0];
    assert_eq!(c["status"], "ok");
    assert_eq!(c["message"], "rigg's files are up to date");
    assert_eq!(c["fix"], Value::Null);
}

#[test]
fn doctor_shims_check_without_a_shim_binary_to_compare_is_still_ok() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let shims = s.home().join("bin");
    std::fs::create_dir_all(&shims).unwrap();
    for n in shim_names() {
        std::fs::write(shims.join(n), b"x").unwrap();
    }
    let bin = TempDir::new().unwrap();
    let rigg = bin.path().join("rigg.exe");
    std::fs::copy(RIGG, &rigg).unwrap();
    let v = doctor(&s, &rigg);
    let c = check(&v, "shims")[0];
    assert_eq!(c["status"], "ok");
    assert!(c["message"].as_str().unwrap().contains("could not check"));
}

#[test]
fn doctor_default_check_states() {
    let s = Sandbox::new();
    let st = |s: &Sandbox| {
        let v = json(&s.run(&["doctor", "--json"]));
        let c = check(&v, "default")[0].clone();
        (
            c["status"].as_str().unwrap().to_string(),
            c["message"].as_str().unwrap().to_string(),
        )
    };
    assert_eq!(st(&s), ("warn".into(), "no global default is set".into()));
    s.set_default("22.12.0");
    let (status, msg) = st(&s);
    assert_eq!(status, "fail");
    assert_eq!(msg, "the global default node 22.12.0 is not installed");
    s.fake_install("22.12.0");
    assert_eq!(
        st(&s),
        ("ok".into(), "global default is node v22.12.0".into())
    );
    // A partial default resolves through what is installed.
    s.set_default("22");
    assert_eq!(
        st(&s),
        ("ok".into(), "global default is node v22.12.0".into())
    );
}

#[test]
fn doctor_config_check_states() {
    let s = Sandbox::new();
    let c = |s: &Sandbox| {
        let v = json(&s.run(&["doctor", "--json"]));
        let c = check(&v, "config")[0].clone();
        (
            c["status"].as_str().unwrap().to_string(),
            c["message"].as_str().unwrap().to_string(),
        )
    };
    assert_eq!(
        c(&s),
        ("ok".into(), "no config.toml (using defaults)".into())
    );
    s.set_default("22.12.0");
    assert_eq!(c(&s), ("ok".into(), "config.toml is valid".into()));
    std::fs::write(s.home().join("config.toml"), "[defaults\n").unwrap();
    let (status, msg) = c(&s);
    assert_eq!(status, "fail");
    assert!(msg.contains("config.toml"), "{msg}");
    let v = json(&s.run(&["doctor", "--json"]));
    assert_eq!(
        check(&v, "config")[0]["fix"],
        "Fix the syntax or delete the file"
    );
}

#[test]
fn doctor_project_check_states() {
    let s = Sandbox::new();
    let c = |s: &Sandbox| {
        let v = json(&s.run(&["doctor", "--json"]));
        let c = check(&v, "project")[0].clone();
        (
            c["status"].as_str().unwrap().to_string(),
            c["message"].as_str().unwrap().to_string(),
            c["fix"].clone(),
        )
    };
    let (st, msg, _) = c(&s);
    assert_eq!(
        (st.as_str(), msg.as_str()),
        ("ok", "no Node version is pinned for this directory")
    );
    s.pin("20");
    let (st, msg, fix) = c(&s);
    assert_eq!(st, "warn");
    assert!(
        msg.starts_with("node 20 (from .nvmrc in ") && msg.ends_with(") is not installed"),
        "{msg}"
    );
    assert_eq!(fix, "Run: rigg install node 20");
    s.fake_install("20.19.6");
    let (st, msg, fix) = c(&s);
    assert_eq!(st, "ok");
    assert!(msg.starts_with("node v20.19.6 (from .nvmrc in "), "{msg}");
    assert_eq!(fix, Value::Null);
}

#[test]
fn doctor_path_checks_report_a_missing_shims_directory_on_path() {
    let s = Sandbox::new();
    let empty = TempDir::new().unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["doctor", "--json"])
        .env("PATH", empty.path())
        .env("PATHEXT", ".EXE")
        .output()
        .unwrap();
    let v = json(&o);
    // The temporary shims directory is on neither the user PATH nor this process's PATH.
    let p = check(&v, "path")[0];
    assert!(
        ["fail", "warn"].contains(&p["status"].as_str().unwrap()),
        "{p}"
    );
    // The shadowing check still runs (see the dedicated tests below).
    assert_eq!(check(&v, "shadowing").len(), 1);
}

#[test]
fn doctor_shadowing_names_each_competing_node_before_the_shims() {
    let s = Sandbox::new();
    let shims = s.home().join("bin");
    std::fs::create_dir_all(&shims).unwrap();
    let rival_a = TempDir::new().unwrap();
    let rival_b = TempDir::new().unwrap();
    let after = TempDir::new().unwrap();
    for d in [&rival_a, &rival_b, &after] {
        std::fs::write(d.path().join("node.exe"), b"x").unwrap();
    }
    std::fs::write(shims.join("node.exe"), b"x").unwrap();
    let path =
        std::env::join_paths([rival_a.path(), rival_b.path(), &shims, after.path()]).unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["doctor", "--json"])
        .env("PATH", &path)
        .env("PATHEXT", ".EXE")
        .output()
        .unwrap();
    let v = json(&o);
    let sh = check(&v, "shadowing");
    assert_eq!(
        sh.len(),
        2,
        "one warning per rival, none for the one after: {sh:?}"
    );
    for (c, dir) in sh.iter().zip([&rival_a, &rival_b]) {
        assert_eq!(c["status"], "warn");
        let m = c["message"].as_str().unwrap();
        assert!(
            m.contains(&dir.path().join("node.exe").display().to_string()),
            "{m}"
        );
        assert!(m.contains("before rigg (source: "), "{m}");
        assert!(c["fix"].as_str().unwrap().contains("Move rigg's folder"));
    }
}

#[test]
fn doctor_shadowing_is_ok_when_the_shims_come_first_and_ignores_rigg_managed_dirs() {
    let s = Sandbox::new();
    let shims = s.home().join("bin");
    std::fs::create_dir_all(&shims).unwrap();
    std::fs::write(shims.join("node.exe"), b"x").unwrap();
    // A rigg-managed version directory ahead of the shims (e.g. from `rigg env`) is fine.
    s.fake_install("22.12.0");
    let managed = s.version_dir("22.12.0");
    let other = TempDir::new().unwrap();
    std::fs::write(other.path().join("node.exe"), b"x").unwrap();
    let path = std::env::join_paths([managed.as_path(), shims.as_path(), other.path()]).unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["doctor", "--json"])
        .env("PATH", &path)
        .env("PATHEXT", ".EXE")
        .output()
        .unwrap();
    let v = json(&o);
    let sh = check(&v, "shadowing");
    assert_eq!(sh.len(), 1);
    assert_eq!(sh[0]["status"], "ok");
    assert_eq!(sh[0]["message"], "no other node.exe comes before rigg");
}

#[test]
fn doctor_text_output_has_a_status_tag_and_an_indented_fix() {
    let s = Sandbox::new();
    let o = s.run(&["doctor"]);
    let text = out(&o);
    for line in text.lines() {
        assert!(
            line.starts_with("ok    ")
                || line.starts_with("warn  ")
                || line.starts_with("fail  ")
                || line.starts_with("      fix: "),
            "unexpected line: {line:?}"
        );
    }
    assert!(text.contains("      fix: Run: rigg setup"), "{text}");
}

#[test]
fn doctor_exit_code_is_1_exactly_when_a_check_fails() {
    let s = Sandbox::new();
    for _ in 0..2 {
        let o = s.run(&["doctor", "--json"]);
        let any_fail = json(&o)["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["status"] == "fail");
        assert_eq!(code(&o), i32::from(any_fail));
        let o = s.run(&["doctor"]);
        assert_eq!(code(&o), i32::from(any_fail));
        s.set_default("1.0.0"); // second round: default not installed -> still failing
    }
}

// ================================================================ bug-fix regressions (B1-B4)

/// Spawn rigg with stdout piped and close the read end at once, as `rigg x | head -1` does
/// when `head` exits early. Returns the exit code and stderr.
fn run_with_closed_stdout(s: &Sandbox, args: &[&str]) -> (Option<i32>, String) {
    use std::process::Stdio;
    let mut child = s
        .cmd(Path::new(RIGG), s.work(), args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let mut e = String::new();
    std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut e).unwrap();
    let st = child.wait().unwrap();
    (st.code(), e.replace("\r\n", "\n"))
}

#[test]
fn a_closed_stdout_pipe_never_panics() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.fake_install("20.19.6");
    s.set_default("22.12.0");
    for args in [
        &["ls-remote"][..],
        &["ls-remote", "--json"],
        &["list"],
        &["list", "--json"],
        &["current"],
        &["doctor"],
        &["env"],
    ] {
        let (code, e) = run_with_closed_stdout(&s, args);
        assert!(!e.contains("panicked"), "{args:?}: {e}");
        assert!(!e.contains("failed printing"), "{args:?}: {e}");
        assert_ne!(code, Some(101), "{args:?}: {e}");
        assert!(!e.contains("os error"), "{args:?}: {e}");
    }
    // Exit quietly with 0, as most CLIs do on EPIPE.
    let (code, e) = run_with_closed_stdout(&s, &["ls-remote"]);
    assert_eq!(code, Some(0), "{e}");
}

#[test]
fn current_for_the_global_default_has_no_nested_parentheses() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    let o = s.run(&["current"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    let line = text.trim();
    assert!(line.starts_with("node 22.12.0 (global default, "), "{line}");
    assert!(line.ends_with("config.toml)"), "{line}");
    assert_eq!(line.matches('(').count(), 1, "{line}");
    assert_eq!(line.matches(')').count(), 1, "{line}");
    // The JSON label keeps its documented wording.
    let v = json(&s.run(&["current", "--json"]));
    assert!(
        v["sourceLabel"]
            .as_str()
            .unwrap()
            .starts_with("from global default (")
    );
    // Not installed: still one pair.
    s.set_default("20.1.0");
    let o = s.run(&["current"]);
    let text = out(&o);
    let line = text.trim();
    assert!(line.starts_with("node 20.1.0 (global default, "), "{line}");
    assert!(line.ends_with(", not installed)"), "{line}");
    assert_eq!(line.matches('(').count(), 1, "{line}");
}

#[test]
fn doctor_reports_an_invalid_config_exactly_once() {
    let s = Sandbox::new();
    std::fs::write(s.home().join("config.toml"), "[defaults\nnode = 1\n").unwrap();
    let o = s.run(&["doctor", "--json"]);
    let v = json(&o);
    let all = v["checks"].to_string();
    assert_eq!(
        all.matches("config.toml").count(),
        1,
        "the config error must appear in one check only: {all}"
    );
    assert_eq!(check(&v, "config")[0]["status"], "fail");
    // The other checks that depend on the config point at it instead of repeating it.
    assert!(
        check(&v, "default")[0]["message"]
            .as_str()
            .unwrap()
            .contains("config check")
    );
    assert!(
        check(&v, "project")[0]["message"]
            .as_str()
            .unwrap()
            .contains("config check")
    );
}

#[test]
fn doctor_still_checks_shadowing_when_the_shims_are_not_on_this_terminals_path() {
    let s = Sandbox::new();
    let a = TempDir::new().unwrap();
    let b = TempDir::new().unwrap();
    for d in [&a, &b] {
        std::fs::write(d.path().join("node.exe"), b"x").unwrap();
    }
    let path = std::env::join_paths([a.path(), b.path()]).unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["doctor", "--json"])
        .env("PATH", &path)
        .env("PATHEXT", ".EXE")
        .output()
        .unwrap();
    let v = json(&o);
    let sh = check(&v, "shadowing");
    assert_eq!(sh.len(), 2, "every node.exe on PATH is listed: {sh:?}");
    let first = sh[0]["message"].as_str().unwrap();
    let second = sh[1]["message"].as_str().unwrap();
    let a_exe = a.path().join("node.exe").display().to_string();
    let b_exe = b.path().join("node.exe").display().to_string();
    assert!(first.starts_with(&a_exe), "{first}");
    assert!(first.contains("would run instead of rigg"), "{first}");
    assert!(first.contains("isn't on this terminal's PATH"), "{first}");
    assert_eq!(sh[0]["status"], "warn");
    assert!(second.starts_with(&b_exe), "{second}");
    assert!(second.contains("would not win"), "{second}");
    assert!(
        sh.iter()
            .all(|c| !c["message"].as_str().unwrap().starts_with("skipped")),
        "{sh:?}"
    );
}

#[test]
fn doctor_shadowing_with_no_node_on_a_path_without_shims_is_not_skipped() {
    let s = Sandbox::new();
    let empty = TempDir::new().unwrap();
    let o = s
        .cmd(Path::new(RIGG), s.work(), &["doctor", "--json"])
        .env("PATH", empty.path())
        .env("PATHEXT", ".EXE")
        .output()
        .unwrap();
    let v = json(&o);
    let sh = check(&v, "shadowing");
    assert_eq!(sh.len(), 1);
    assert_eq!(sh[0]["status"], "ok");
    assert!(
        sh[0]["message"]
            .as_str()
            .unwrap()
            .contains("no node.exe on this terminal's PATH")
    );
}

#[test]
fn nvmrc_beats_node_version_in_the_same_directory() {
    let s = Sandbox::new();
    std::fs::write(s.work().join(".nvmrc"), "20\n").unwrap();
    std::fs::write(s.work().join(".node-version"), "22\n").unwrap();
    let v = json(&s.run(&["current", "--json"]));
    assert_eq!(v["spec"], "20");
    assert!(v["sourceLabel"].as_str().unwrap().contains(".nvmrc"));
}

#[test]
fn install_hints_are_valid_commands_for_ranges_and_shell_characters() {
    let s = Sandbox::new();
    s.seed_index();
    // The spec comes from the project: plain `rigg install` is the right suggestion.
    for spec in [">=99", "^98", "98 || 99", ">=98 <100", "<1"] {
        let o = s.run_env(&["which"], &[("RIGG_NODE_VERSION", spec)]);
        assert_eq!(code(&o), 1, "{spec}");
        let e = err(&o);
        assert!(e.contains("is not installed. Run: rigg install"), "{e}");
        assert!(
            e.trim_end().ends_with("Run: rigg install"),
            "range specs must not be pasted into the command: {e}"
        );
    }
    // `rigg doctor` says the same.
    s.pin(">=99");
    let v = json(&s.run(&["doctor", "--json"]));
    assert_eq!(check(&v, "project")[0]["fix"], "Run: rigg install");
    std::fs::remove_file(s.work().join(".nvmrc")).unwrap();

    // The spec was typed on this command line: quote it for PowerShell.
    let o = s.run(&["default", ">=99"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o)
            .trim_end()
            .ends_with("Run: rigg install node '>=99'"),
        "{}",
        err(&o)
    );
    let o = s.run(&["default", "it's|a ^spec"]);
    assert!(
        err(&o)
            .trim_end()
            .ends_with("Run: rigg install node 'it''s|a ^spec'"),
        "{}",
        err(&o)
    );
    // Plain specs stay plain.
    let o = s.run(&["default", "99"]);
    assert!(err(&o).trim_end().ends_with("Run: rigg install node 99"));
}

// ------------------------------------------------------------------ rigg installer (installer.md)
// `--path add` is never run here: it would write the real user PATH. With a temporary
// `RIGG_HOME`, which is on nobody's PATH, `remove` has nothing to take off.

#[cfg(windows)]
#[test]
fn the_installer_commands_are_hidden_but_work() {
    let s = Sandbox::new();
    let run = |args: &[&str]| s.cmd(Path::new(RIGG), s.work(), args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();

    assert!(!text(&run(&["--help"]).stdout).contains("installer"));
    assert_eq!(run(&["installer", "status"]).status.code(), Some(3));
    let empty = run(&["installer", "preview"]);
    assert_eq!(
        (empty.status.code(), text(&empty.stdout)),
        (Some(0), String::new())
    );

    let node = s.home().join(r"versions\node\22.1.0");
    std::fs::create_dir_all(&node).unwrap();
    std::fs::write(node.join("node.exe"), b"fake").unwrap();
    std::fs::write(s.home().join("mine.txt"), b"keep").unwrap();
    assert!(text(&run(&["installer", "preview"]).stdout).starts_with("Node 22.1.0"));

    let removed = run(&["installer", "remove"]);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    let left: Vec<_> = std::fs::read_dir(s.home())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["mine.txt"]);
}
