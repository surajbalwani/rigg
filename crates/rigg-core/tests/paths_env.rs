//! Tests that depend on process environment variables (`RIGG_HOME`, `LOCALAPPDATA`, ...).
//!
//! Environment variables are process-global, so every test takes `LOCK` and restores what it
//! changed. This file is its own test binary: no other tests share its environment.

#![cfg(windows)]

use rigg_core::install::NodeRelease;
use rigg_core::paths;
use rigg_core::platform::{create_junction, remove_junction};
use rigg_core::resolve::{self, FileKind, Source};
use rigg_core::{Error, Tool};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tempfile::TempDir;

static LOCK: Mutex<()> = Mutex::new(());

struct Env {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl Env {
    /// Lock the environment and remember the current value of `vars`.
    fn new(vars: &[&'static str]) -> Env {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved = vars.iter().map(|v| (*v, std::env::var_os(v))).collect();
        Env {
            _guard: guard,
            saved,
        }
    }

    fn set(&self, k: &str, v: impl AsRef<std::ffi::OsStr>) {
        // SAFETY: serialized by LOCK; no other thread reads the environment concurrently.
        unsafe { std::env::set_var(k, v) };
    }

    fn unset(&self, k: &str) {
        // SAFETY: as above.
        unsafe { std::env::remove_var(k) };
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            // SAFETY: as above (the guard is still held while dropping fields after this).
            unsafe {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
    }
}

const VARS: [&str; 3] = ["RIGG_HOME", "LOCALAPPDATA", "RIGG_NODE_VERSION"];

fn env_with_home(home: &Path) -> Env {
    let e = Env::new(&[
        "RIGG_HOME",
        "LOCALAPPDATA",
        "RIGG_NODE_VERSION",
        "RIGG_BUN_VERSION",
    ]);
    e.set("RIGG_HOME", home);
    e.unset("RIGG_NODE_VERSION");
    e.unset("RIGG_BUN_VERSION");
    e
}

// --- paths::home ---------------------------------------------------------------------------

#[test]
fn rigg_home_wins_and_everything_hangs_off_it() {
    let t = TempDir::new().unwrap();
    let e = env_with_home(t.path());
    let _ = &e;
    assert_eq!(paths::home().unwrap(), t.path());
    assert_eq!(paths::shims_dir().unwrap(), t.path().join("shims"));
    assert_eq!(paths::versions_dir().unwrap(), t.path().join("versions"));
    assert_eq!(paths::cache_dir().unwrap(), t.path().join("cache"));
    assert_eq!(paths::config_file().unwrap(), t.path().join("config.toml"));
}

#[test]
fn rigg_home_may_be_relative_unicode_or_very_long() {
    let e = Env::new(&VARS);
    for home in [
        r"relative\rigg-home".to_string(),
        "rigg-home".to_string(),
        "C:\\Users\\Jos\u{e9}\\\u{65e5}\u{672c}\u{8a9e}\\rigg home".to_string(),
        format!(r"C:\{}", r"very-long-segment\".repeat(60)),
        r"\\server\share\rigg".to_string(),
    ] {
        e.set("RIGG_HOME", &home);
        assert_eq!(paths::home().unwrap(), PathBuf::from(&home), "{home}");
        assert_eq!(
            paths::config_file().unwrap(),
            PathBuf::from(&home).join("config.toml")
        );
    }
}

#[test]
fn empty_rigg_home_falls_back_to_localappdata() {
    let e = Env::new(&VARS);
    e.set("RIGG_HOME", "");
    e.set("LOCALAPPDATA", r"C:\Users\someone\AppData\Local");
    assert_eq!(
        paths::home().unwrap(),
        PathBuf::from(r"C:\Users\someone\AppData\Local").join("rigg")
    );
    e.unset("RIGG_HOME");
    assert_eq!(
        paths::home().unwrap(),
        PathBuf::from(r"C:\Users\someone\AppData\Local").join("rigg")
    );
}

#[test]
fn empty_localappdata_falls_back_to_the_known_folder() {
    let e = Env::new(&VARS);
    e.unset("RIGG_HOME");
    for v in [Some(""), None] {
        match v {
            Some(v) => e.set("LOCALAPPDATA", v),
            None => e.unset("LOCALAPPDATA"),
        }
        match paths::home() {
            Ok(h) => assert!(h.ends_with("rigg"), "{h:?}"),
            Err(err) => assert!(matches!(err, Error::NoDataDir), "{err:?}"),
        }
    }
}

#[test]
fn unicode_localappdata() {
    let e = Env::new(&VARS);
    e.unset("RIGG_HOME");
    e.set(
        "LOCALAPPDATA",
        "C:\\Users\\J\u{f6}rg \u{65e5}\u{672c}\\AppData\\Local",
    );
    assert_eq!(
        paths::shims_dir().unwrap(),
        PathBuf::from("C:\\Users\\J\u{f6}rg \u{65e5}\u{672c}\\AppData\\Local\\rigg\\shims")
    );
}

// --- version directories and launch commands ----------------------------------------------

#[test]
fn version_dirs_and_executables_per_tool() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let v = t.path().join("versions");

    assert_eq!(
        paths::version_dir(Tool::Node, "22.11.0").unwrap(),
        v.join("node").join("22.11.0")
    );
    // npm and npx live in the node directory.
    for tool in [Tool::Npm, Tool::Npx] {
        assert_eq!(
            paths::version_dir(tool, "22.11.0").unwrap(),
            v.join("node").join("22.11.0")
        );
    }
    let node = v.join("node").join("22.11.0");
    assert_eq!(
        paths::tool_exe(Tool::Node, "22.11.0").unwrap(),
        node.join("node.exe")
    );
    assert_eq!(
        paths::tool_exe(Tool::Npm, "22.11.0").unwrap(),
        node.join("npm.cmd")
    );
    assert_eq!(
        paths::tool_exe(Tool::Npx, "22.11.0").unwrap(),
        node.join("npx.cmd")
    );
    assert_eq!(
        paths::tool_exe(Tool::Bun, "1.2.0").unwrap(),
        v.join("bun").join("1.2.0").join("bun.exe")
    );
    assert_eq!(
        paths::tool_exe(Tool::Dotnet, "8.0.100").unwrap(),
        v.join("dotnet").join("8.0.100").join("dotnet.exe")
    );
    assert_eq!(
        paths::tool_exe(Tool::Pnpm, "10.0.0").unwrap(),
        v.join("pnpm").join("10.0.0").join("pnpm.cmd")
    );
    assert_eq!(
        paths::tool_exe(Tool::Yarn, "1.22.0").unwrap(),
        v.join("yarn").join("1.22.0").join("yarn.cmd")
    );
    for tool in Tool::ALL {
        assert_eq!(
            paths::tool_bin_dir(tool, "1.0.0").unwrap(),
            paths::version_dir(tool, "1.0.0").unwrap()
        );
    }
}

#[test]
fn launch_commands() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let node = t.path().join("versions").join("node").join("22.0.0");

    let (prog, args) = paths::launch_command(Tool::Node, "22.0.0").unwrap();
    assert_eq!(prog, node.join("node.exe"));
    assert!(args.is_empty());

    for (tool, script) in [(Tool::Npm, "npm-cli.js"), (Tool::Npx, "npx-cli.js")] {
        let (prog, args) = paths::launch_command(tool, "22.0.0").unwrap();
        assert_eq!(prog, node.join("node.exe"), "{tool} runs through node.exe");
        assert_eq!(
            args,
            vec![
                node.join("node_modules")
                    .join("npm")
                    .join("bin")
                    .join(script)
                    .into_os_string()
            ]
        );
    }

    let (prog, args) = paths::launch_command(Tool::Bun, "1.2.0").unwrap();
    assert_eq!(
        prog,
        t.path()
            .join("versions")
            .join("bun")
            .join("1.2.0")
            .join("bun.exe")
    );
    assert!(args.is_empty());
    let (prog, args) = paths::launch_command(Tool::Pnpm, "10.0.0").unwrap();
    assert!(prog.ends_with("pnpm.cmd") && args.is_empty());
    let (prog, _) = paths::launch_command(Tool::Dotnet, "8.0.100").unwrap();
    assert!(prog.ends_with("dotnet.exe"));

    // The pure variant works on any directory, including unicode ones.
    let dir = PathBuf::from("D:\\J\u{e9}\\node");
    let (prog, _) = paths::launch_command_in(&dir, Tool::Node);
    assert_eq!(prog, dir.join("node.exe"));
}

// --- installed_versions --------------------------------------------------------------------

#[test]
fn installed_versions_missing_dir_is_empty() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(&t.path().join("never-created"));
    for tool in Tool::ALL {
        assert!(paths::installed_versions(tool).unwrap().is_empty());
    }
}

#[test]
fn installed_versions_lists_directories_only_including_unicode_names() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let node = t.path().join("versions").join("node");
    for d in ["22.11.0", "20.9.0", "v18 weird", "\u{65e5}\u{672c}-1.0.0"] {
        fs::create_dir_all(node.join(d)).unwrap();
    }
    fs::write(node.join("stray-file.txt"), "x").unwrap();
    fs::write(node.join("21.0.0"), "a file named like a version").unwrap();

    let mut got = paths::installed_versions(Tool::Node).unwrap();
    got.sort();
    let mut want: Vec<String> = ["22.11.0", "20.9.0", "v18 weird", "\u{65e5}\u{672c}-1.0.0"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    want.sort();
    assert_eq!(got, want);

    // npm/npx share the node directory; other tools have their own (empty) one.
    let mut via_npm = paths::installed_versions(Tool::Npm).unwrap();
    via_npm.sort();
    assert_eq!(via_npm, want);
    assert!(paths::installed_versions(Tool::Bun).unwrap().is_empty());
}

#[test]
fn installed_versions_follows_junctions_but_skips_dangling_ones() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let node = t.path().join("versions").join("node");
    fs::create_dir_all(&node).unwrap();
    let real = t.path().join("elsewhere");
    fs::create_dir(&real).unwrap();

    create_junction(&node.join("22.0.0"), &real).unwrap();
    create_junction(&node.join("dangling"), &t.path().join("not-there")).unwrap();
    fs::create_dir(node.join("20.0.0")).unwrap();

    let mut got = paths::installed_versions(Tool::Node).unwrap();
    got.sort();
    assert_eq!(
        got,
        ["20.0.0", "22.0.0"],
        "dangling junction is not an installed version"
    );

    remove_junction(&node.join("22.0.0")).unwrap();
    remove_junction(&node.join("dangling")).unwrap();
    assert!(real.is_dir());
}

#[test]
fn installed_versions_io_error_when_the_tool_dir_is_a_file() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let versions = t.path().join("versions");
    fs::create_dir(&versions).unwrap();
    fs::write(versions.join("node"), "not a directory").unwrap();
    match paths::installed_versions(Tool::Node) {
        Err(Error::Io { path, .. }) => assert_eq!(path, versions.join("node")),
        other => panic!("expected Io error, got {other:?}"),
    }
}

// --- resolve() with the real environment ---------------------------------------------------

#[test]
fn resolve_uses_the_process_environment_and_the_rigg_home_config() {
    let t = TempDir::new().unwrap();
    let e = env_with_home(t.path());
    let project = t.path().join("project");
    fs::create_dir(&project).unwrap();

    // Nothing set: no env, no project file for bun, no config.
    assert!(resolve::resolve(Tool::Bun, &project).unwrap().is_none());

    // Global default from <RIGG_HOME>\config.toml.
    rigg_core::config::set_default(&paths::config_file().unwrap(), Tool::Bun, "1.1.0").unwrap();
    let r = resolve::resolve(Tool::Bun, &project).unwrap().unwrap();
    assert_eq!(r.spec, "1.1.0");
    assert_eq!(
        r.source,
        Source::Global {
            path: t.path().join("config.toml")
        }
    );

    // Environment variable beats it.
    e.set("RIGG_BUN_VERSION", "v1.2.3");
    let r = resolve::resolve(Tool::Bun, &project).unwrap().unwrap();
    assert_eq!(r.spec, "1.2.3");
    assert_eq!(
        r.source,
        Source::Env {
            var: "RIGG_BUN_VERSION".into()
        }
    );
}

#[test]
fn resolve_reports_a_broken_global_config() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    fs::write(t.path().join("config.toml"), "this = = broken").unwrap();
    let project = t.path().join("p");
    fs::create_dir(&project).unwrap();
    assert!(matches!(
        resolve::resolve(Tool::Bun, &project),
        Err(Error::Config { .. })
    ));
}

#[test]
fn resolve_picks_up_a_node_pin_written_by_use() {
    let t = TempDir::new().unwrap();
    let e = env_with_home(t.path());
    let project = t.path().join("proj");
    fs::create_dir(&project).unwrap();
    rigg_core::config::write_node_pin(&project, "lts/*").unwrap();
    let r = resolve::resolve(Tool::Node, &project).unwrap().unwrap();
    assert_eq!(r.spec, "lts/*");
    match r.source {
        Source::File { kind, path } => {
            assert_eq!(kind, FileKind::NodeVersion);
            assert_eq!(path, project.join(".node-version"));
        }
        other => panic!("{other:?}"),
    }
    // An env var overrides the pin.
    e.set("RIGG_NODE_VERSION", "18");
    let r = resolve::resolve(Tool::Npm, &project).unwrap().unwrap();
    assert_eq!(r.spec, "18");
    assert!(matches!(r.source, Source::Env { .. }));
}

// --- cached release index ------------------------------------------------------------------

fn index_json(entries: &[(&str, Option<&str>)]) -> String {
    let items: Vec<String> = entries
        .iter()
        .map(|(v, lts)| {
            let lts = match lts {
                Some(n) => format!("\"{n}\""),
                None => "false".into(),
            };
            format!(
                r#"{{"version":"v{v}","date":"2025-01-01","files":["win-x64-zip"],"lts":{lts},"security":false}}"#
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn cache(t: &TempDir) -> PathBuf {
    let c = t.path().join("cache");
    fs::create_dir_all(&c).unwrap();
    c
}

fn versions(idx: &[NodeRelease]) -> Vec<&str> {
    idx.iter().map(|r| r.bare_version()).collect()
}

#[test]
fn cached_index_is_none_without_a_cache() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    assert!(resolve::load_cached_index().is_none());
    fs::create_dir_all(t.path().join("cache")).unwrap();
    assert!(resolve::load_cached_index().is_none());
}

#[test]
fn cached_index_prefers_index_json_then_node_index_json() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let c = cache(&t);
    fs::write(
        c.join("node-index.json"),
        index_json(&[("20.0.0", Some("Iron"))]),
    )
    .unwrap();
    assert_eq!(versions(&resolve::load_cached_index().unwrap()), ["20.0.0"]);
    fs::write(c.join("index.json"), index_json(&[("22.0.0", Some("Jod"))])).unwrap();
    assert_eq!(versions(&resolve::load_cached_index().unwrap()), ["22.0.0"]);
}

#[test]
fn cached_index_skips_a_corrupt_file_and_uses_the_next() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let c = cache(&t);
    fs::write(c.join("index.json"), "{ truncated").unwrap();
    assert!(resolve::load_cached_index().is_none());
    fs::write(c.join("node-index.json"), index_json(&[("20.0.0", None)])).unwrap();
    assert_eq!(versions(&resolve::load_cached_index().unwrap()), ["20.0.0"]);
    fs::write(c.join("index.json"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(versions(&resolve::load_cached_index().unwrap()), ["20.0.0"]);
}

#[test]
fn cached_index_that_is_a_directory_is_ignored() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let c = cache(&t);
    fs::create_dir(c.join("index.json")).unwrap();
    assert!(resolve::load_cached_index().is_none());
}

#[test]
fn match_installed_cached_uses_numbers_without_touching_the_cache() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let c = cache(&t);
    // A corrupt cache would be ignored anyway, but a numeric match must not even look.
    fs::write(c.join("index.json"), "garbage").unwrap();
    let have = vec![
        "22.1.0".to_string(),
        "22.10.0".to_string(),
        "20.0.0".to_string(),
    ];
    assert_eq!(
        resolve::match_installed_cached("22", &have).as_deref(),
        Some("22.10.0")
    );
    assert_eq!(
        resolve::match_installed_cached("v20.0.0", &have).as_deref(),
        Some("20.0.0")
    );
    // A range is matched numerically too (B1); garbage is nothing. No index needed either way.
    assert_eq!(
        resolve::match_installed_cached("^22", &have).as_deref(),
        Some("22.10.0")
    );
    assert_eq!(resolve::match_installed_cached("banana", &have), None);
}

#[test]
fn match_installed_cached_resolves_lts_aliases_with_the_cached_index() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let c = cache(&t);
    fs::write(
        c.join("index.json"),
        index_json(&[
            ("25.0.0", None),
            ("24.1.0", Some("Krypton")),
            ("22.5.0", Some("Jod")),
            ("20.1.0", Some("Iron")),
        ]),
    )
    .unwrap();
    let have = vec![
        "25.0.0".to_string(),
        "22.5.0".to_string(),
        "20.1.0".to_string(),
    ];
    let m = |s: &str| resolve::match_installed_cached(s, &have);
    assert_eq!(
        m("lts/*").as_deref(),
        Some("22.5.0"),
        "25 is not LTS, 24 is not installed"
    );
    assert_eq!(m("lts/iron").as_deref(), Some("20.1.0"));
    assert_eq!(m("latest").as_deref(), Some("25.0.0"));
    assert_eq!(m("lts/krypton"), None);
}

#[test]
fn match_installed_cached_without_a_cache_falls_back_to_the_newest_installed() {
    let t = TempDir::new().unwrap();
    let _e = env_with_home(t.path());
    let have = vec![
        "9.0.0".to_string(),
        "22.5.0".to_string(),
        "20.1.0".to_string(),
    ];
    for alias in ["lts/*", "lts", "latest", "current", "node"] {
        assert_eq!(
            resolve::match_installed_cached(alias, &have).as_deref(),
            Some("22.5.0"),
            "{alias}"
        );
    }
    assert_eq!(resolve::match_installed_cached("lts/iron", &have), None);
    assert_eq!(resolve::match_installed_cached("lts/*", &[]), None);
}

// --- a realistic flow across modules ---------------------------------------------------------

#[test]
fn global_default_to_installed_version_flow() {
    let t = TempDir::new().unwrap();
    let e = env_with_home(t.path());
    let node = t.path().join("versions").join("node");
    for v in ["20.9.0", "22.2.0", "22.11.0"] {
        fs::create_dir_all(node.join(v)).unwrap();
    }
    let cfg = paths::config_file().unwrap();
    rigg_core::config::set_default(&cfg, Tool::Node, "22").unwrap();

    let project = t.path().join("work");
    fs::create_dir(&project).unwrap();
    let spec_of = |dir: &Path| resolve::resolve(Tool::Node, dir).unwrap().map(|r| r.spec);

    // A project pin (if any ancestor has one the global default is shadowed, so pin explicitly).
    rigg_core::config::write_node_pin(&project, "v20").unwrap();
    let spec = spec_of(&project).unwrap();
    assert_eq!(spec, "20");
    let have = paths::installed_versions(Tool::Node).unwrap();
    assert_eq!(
        resolve::match_installed(&spec, &have).as_deref(),
        Some("20.9.0")
    );

    // Env override wins and resolves to the highest 22.x.
    e.set("RIGG_NODE_VERSION", "22");
    let spec = spec_of(&project).unwrap();
    assert_eq!(
        resolve::match_installed(&spec, &have).as_deref(),
        Some("22.11.0")
    );
    assert_eq!(
        paths::tool_exe(Tool::Node, "22.11.0").unwrap(),
        node.join("22.11.0").join("node.exe")
    );
}
