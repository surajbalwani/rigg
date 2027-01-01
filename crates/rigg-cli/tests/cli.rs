//! End-to-end tests of the `rigg` binary against a temporary `RIGG_HOME`.
//!
//! Versions are faked by creating `versions\node\<v>\node.exe`; the release index comes from
//! the fixture in rigg-core (installed versions used: 24.12.0 Krypton, 22.12.0 Jod).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const RIGG: &str = env!("CARGO_BIN_EXE_rigg");

struct Sandbox {
    home: TempDir,
    work: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Sandbox {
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

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(RIGG)
            .args(args)
            .current_dir(cwd)
            .env("RIGG_HOME", self.home())
            .env("NO_COLOR", "1")
            .env_remove("RIGG_NODE_VERSION")
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(self.work(), args)
    }

    fn fake_install(&self, version: &str) {
        let dir = self.home().join("versions").join("node").join(version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("node.exe"), b"fake node").unwrap();
    }

    fn seed_index(&self) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../rigg-core/src/install/fixtures/index.json");
        let body = std::fs::read(fixture).unwrap();
        let cache = self.home().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        // Written now, so it counts as fresh (< 1 hour) and no network is needed.
        std::fs::write(cache.join("index.json"), body).unwrap();
    }

    fn set_default(&self, version: &str) {
        std::fs::write(
            self.home().join("config.toml"),
            format!("[defaults]\nnode = \"{version}\"\n"),
        )
        .unwrap();
    }

    fn version_dir(&self, v: &str) -> PathBuf {
        self.home().join("versions").join("node").join(v)
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", out(o)))
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

// ---------------------------------------------------------------- list

#[test]
fn list_empty() {
    let s = Sandbox::new();
    let o = s.run(&["list"]);
    assert_eq!(code(&o), 0);
    assert_eq!(
        out(&o).trim(),
        "No node versions installed. Try: rigg install lts/*"
    );
    let o = s.run(&["list", "--json"]);
    assert_eq!(
        json(&o),
        serde_json::json!({"tool": "node", "versions": []})
    );
}

#[test]
fn list_populated_with_markers() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("24.12.0");
    s.fake_install("22.12.0");
    s.fake_install("22.11.0");
    s.set_default("24.12.0");
    std::fs::write(s.work().join(".node-version"), "22\n").unwrap();

    let o = s.run(&["ls"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].starts_with("* v24.12.0"), "{text}");
    assert!(
        lines[0].contains("(Krypton)") && lines[0].ends_with("default"),
        "{text}"
    );
    assert!(
        lines[1].starts_with("→ v22.12.0") && lines[1].contains("(Jod)"),
        "{text}"
    );
    assert!(lines[2].starts_with("  v22.11.0"), "{text}");

    let v = json(&s.run(&["list", "--json"]));
    assert_eq!(v["tool"], "node");
    let vs = v["versions"].as_array().unwrap();
    assert_eq!(vs.len(), 3);
    assert_eq!(vs[0]["version"], "24.12.0");
    assert_eq!(vs[0]["lts"], "Krypton");
    assert_eq!(vs[0]["isDefault"], true);
    assert_eq!(vs[0]["isCurrent"], false);
    assert_eq!(vs[1]["version"], "22.12.0");
    assert_eq!(vs[1]["isCurrent"], true);
    assert_eq!(vs[2]["version"], "22.11.0");
    assert!(
        vs[0]["path"]
            .as_str()
            .unwrap()
            .ends_with(r"versions\node\24.12.0")
    );
}

// ---------------------------------------------------------------- ls-remote

#[test]
fn ls_remote_default_hides_prereleases_and_marks_installed() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    let o = s.run(&["ls-remote"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    assert!(!text.contains("alpha"), "{text}");
    assert!(
        text.lines().next().unwrap().starts_with("v26.13.1"),
        "{text}"
    );
    let jod = text
        .lines()
        .find(|l| l.starts_with("v22.12.0 "))
        .expect(&text);
    assert!(jod.contains("(Jod)") && jod.ends_with("installed"), "{jod}");
    let other = text.lines().find(|l| l.starts_with("v24.12.0 ")).unwrap();
    assert!(!other.contains("installed"));
}

#[test]
fn ls_remote_pre_lts_major_and_latest_per_major() {
    let s = Sandbox::new();
    s.seed_index();

    let text = out(&s.run(&["ls-remote", "--pre"]));
    assert!(text.contains("alpha"), "{text}");

    let text = out(&s.run(&["ls-remote", "--lts"]));
    assert!(
        !text.lines().any(|l| l.starts_with("v24.10.0")),
        "24.10.0 is not LTS: {text}"
    );
    assert!(text.contains("v24.12.0"));

    let text = out(&s.run(&["ls-remote", "--major", "22"]));
    assert!(text.lines().count() >= 1);
    assert!(text.lines().all(|l| l.starts_with("v22.")), "{text}");

    let o = s.run(&["ls-remote", "--latest-per-major"]);
    let text = out(&o);
    let majors: Vec<&str> = text.lines().map(|l| l.split('.').next().unwrap()).collect();
    let mut dedup = majors.clone();
    dedup.dedup();
    assert_eq!(majors, dedup, "one line per major: {text}");
    let l22 = text.lines().find(|l| l.starts_with("v22.")).unwrap();
    assert!(l22.contains("v22.12.0") && l22.contains("(Jod)"), "{l22}");
    assert!(
        ["active", "maintenance", "eol", "current"]
            .iter()
            .any(|w| l22.contains(w)),
        "{l22}"
    );
}

#[test]
fn ls_remote_json() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("24.12.0");
    let v = json(&s.run(&["ls-remote", "--json", "--lts"]));
    assert_eq!(v["tool"], "node");
    let first = &v["versions"][0];
    for key in ["version", "date", "lts", "security", "installed"] {
        assert!(first.get(key).is_some(), "missing {key}: {first}");
    }
    let k = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["version"] == "24.12.0")
        .unwrap();
    assert_eq!(k["installed"], true);
    assert_eq!(k["lts"], "Krypton");
}

// ---------------------------------------------------------------- default

#[test]
fn default_installed_writes_exact_version_and_keeps_other_keys() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    std::fs::write(
        s.home().join("config.toml"),
        "theme = \"dark\"\n[defaults]\nbun = \"1.2.0\"\n[mirrors]\nnode = \"https://m.test\"\n",
    )
    .unwrap();
    let o = s.run(&["default", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).contains("v22.12.0"));
    let cfg = std::fs::read_to_string(s.home().join("config.toml")).unwrap();
    let t: toml_check::Doc = toml_check::parse(&cfg);
    assert_eq!(t.get("defaults.node"), "22.12.0");
    assert_eq!(t.get("defaults.bun"), "1.2.0");
    assert_eq!(t.get("theme"), "dark");
    assert_eq!(t.get("mirrors.node"), "https://m.test");
}

#[test]
fn default_not_installed_fails() {
    let s = Sandbox::new();
    let o = s.run(&["default", "node", "22"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("node 22 is not installed. Run: rigg install node 22"),
        "{}",
        err(&o)
    );
    assert!(!s.home().join("config.toml").exists());
}

// ---------------------------------------------------------------- use

#[test]
fn use_creates_node_version_and_warns_when_missing() {
    let s = Sandbox::new();
    let o = s.run(&["use", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).starts_with("Pinned node 22 for "), "{}", out(&o));
    assert!(out(&o).contains("(.node-version)"));
    assert!(err(&o).contains("node 22 isn't installed yet. Run: rigg install"));
    assert_eq!(
        std::fs::read_to_string(s.work().join(".node-version")).unwrap(),
        "22\n"
    );
}

#[test]
fn use_updates_existing_nvmrc_instead_of_creating_a_second_file() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    std::fs::write(s.work().join(".nvmrc"), "18\n").unwrap();
    let o = s.run(&["use", "24"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).contains("(.nvmrc)"), "{}", out(&o));
    assert!(err(&o).is_empty(), "{}", err(&o));
    assert_eq!(
        std::fs::read_to_string(s.work().join(".nvmrc")).unwrap(),
        "24\n"
    );
    assert!(!s.work().join(".node-version").exists());
}

#[test]
fn use_global_is_default() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let o = s.run(&["use", "--global", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        std::fs::read_to_string(s.home().join("config.toml"))
            .unwrap()
            .contains("22.12.0")
    );
    assert!(!s.work().join(".node-version").exists());
}

// ---------------------------------------------------------------- current / which

#[test]
fn current_installed_not_installed_and_nothing() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");

    // Nothing resolves.
    let o = s.run(&["current"]);
    assert_eq!(code(&o), 1);
    let v = json(&s.run(&["current", "--json"]));
    assert_eq!(v["version"], serde_json::Value::Null);
    assert_eq!(v["installed"], false);

    // Installed.
    std::fs::write(s.work().join(".nvmrc"), "v22\n").unwrap();
    let o = s.run(&["current"]);
    assert_eq!(code(&o), 0);
    let text = out(&o);
    assert!(text.starts_with("node 22.12.0 (from .nvmrc in "), "{text}");
    assert!(!text.contains("not installed"));
    let v = json(&s.run(&["current", "--json"]));
    assert_eq!(v["tool"], "node");
    assert_eq!(v["spec"], "22");
    assert_eq!(v["version"], "22.12.0");
    assert_eq!(v["installed"], true);
    assert_eq!(v["source"]["type"], "file");
    assert!(
        v["sourceLabel"]
            .as_str()
            .unwrap()
            .starts_with("from .nvmrc in")
    );

    // Not installed.
    std::fs::write(s.work().join(".nvmrc"), "20\n").unwrap();
    let o = s.run(&["current"]);
    assert_eq!(code(&o), 0);
    let text = out(&o);
    assert!(
        text.starts_with("node 20 (from .nvmrc in ") && text.contains(", not installed"),
        "{text}"
    );
    let v = json(&s.run(&["current", "--json"]));
    assert_eq!(v["installed"], false);
    assert_eq!(v["version"], serde_json::Value::Null);
}

#[test]
fn current_resolves_lts_alias_through_cached_index() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("24.12.0");
    s.fake_install("22.12.0");
    std::fs::write(s.work().join(".nvmrc"), "lts/jod\n").unwrap();
    let text = out(&s.run(&["current"]));
    assert!(text.starts_with("node 22.12.0 (from .nvmrc"), "{text}");
}

#[test]
fn current_alias_specs_with_and_without_cached_index() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    s.fake_install("22.12.0");
    let version = |s: &Sandbox, spec: &str| {
        std::fs::write(
            s.work().join(".nvmrc"),
            format!(
                "{spec}
"
            ),
        )
        .unwrap();
        json(&s.run(&["current", "--json"]))["version"].clone()
    };
    // No index: lts/* and latest pick the newest installed, codenames do not match.
    assert_eq!(version(&s, "lts/*"), "24.12.0");
    assert_eq!(version(&s, "latest"), "24.12.0");
    assert_eq!(version(&s, "lts/jod"), serde_json::Value::Null);
    // With the index: aliases resolve precisely.
    s.seed_index();
    assert_eq!(version(&s, "lts/*"), "24.12.0");
    assert_eq!(version(&s, "lts/jod"), "22.12.0");
    assert_eq!(version(&s, "LTS/Krypton"), "24.12.0");
    assert_eq!(version(&s, "latest"), "24.12.0");
    assert_eq!(version(&s, "lts/iron"), serde_json::Value::Null);
}

#[test]
fn which_prints_real_exe_or_fails() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    std::fs::write(s.work().join(".node-version"), "22").unwrap();
    let o = s.run(&["which"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let p = out(&o);
    assert!(p.trim().ends_with(r"versions\node\22.12.0\node.exe"), "{p}");
    assert!(Path::new(p.trim()).is_file());

    std::fs::write(s.work().join(".node-version"), "20").unwrap();
    let o = s.run(&["which", "node"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("not installed"));
}

#[test]
fn other_tools_are_not_supported_yet() {
    let s = Sandbox::new();
    let o = s.run(&["list", "bun"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("bun is not supported yet (planned: M3)"),
        "{}",
        err(&o)
    );
}

#[test]
fn usage_errors_exit_2() {
    let s = Sandbox::new();
    assert_eq!(code(&s.run(&["bogus"])), 2);
    assert_eq!(code(&s.run(&["default"])), 2);
}

// ---------------------------------------------------------------- env

#[test]
fn env_all_shells_and_json() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    let bin = s.version_dir("22.12.0").display().to_string();

    let ps = out(&s.run(&["env"]));
    assert_eq!(ps.trim(), format!("$env:PATH = \"{bin};\" + $env:PATH"));
    let ps2 = out(&s.run(&["env", "--shell", "powershell"]));
    assert_eq!(ps, ps2);

    let cmd = out(&s.run(&["env", "--shell", "cmd"]));
    assert_eq!(cmd.trim(), format!("set \"PATH={bin};%PATH%\""));

    let bash = out(&s.run(&["env", "--shell", "bash"]));
    let b = bash.trim();
    assert!(
        b.starts_with("export PATH=\"/") && b.ends_with(":$PATH\""),
        "{b}"
    );
    assert!(b.contains("/versions/node/22.12.0"), "{b}");
    assert!(!b.contains('\\'), "{b}");

    let v = json(&s.run(&["env", "--json"]));
    assert_eq!(v["tool"], "node");
    assert_eq!(v["version"], "22.12.0");
    assert_eq!(v["binDir"], bin);
}

#[test]
fn env_without_install_fails() {
    let s = Sandbox::new();
    s.set_default("22.12.0");
    let o = s.run(&["env"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("not installed"));
}

// ---------------------------------------------------------------- setup / doctor

#[test]
fn setup_dry_run_changes_nothing() {
    let s = Sandbox::new();
    // rigg only makes `node`, `npm` and `npx` once it has a Node version.
    s.fake_install("22.12.0");
    // A private copy of rigg.exe with a fake rigg-shim.exe beside it.
    let bin = TempDir::new().unwrap();
    let rigg = bin.path().join("rigg.exe");
    std::fs::copy(RIGG, &rigg).unwrap();
    std::fs::write(bin.path().join("rigg-shim.exe"), b"fake shim").unwrap();

    let o = Command::new(&rigg)
        .args(["setup", "--dry-run"])
        .current_dir(s.work())
        .env("RIGG_HOME", s.home())
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    let shims = s.home().join("bin");
    assert!(
        text.contains(&format!("Folder: {}", shims.display())),
        "{text}"
    );
    for n in ["node.exe", "npm.exe", "npx.exe"] {
        assert!(text.contains(&format!("{n:<10} would create")), "{text}");
    }
    assert!(text.contains("old: ") && text.contains("new: "), "{text}");
    assert!(text.contains(&shims.display().to_string()));
    assert!(text.contains("Dry run: nothing was changed."));
    assert!(
        !shims.exists(),
        "dry run must not create the shims directory"
    );
}

#[test]
fn setup_fails_clearly_without_shim_binary() {
    let s = Sandbox::new();
    let bin = TempDir::new().unwrap();
    let rigg = bin.path().join("rigg.exe");
    std::fs::copy(RIGG, &rigg).unwrap();
    let o = Command::new(&rigg)
        .args(["setup", "--dry-run"])
        .env("RIGG_HOME", s.home())
        .output()
        .unwrap();
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("rigg-shim.exe was not found next to rigg"),
        "{}",
        err(&o)
    );
}

#[test]
fn setup_undo_dry_run_never_touches_the_registry_or_files() {
    let s = Sandbox::new();
    let o = Command::new(RIGG)
        .args(["setup", "--undo", "--dry-run"])
        .current_dir(s.work())
        .env("RIGG_HOME", s.home())
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    let shims = s.home().join("bin");
    assert!(
        text.contains(&format!("Folder: {}", shims.display())),
        "{text}"
    );
    // The temp home's shims dir is never on the real user PATH.
    assert!(
        text.contains("rigg isn't on your PATH. Nothing to undo."),
        "{text}"
    );
    assert!(text.contains("Dry run: nothing was changed."), "{text}");
    assert!(!shims.exists());
}

#[test]
fn setup_help_documents_undo() {
    let o = Command::new(RIGG)
        .args(["setup", "--help"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0);
    assert!(out(&o).contains("--undo") && out(&o).contains("--dry-run"));
}

/// PATH for doctor tests: `n` folders that each hold a fake node.exe, and nothing from the
/// machine running the tests (CI machines have several Node installs on PATH).
fn path_with_nodes(s: &Sandbox, n: usize) -> std::ffi::OsString {
    let dirs = (0..n).map(|i| {
        let d = s.work().join(format!("node-{i}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("node.exe"), b"fake node").unwrap();
        d
    });
    std::env::join_paths(dirs).unwrap()
}

#[test]
fn doctor_json_carries_the_toolchain_of_each_check() {
    let s = Sandbox::new();
    let o = Command::new(RIGG)
        .args(["doctor", "--json"])
        .current_dir(s.work())
        .env("RIGG_HOME", s.home())
        .env("NO_COLOR", "1")
        .env_remove("RIGG_NODE_VERSION")
        .env("PATH", path_with_nodes(&s, 1))
        .output()
        .unwrap();
    let v = json(&o);
    let want = [
        ("shims", serde_json::Value::Null),
        ("path", serde_json::Value::Null),
        ("shadowing", serde_json::Value::from("node")),
        ("default", serde_json::Value::from("node")),
        ("config", serde_json::Value::Null),
        ("project", serde_json::Value::from("node")),
    ];
    let checks = v["checks"].as_array().unwrap();
    assert_eq!(checks.len(), want.len());
    for (c, (id, tc)) in checks.iter().zip(want) {
        assert_eq!(c["id"], id);
        assert_eq!(c["toolchain"], tc, "{id}");
    }
}

#[test]
fn doctor_json_shape() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    let o = s.run(&["doctor", "--json"]);
    // Nothing is set up in a fresh home, so shims/default checks fail.
    assert_eq!(code(&o), 1);
    let v = json(&o);
    let checks = v["checks"].as_array().unwrap();
    assert!(checks.len() >= 6);
    let mut ids = Vec::new();
    for c in checks {
        let st = c["status"].as_str().unwrap();
        assert!(["ok", "warn", "fail"].contains(&st), "{c}");
        assert!(c["message"].as_str().is_some_and(|m| !m.is_empty()));
        assert!(c.get("id").is_some() && c.get("fix").is_some());
        ids.push(c["id"].as_str().unwrap().to_string());
    }
    for want in ["shims", "path", "shadowing", "default", "config", "project"] {
        assert!(ids.iter().any(|i| i == want), "{want} missing in {ids:?}");
    }
    let shims = checks.iter().find(|c| c["id"] == "shims").unwrap();
    assert_eq!(shims["status"], "fail");
    assert_eq!(shims["fix"], "Run: rigg setup");
    let default = checks.iter().find(|c| c["id"] == "default").unwrap();
    assert_eq!(default["status"], "warn");

    // Human output works too.
    let o = s.run(&["doctor"]);
    assert!(out(&o).contains("fail  "), "{}", out(&o));
}

#[test]
fn doctor_flags_a_broken_config() {
    let s = Sandbox::new();
    std::fs::write(s.home().join("config.toml"), "= nope").unwrap();
    let v = json(&s.run(&["doctor", "--json"]));
    let c = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "config")
        .unwrap();
    assert_eq!(c["status"], "fail");
}

// ---------------------------------------------------------------- uninstall

#[test]
fn uninstall_normal_and_unknown() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    s.set_default("24.12.0");

    let o = s.run(&["uninstall", "22"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).contains("Uninstalled node v22.12.0"));
    assert!(!s.version_dir("22.12.0").exists());
    assert!(s.version_dir("24.12.0").exists());

    let o = s.run(&["uninstall", "node", "18"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("Installed versions: v24.12.0"),
        "{}",
        err(&o)
    );
}

#[test]
fn uninstall_default_is_refused_unless_forced() {
    let s = Sandbox::new();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");

    let o = s.run(&["uninstall", "22.12.0"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("global default") && err(&o).contains("--force"),
        "{}",
        err(&o)
    );
    assert!(s.version_dir("22.12.0").exists());

    let o = s.run(&["uninstall", "22.12.0", "--force"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(!s.version_dir("22.12.0").exists());
    let cfg = std::fs::read_to_string(s.home().join("config.toml")).unwrap();
    assert!(!cfg.contains("22.12.0"), "default must be cleared: {cfg}");
}

#[cfg(windows)]
#[test]
fn uninstall_junction_removes_only_the_link() {
    let s = Sandbox::new();
    let outside = TempDir::new().unwrap();
    std::fs::write(outside.path().join("precious.txt"), "keep me").unwrap();
    std::fs::create_dir(outside.path().join("sub")).unwrap();
    std::fs::write(outside.path().join("sub").join("deep.txt"), "keep me too").unwrap();

    let node_dir = s.home().join("versions").join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let link = node_dir.join("20.1.0");
    rigg_core::platform::create_junction(&link, outside.path()).unwrap();
    assert!(link.join("precious.txt").exists());

    let o = s.run(&["uninstall", "20.1.0"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        std::fs::symlink_metadata(&link).is_err(),
        "junction should be gone"
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("precious.txt")).unwrap(),
        "keep me"
    );
    assert!(outside.path().join("sub").join("deep.txt").exists());
}

// ---------------------------------------------------------------- real network

/// `cargo test -p rigg-cli real_install -- --ignored --nocapture`
#[test]
#[ignore = "downloads ~35 MB from nodejs.org"]
fn real_install_lts_then_which_and_run() {
    let s = Sandbox::new();
    let o = s.run(&["install", "lts/*"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    println!("stdout:\n{}\nstderr:\n{}", out(&o), err(&o));
    assert!(out(&o).contains("Installed node v"));
    assert!(out(&o).contains("Set as default"));

    let o = s.run(&["which", "node"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let exe = out(&o).trim().to_string();
    assert!(Path::new(&exe).is_file(), "{exe}");
    let v = Command::new(&exe).arg("-v").output().unwrap();
    let printed = String::from_utf8_lossy(&v.stdout).trim().to_string();
    assert!(printed.starts_with('v'), "{printed}");
    assert!(exe.contains(printed.trim_start_matches('v')));

    // A second install is a no-op.
    let o = s.run(&["install", "lts/*"]);
    assert!(out(&o).contains("is already installed"), "{}", out(&o));
}

/// Tiny TOML dotted-key lookup using the parser rigg-core already depends on.
mod toml_check {
    pub struct Doc(serde_json::Value);

    pub fn parse(text: &str) -> Doc {
        // `rigg-core` re-exports nothing for TOML; go through its config reader instead.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.toml");
        std::fs::write(&p, text).unwrap();
        let table = rigg_core::config::read_table(&p).unwrap();
        Doc(serde_json::to_value(table).unwrap())
    }

    impl Doc {
        pub fn get(&self, dotted: &str) -> String {
            let mut v = &self.0;
            for part in dotted.split('.') {
                v = &v[part];
            }
            v.as_str()
                .unwrap_or_else(|| panic!("{dotted} missing"))
                .to_string()
        }
    }
}

// ---------------------------------------------------------------- adopt (M2.3)
//
// Test seam: a debug build of rigg-core (which is what `cargo test` runs) honours
// `RIGG_ADOPT_FAKE_VERSION`, the text a node.exe is pretended to print for `--version`, so a
// fake node.exe can be adopted. Release builds ignore it.

const FAKE_V: &str = "26.13.1";

/// A fake Node install: a few files and an empty folder. Returns its folder.
fn fake_node_install(root: &Path) -> PathBuf {
    let dir = root.join("nodejs");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    std::fs::write(dir.join("node.exe"), b"not really node").unwrap();
    std::fs::write(dir.join("lib").join("pad.bin"), vec![9u8; 4096]).unwrap();
    dir
}

fn tree(root: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Option<Vec<u8>>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for p in entries {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if p.is_dir() {
                out.push((rel, None));
                walk(root, &p, out);
            } else {
                out.push((rel, Some(std::fs::read(&p).unwrap())));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

fn run_adopt(sb: &Sandbox, args: &[&str]) -> Output {
    Command::new(RIGG)
        .args(args)
        .current_dir(sb.work())
        .env("RIGG_HOME", sb.home())
        .env("NO_COLOR", "1")
        .env("RIGG_ADOPT_FAKE_VERSION", format!("v{FAKE_V}\r\n"))
        .output()
        .unwrap()
}

#[test]
fn adopt_dry_run_prints_the_plan_and_changes_nothing() {
    let sb = Sandbox::new();
    let src = fake_node_install(sb.work());
    let before = tree(&src);
    let o = run_adopt(&sb, &["adopt", src.to_str().unwrap(), "--dry-run"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    assert!(
        text.starts_with(&format!("Would copy Node.js {FAKE_V} (2 files, ")),
        "{text}"
    );
    assert!(text.contains(" from "), "{text}");
    assert!(
        text.contains(&sb.version_dir(FAKE_V).to_string_lossy().into_owned()),
        "{text}"
    );
    assert!(text.contains("The original stays where it is."), "{text}");
    assert!(text.contains("It would become rigg's default."), "{text}");
    assert!(!sb.home().join("versions").exists());
    assert!(!sb.home().join("config.toml").exists());
    assert_eq!(tree(&src), before);
}

#[test]
fn adopt_dry_run_json_is_the_plan() {
    let sb = Sandbox::new();
    let src = fake_node_install(sb.work());
    let o = run_adopt(
        &sb,
        &["adopt", src.to_str().unwrap(), "--dry-run", "--json"],
    );
    assert_eq!(code(&o), 0, "{}", err(&o));
    let v = json(&o);
    assert_eq!(v["version"], FAKE_V);
    assert_eq!(v["files"], 2);
    assert_eq!(v["willSetDefault"], true);
    assert_eq!(v["alreadyInstalled"], false);
    assert_eq!(v["warnings"], serde_json::json!([]));
    assert_eq!(v["bytes"], 15 + 4096);
    assert!(!sb.home().join("versions").exists());
}

#[test]
fn adopt_copies_the_install_and_leaves_the_original_alone() {
    let sb = Sandbox::new();
    let src = fake_node_install(sb.work());
    let before = tree(&src);
    let o = run_adopt(&sb, &["adopt", src.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let text = out(&o);
    assert!(
        text.contains(&format!("Adopted Node.js {FAKE_V} into rigg")),
        "{text}"
    );
    assert!(text.contains("Set as default"), "{text}");
    assert!(
        text.contains("You can uninstall the original when you're ready."),
        "{text}"
    );
    assert!(!text.contains("after adopting"), "{text}");
    assert_eq!(tree(&sb.version_dir(FAKE_V)), before, "an exact copy");
    assert_eq!(tree(&src), before, "the original is untouched");
    let cfg = std::fs::read_to_string(sb.home().join("config.toml")).unwrap();
    assert!(cfg.contains(FAKE_V), "{cfg}");
    // Stage lines go to stderr, like install.
    let e = err(&o);
    assert!(e.contains("Copying"), "{e}");
    // No temp dir is left behind.
    let names: Vec<_> = std::fs::read_dir(sb.home().join("versions/node"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![FAKE_V.to_string()]);
}

#[test]
fn adopt_accepts_the_node_exe_path_and_prints_the_result_as_json() {
    let sb = Sandbox::new();
    let src = fake_node_install(sb.work());
    let exe = src.join("node.exe");
    let o = run_adopt(&sb, &["adopt", exe.to_str().unwrap(), "--json"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    let v = json(&o);
    assert_eq!(v["version"], FAKE_V);
    assert_eq!(v["alreadyInstalled"], false);
    assert_eq!(v["setAsDefault"], true);
    assert_eq!(
        v["to"].as_str().unwrap(),
        sb.version_dir(FAKE_V).to_string_lossy()
    );
    assert!(sb.version_dir(FAKE_V).join("node.exe").is_file());
}

#[test]
fn adopt_keeps_an_existing_default() {
    let sb = Sandbox::new();
    sb.fake_install("22.12.0");
    sb.set_default("22.12.0");
    let src = fake_node_install(sb.work());
    let o = run_adopt(&sb, &["adopt", src.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(!out(&o).contains("Set as default"), "{}", out(&o));
    let cfg = std::fs::read_to_string(sb.home().join("config.toml")).unwrap();
    assert!(cfg.contains("22.12.0") && !cfg.contains(FAKE_V), "{cfg}");
}

#[test]
fn adopting_twice_says_so_and_copies_nothing() {
    let sb = Sandbox::new();
    let src = fake_node_install(sb.work());
    assert_eq!(code(&run_adopt(&sb, &["adopt", src.to_str().unwrap()])), 0);
    std::fs::write(sb.version_dir(FAKE_V).join("marker"), b"keep").unwrap();
    let o = run_adopt(&sb, &["adopt", src.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(
        out(&o).contains(&format!("Node.js {FAKE_V} is already in rigg")),
        "{}",
        out(&o)
    );
    assert!(sb.version_dir(FAKE_V).join("marker").is_file());
    let d = run_adopt(&sb, &["adopt", src.to_str().unwrap(), "--dry-run"]);
    assert!(out(&d).contains("is already in rigg"), "{}", out(&d));
}

#[test]
fn adopt_refusals_exit_1_with_the_reason() {
    let sb = Sandbox::new();
    let gone = sb.work().join("gone");
    let o = run_adopt(&sb, &["adopt", gone.to_str().unwrap()]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("rigg: no node.exe in "), "{}", err(&o));
    assert!(out(&o).is_empty());

    // --json: the refusal is machine-readable on stdout.
    let o = run_adopt(&sb, &["adopt", gone.to_str().unwrap(), "--json"]);
    assert_eq!(code(&o), 1);
    let v = json(&o);
    assert_eq!(v["code"], "invalid-path");
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .starts_with("no node.exe in ")
    );
    assert!(v["hint"].is_string());

    // Inside the rigg home.
    sb.fake_install("22.12.0");
    let managed = sb.version_dir("22.12.0");
    let o = run_adopt(&sb, &["adopt", managed.to_str().unwrap(), "--dry-run"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("is already managed by rigg"),
        "{}",
        err(&o)
    );
    assert!(!sb.home().join("versions/node/26.13.1").exists());
}

#[test]
fn adopt_refuses_a_node_exe_that_cannot_report_its_version() {
    // Without the test seam the fake node.exe really is run, and cannot start.
    let sb = Sandbox::new();
    let src = fake_node_install(sb.work());
    let o = Command::new(RIGG)
        .args(["adopt", src.to_str().unwrap(), "--dry-run"])
        .env("RIGG_HOME", sb.home())
        .env("NO_COLOR", "1")
        .env_remove("RIGG_ADOPT_FAKE_VERSION")
        .output()
        .unwrap();
    assert_eq!(code(&o), 1, "{}", out(&o));
    assert!(
        err(&o).contains("could not read the version of "),
        "{}",
        err(&o)
    );
    assert!(!sb.home().join("versions").exists());
}

#[test]
fn adopt_needs_a_path() {
    let sb = Sandbox::new();
    assert_eq!(code(&sb.run(&["adopt"])), 2);
}

// ---------------------------------------------------------------- global

fn seed_ts(s: &Sandbox, version: &str) {
    let d = s
        .home()
        .join("versions/node")
        .join(version)
        .join("node_modules/typescript");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("package.json"),
        r#"{"name":"typescript","version":"5.6.2","bin":{"tsc":"bin/tsc"}}"#,
    )
    .unwrap();
}

#[test]
fn global_list_shows_the_packages_of_the_resolved_version() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.fake_install("24.12.0");
    s.set_default("24.12.0");
    seed_ts(&s, "22.12.0");
    let o = s.run(&["global", "list"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert_eq!(out(&o).trim(), "No global packages for Node v24.12.0.");
    let o = s.run(&["global", "list", "--node", "22"]);
    assert_eq!(out(&o).trim(), "Node v22.12.0\n  typescript 5.6.2  (tsc)");
    let v = json(&s.run(&["global", "list", "--node", "22.12.0", "--json"]));
    assert_eq!(v["nodeVersion"], "22.12.0");
    assert_eq!(v["packages"][0]["bins"][0], "tsc");
}

#[test]
fn global_commands_refuse_before_running_npm() {
    let s = Sandbox::new();
    s.seed_index();
    s.fake_install("22.12.0");
    s.set_default("22.12.0");
    let o = s.run(&["global", "install", "Bad Name"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("not a valid npm package name"),
        "{}",
        err(&o)
    );
    let o = s.run(&["global", "uninstall", "typescript"]);
    assert_eq!(code(&o), 1);
    assert!(
        err(&o).contains("typescript is not installed for Node 22.12.0"),
        "{}",
        err(&o)
    );
    let o = s.run(&["global", "install", "x", "--node", "18"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("node 18 is not installed"), "{}", err(&o));
    let o = s.run(&["global", "update", "x@1"]);
    assert_eq!(code(&o), 1);
    assert!(err(&o).contains("package name only"), "{}", err(&o));
}

// ---------------------------------------------------------------- path traversal

/// A version that climbs out of `versions\node` (from the command line or a project file) must
/// never delete, read or print anything outside it.
#[test]
fn escaping_versions_never_leave_the_versions_folder() {
    let s = Sandbox::new();
    s.fake_install("24.12.0");
    s.set_default("24.12.0");
    let evil = s.home().join("evil");
    std::fs::create_dir_all(&evil).unwrap();
    std::fs::write(evil.join("node.exe"), b"outside").unwrap();
    std::fs::write(evil.join("marker"), b"keep").unwrap();
    let abs = evil.display().to_string();

    let escapes = ["..\\..\\evil", "../../evil", "..", abs.as_str()];
    for spec in escapes {
        for args in [
            vec!["uninstall", spec],
            vec!["uninstall", "--force", spec],
            vec!["default", spec],
            vec!["global", "list", "--node", spec],
        ] {
            let o = s.run(&args);
            assert_ne!(code(&o), 0, "{args:?} must fail: {}{}", out(&o), err(&o));
            assert!(!err(&o).contains("panicked"), "{args:?}: {}", err(&o));
        }
        // `use` only writes the spec into a project file (a spec is data, ranges and aliases
        // are fine there); it must not touch anything outside that directory.
        let scratch = tempfile::TempDir::new().unwrap();
        let o = s.run_in(scratch.path(), &["use", spec]);
        assert!(!err(&o).contains("panicked"), "use {spec:?}: {}", err(&o));
        // The same value pinned by a project file.
        std::fs::write(s.work().join(".nvmrc"), format!("{spec}\n")).unwrap();
        for args in [vec!["which"], vec!["env", "--json"]] {
            let o = s.run(&args);
            assert_ne!(code(&o), 0, "{args:?} with .nvmrc {spec:?}: {}", out(&o));
            assert!(!out(&o).contains("evil"), "{args:?}: {}", out(&o));
        }
    }
    assert!(
        evil.join("marker").is_file(),
        "something deleted outside the versions folder"
    );
    assert!(evil.join("node.exe").is_file());
    assert!(s.version_dir("24.12.0").is_dir());
    assert!(s.home().join("versions").join("node").is_dir());
}

/// Plans (never copies) against the Node installer's folder on this PC, running its real
/// `node.exe --version`. Run by hand: `cargo test -p rigg-cli real_machine_adopt -- --ignored`
#[test]
#[ignore]
fn real_machine_adopt_dry_run() {
    let exe = Path::new(r"C:\Program Files\nodejs\node.exe");
    if !exe.is_file() {
        eprintln!("skipped: no Node.js in Program Files");
        return;
    }
    let sb = Sandbox::new();
    let o = Command::new(RIGG)
        .args(["adopt", exe.to_str().unwrap(), "--dry-run"])
        .env("RIGG_HOME", sb.home())
        .env("NO_COLOR", "1")
        .env_remove("RIGG_ADOPT_FAKE_VERSION")
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(out(&o).starts_with("Would copy Node.js "), "{}", out(&o));
    assert!(!sb.home().join("versions").exists());
}
