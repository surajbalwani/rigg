//! `rigg doctor` and the app's Doctor page (`docs/api/setup.md`): read-only health checks.
//!
//! Inputs are injected through [`SetupEnv`] (PATH store, home, file checks, environment), so
//! tests never read the real registry or process environment.

use crate::detect::{self, SourceContext};
use crate::setup::{self, SetupEnv, Shadow, ShadowScope};
use crate::shims::{self, ShimAction};
use crate::{Tool, config, install, ops, paths, platform, resolve};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckStatus::Ok => "ok",
            CheckStatus::Warn => "warn",
            CheckStatus::Fail => "fail",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorCheck {
    /// Stable id: `shims`, `path`, `shadowing`, `default`, `config`, `project`.
    pub id: String,
    /// `"node"` for Node checks, `None` for rigg-wide ones.
    pub toolchain: Option<String>,
    pub status: CheckStatus,
    pub message: String,
    /// A pasteable command or a UI action sentence.
    pub fix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    /// True when any check failed (the CLI exits non-zero).
    pub fn failed(&self) -> bool {
        self.checks.iter().any(|c| c.status == CheckStatus::Fail)
    }
}

const OK: CheckStatus = CheckStatus::Ok;

fn check(
    id: &str,
    toolchain: Option<&str>,
    status: CheckStatus,
    message: impl Into<String>,
    fix: Option<&str>,
) -> DoctorCheck {
    DoctorCheck {
        id: id.to_string(),
        toolchain: toolchain.map(str::to_string),
        status,
        message: message.into(),
        fix: fix.map(str::to_string),
    }
}

fn under(path: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let (p, d) = (norm(path), norm(dir));
    let d = d.trim_end_matches('\\');
    p.starts_with(d) && p[d.len()..].starts_with('\\')
}

fn check_shims(env: &SetupEnv<'_>) -> DoctorCheck {
    use CheckStatus::{Fail, Warn};
    let dir = env.shims_dir();
    if !shims::wanted(env.home) {
        let there = shims::SHIM_TOOLS
            .iter()
            .any(|t| dir.join(shims::shim_file_name(t)).is_file());
        return if there {
            check(
                "shims",
                None,
                Warn,
                "rigg has no Node.js, but its node files are still there",
                Some("Run: rigg setup"),
            )
        } else {
            check(
                "shims",
                None,
                OK,
                "rigg has no Node.js yet, so it leaves `node` alone",
                None,
            )
        };
    }
    if !dir.is_dir() {
        return check(
            "shims",
            None,
            Fail,
            format!("rigg's folder {} does not exist", dir.display()),
            Some("Run: rigg setup"),
        );
    }
    let missing: Vec<String> = shims::SHIM_TOOLS
        .iter()
        .map(|t| shims::shim_file_name(t))
        .filter(|n| !dir.join(n).is_file())
        .collect();
    if !missing.is_empty() {
        return check(
            "shims",
            None,
            Fail,
            format!("some of rigg's files are missing: {}", missing.join(", ")),
            Some("Run: rigg setup"),
        );
    }
    match env.shim_source.map(|src| shims::plan(src, &dir)) {
        Some(Ok(plan)) if plan.iter().any(|(_, a)| *a != ShimAction::UpToDate) => check(
            "shims",
            None,
            Warn,
            "some of rigg's files are out of date",
            Some("Run: rigg setup"),
        ),
        Some(Ok(_)) => check("shims", None, OK, "rigg's files are up to date", None),
        _ => check(
            "shims",
            None,
            OK,
            "rigg's files are there (could not check whether they are up to date: rigg-shim.exe is missing)",
            None,
        ),
    }
}

fn check_path(env: &SetupEnv<'_>) -> DoctorCheck {
    use CheckStatus::{Fail, Warn};
    let dir = env.shims_dir();
    let dir_str = dir.to_string_lossy();
    let in_process = platform::path_contains(env.process_path, &dir_str);
    match env.store.read_user() {
        Err(e) => check(
            "path",
            None,
            Warn,
            format!("could not read the user PATH: {e}"),
            None,
        ),
        Ok(user) => {
            let in_user = user.is_some_and(|p| platform::path_contains(&p, &dir_str));
            if !in_user {
                check(
                    "path",
                    None,
                    Fail,
                    "rigg isn't on your PATH",
                    Some("Run: rigg setup"),
                )
            } else if !in_process {
                check(
                    "path",
                    None,
                    Warn,
                    "rigg is on your PATH, but not in this terminal yet",
                    Some("Open a new terminal"),
                )
            } else {
                check("path", None, OK, "rigg is on your PATH", None)
            }
        }
    }
}

fn source_label(hit: &Path, ctx: &SourceContext<'_>) -> String {
    serde_json::to_value(detect::classify(&hit.to_string_lossy(), ctx))
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "other".into())
}

fn check_shadowing(env: &SetupEnv<'_>) -> Vec<DoctorCheck> {
    use CheckStatus::Warn;
    let dir = env.shims_dir();
    let path = env.process_path;
    let dir_str = dir.to_string_lossy();
    let on_path = platform::path_contains(path, &dir_str);
    let pathext = (env.env)("PATHEXT").unwrap_or_else(|| detect::DEFAULT_PATHEXT.to_string());
    let hits = detect::find_all("node", path, &pathext, env.exists);
    let home_str = env.home.to_string_lossy();
    let get = |k: &str| (env.env)(k).filter(|v| !v.is_empty());
    let (nvm_home, nvm_symlink, pnpm_home) =
        (get("NVM_HOME"), get("NVM_SYMLINK"), get("PNPM_HOME"));
    let ctx = SourceContext {
        npm_prefix: None,
        nvm_home: nvm_home.as_deref(),
        nvm_symlink: nvm_symlink.as_deref(),
        pnpm_home: pnpm_home.as_deref(),
        rigg_home: Some(&home_str),
    };
    // A rigg-managed directory (e.g. from `rigg env`) is not a competitor.
    let managed = |hit: &Path| under(hit, env.home);
    let n = Some("node");

    // Which node.exe directories would still win in a new terminal after setup (same data as
    // the Set up screen). Where setup would put the shims is the front of the user PATH, unless
    // they are already on it.
    let user = env.store.read_user().ok().flatten().unwrap_or_default();
    let user_after = if platform::path_contains(&user, &dir_str) {
        user
    } else {
        platform::prepend_path_entry(&user, &dir_str)
    };
    let shadows = setup::shadows_for(env, &user_after);
    let persistent = |hit: &Path| {
        let parent = hit.parent().unwrap_or(Path::new("")).to_string_lossy();
        shadows
            .iter()
            .find(|s| platform::path_entries_equal(&s.dir, &parent))
    };
    let persistent_message = |hit: &Path, s: &Shadow| {
        let why = match s.scope {
            ShadowScope::Machine => format!(
                "{} is on the system PATH, which Windows searches before the user PATH",
                s.dir
            ),
            ShadowScope::User => {
                format!("{} comes before rigg on the user PATH", s.dir)
            }
        };
        format!(
            "{} runs instead of rigg, even after setup: {why} (source: {})",
            hit.display(),
            source_label(hit, &ctx)
        )
    };

    let mut out = Vec::new();
    if !on_path {
        // The shims are not reachable from this terminal, so the first node.exe on PATH is
        // what runs here. List them all and say which one wins.
        let mut rivals = hits.iter().filter(|h| !managed(h));
        let Some(first) = rivals.next() else {
            return vec![check(
                "shadowing",
                n,
                OK,
                "no node.exe on this terminal's PATH (rigg isn't on it either)",
                None,
            )];
        };
        out.push(match persistent(first) {
            Some(s) => check(
                "shadowing",
                n,
                Warn,
                persistent_message(first, s),
                Some(&s.fix),
            ),
            None => check(
                "shadowing",
                n,
                Warn,
                format!(
                    "{} would run instead of rigg: rigg isn't on this terminal's PATH (source: {})",
                    first.display(),
                    source_label(first, &ctx)
                ),
                Some("Run: rigg setup, then open a new terminal"),
            ),
        });
        for hit in rivals {
            out.push(check(
                "shadowing",
                n,
                OK,
                format!(
                    "{} is also on PATH but would not win (source: {})",
                    hit.display(),
                    source_label(hit, &ctx)
                ),
                None,
            ));
        }
        return out;
    }

    for hit in &hits {
        let parent = hit.parent().unwrap_or(Path::new(""));
        if platform::path_entries_equal(&parent.to_string_lossy(), &dir_str) {
            break;
        }
        if managed(hit) {
            continue;
        }
        out.push(match persistent(hit) {
            Some(s) => check(
                "shadowing",
                n,
                Warn,
                persistent_message(hit, s),
                Some(&s.fix),
            ),
            None => check(
                "shadowing",
                n,
                Warn,
                format!(
                    "Windows finds {} before rigg (source: {})",
                    hit.display(),
                    source_label(hit, &ctx)
                ),
                Some("Move rigg's folder before it on PATH, or uninstall that Node"),
            ),
        });
    }
    if out.is_empty() {
        out.push(check(
            "shadowing",
            n,
            OK,
            "no other node.exe comes before rigg",
            None,
        ));
    }
    out
}

fn check_default(env: &SetupEnv<'_>) -> DoctorCheck {
    use CheckStatus::{Fail, Warn};
    let installed = ops::installed_sorted(env.home).unwrap_or_default();
    let n = Some("node");
    match ops::global_default(env.home, &installed) {
        Err(_) => check(
            "default",
            n,
            Warn,
            "could not read the global default (see the config check)",
            None,
        ),
        Ok(None) => check(
            "default",
            n,
            Warn,
            "no global default is set",
            Some("Run: rigg install   (or: rigg default node <version>)"),
        ),
        Ok(Some((_, Some(v)))) => check(
            "default",
            n,
            OK,
            format!("global default is node v{v}"),
            None,
        ),
        Ok(Some((spec, None))) => check(
            "default",
            n,
            Fail,
            format!("the global default node {spec} is not installed"),
            Some("Run: rigg install node <version>, then rigg default node <version>"),
        ),
    }
}

fn check_config(env: &SetupEnv<'_>) -> DoctorCheck {
    use CheckStatus::Fail;
    let path = env.home.join("config.toml");
    match config::read_table(&path) {
        Ok(_) if path.is_file() => check("config", None, OK, "config.toml is valid", None),
        Ok(_) => check("config", None, OK, "no config.toml (using defaults)", None),
        Err(e) => check(
            "config",
            None,
            Fail,
            e.to_string(),
            Some("Fix the syntax or delete the file"),
        ),
    }
}

/// The source for use inside parentheses: `from .nvmrc in C:\code\api`, `global default,
/// C:\...\config.toml` (no nested parentheses).
fn describe_source(source: &resolve::Source) -> String {
    match source {
        resolve::Source::Global { path } => format!("global default, {}", path.display()),
        other => other.describe(),
    }
}

fn check_project(env: &SetupEnv<'_>, cwd: &Path) -> DoctorCheck {
    use CheckStatus::Warn;
    let n = Some("node");
    let cfg = env.home.join("config.toml");
    let resolved = resolve::resolve_with(Tool::Node, cwd, env.env, Some(&cfg));
    let resolved = match resolved {
        Err(e) => {
            return if config::read_table(&cfg).is_err() {
                // The config check reports the details once.
                check(
                    "project",
                    n,
                    Warn,
                    "could not resolve the version for this directory (see the config check)",
                    None,
                )
            } else {
                check("project", n, Warn, e.to_string(), None)
            };
        }
        Ok(r) => r,
    };
    let Some(r) = resolved else {
        return check(
            "project",
            n,
            OK,
            "no Node version is pinned for this directory",
            None,
        );
    };
    let installed = paths::installed_versions_in(env.home, Tool::Node).unwrap_or_default();
    match ops::match_installed(env.home, &r.spec, &installed) {
        Some(v) => check(
            "project",
            n,
            OK,
            format!("node v{v} ({}) is installed", describe_source(&r.source)),
            None,
        ),
        None => {
            let fix = format!("Run: {}", install::install_hint("node", &r.spec, true));
            check(
                "project",
                n,
                Warn,
                format!(
                    "node {} ({}) is not installed",
                    r.spec,
                    describe_source(&r.source)
                ),
                Some(&fix),
            )
        }
    }
}

/// Run every check. `cwd` is the directory the project check resolves a pin for.
pub fn run(env: &SetupEnv<'_>, cwd: &Path) -> DoctorReport {
    let mut checks = vec![check_shims(env), check_path(env)];
    checks.extend(check_shadowing(env));
    checks.push(check_default(env));
    checks.push(check_config(env));
    checks.push(check_project(env, cwd));
    DoctorReport { checks }
}

/// [`run`] against the real machine and the current directory.
pub fn real_run() -> crate::Result<DoctorReport> {
    let cwd = std::env::current_dir().unwrap_or_default();
    crate::setup::with_real_env(|env| run(env, &cwd)).map_err(|e| crate::Error::Detect(e.message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::MemoryPathStore;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    struct Rig {
        _t: tempfile::TempDir,
        home: PathBuf,
        work: PathBuf,
        src: PathBuf,
        store: MemoryPathStore,
        files: HashSet<PathBuf>,
        env: HashMap<String, String>,
        process_path: String,
    }

    impl Rig {
        fn new() -> Rig {
            let t = tempfile::tempdir().unwrap();
            let home = t.path().join("home");
            let work = t.path().join("work");
            std::fs::create_dir_all(home.join("versions").join("node").join("22.0.0")).unwrap();
            std::fs::create_dir_all(&work).unwrap();
            let src = t.path().join(shims::SHIM_SOURCE_NAME);
            std::fs::write(&src, b"shim").unwrap();
            Rig {
                _t: t,
                home,
                work,
                src,
                store: MemoryPathStore::new(None, None),
                files: HashSet::new(),
                env: HashMap::new(),
                process_path: String::new(),
            }
        }
        fn shims(&self) -> PathBuf {
            self.home.join("bin")
        }
        fn node_in(&mut self, dir: &str) {
            self.files.insert(Path::new(dir).join("node.exe"));
        }
        fn install_shims(&self) {
            shims::install(&self.src, &self.shims()).unwrap();
        }
        fn on_user_path(&self) {
            self.store.set_user(&self.shims().to_string_lossy());
        }
        fn run_with(&self, src: bool) -> DoctorReport {
            let exists = |p: &Path| self.files.contains(p);
            let env_fn = |k: &str| self.env.get(k).cloned();
            let env = SetupEnv {
                store: &self.store,
                home: &self.home,
                shim_source: src.then_some(self.src.as_path()),
                exists: &exists,
                process_path: &self.process_path,
                env: &env_fn,
            };
            run(&env, &self.work)
        }
        fn run(&self) -> DoctorReport {
            self.run_with(true)
        }
    }

    fn get<'a>(r: &'a DoctorReport, id: &str) -> Vec<&'a DoctorCheck> {
        r.checks.iter().filter(|c| c.id == id).collect()
    }

    fn one<'a>(r: &'a DoctorReport, id: &str) -> &'a DoctorCheck {
        let v = get(r, id);
        assert_eq!(v.len(), 1, "{id}: {v:?}");
        v[0]
    }

    #[test]
    fn ids_order_and_toolchains() {
        let r = Rig::new().run();
        let ids: Vec<&str> = r.checks.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            ["shims", "path", "shadowing", "default", "config", "project"]
        );
        let tcs: Vec<Option<&str>> = r.checks.iter().map(|c| c.toolchain.as_deref()).collect();
        assert_eq!(
            tcs,
            [None, None, Some("node"), Some("node"), None, Some("node")]
        );
    }

    #[test]
    fn json_shape_has_toolchain_and_lowercase_status() {
        let v = serde_json::to_value(Rig::new().run()).unwrap();
        let c = &v["checks"][0];
        for k in ["id", "toolchain", "status", "message", "fix"] {
            assert!(c.get(k).is_some(), "{k}");
        }
        assert_eq!(c["toolchain"], serde_json::Value::Null);
        assert_eq!(c["status"], "fail");
        assert_eq!(v["checks"][2]["toolchain"], "node");
        assert_eq!(CheckStatus::Warn.as_str(), "warn");
    }

    // ------------------------------------------------------------------ shims

    #[test]
    fn without_a_node_version_there_is_nothing_to_miss() {
        let r = Rig::new();
        std::fs::remove_dir_all(r.home.join("versions")).unwrap();
        let rep = r.run();
        let c = one(&rep, "shims");
        assert_eq!(c.status, CheckStatus::Ok, "{}", c.message);
        assert_eq!(
            c.message,
            "rigg has no Node.js yet, so it leaves `node` alone"
        );
        assert!(c.fix.is_none());
        r.install_shims();
        let rep = r.run();
        let c = one(&rep, "shims");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("no Node.js"), "{}", c.message);
        assert_eq!(c.fix.as_deref(), Some("Run: rigg setup"));
    }

    #[test]
    fn shims_check_covers_missing_dir_files_outdated_ok_and_uncomparable() {
        let r = Rig::new();
        let c = r.run();
        let c = one(&c, "shims");
        assert_eq!(c.status, CheckStatus::Fail);
        assert!(c.message.contains("does not exist"));
        assert_eq!(c.fix.as_deref(), Some("Run: rigg setup"));

        std::fs::create_dir_all(r.shims()).unwrap();
        let c = r.run();
        let c = one(&c, "shims");
        assert_eq!(c.status, CheckStatus::Fail);
        assert_eq!(
            c.message,
            "some of rigg's files are missing: node.exe, npm.exe, npx.exe"
        );

        r.install_shims();
        let rep = r.run();
        let c = one(&rep, "shims");
        assert_eq!(c.status, CheckStatus::Ok);
        assert_eq!(c.message, "rigg's files are up to date");
        assert!(c.fix.is_none());

        std::fs::write(&r.src, b"a different, longer shim").unwrap();
        let rep = r.run();
        let c = one(&rep, "shims");
        assert_eq!(c.status, CheckStatus::Warn);
        assert_eq!(c.message, "some of rigg's files are out of date");

        let rep = r.run_with(false);
        let c = one(&rep, "shims");
        assert_eq!(c.status, CheckStatus::Ok);
        assert!(c.message.contains("could not check"), "{}", c.message);
    }

    // ------------------------------------------------------------------ path

    #[test]
    fn path_check_fail_warn_ok_and_unreadable() {
        let mut r = Rig::new();
        let rep = r.run();
        let c = one(&rep, "path");
        assert_eq!(c.status, CheckStatus::Fail);
        assert_eq!(c.message, "rigg isn't on your PATH");

        r.on_user_path();
        let rep = r.run();
        let c = one(&rep, "path");
        assert_eq!(c.status, CheckStatus::Warn);
        assert_eq!(c.fix.as_deref(), Some("Open a new terminal"));

        r.process_path = r.shims().to_string_lossy().into_owned();
        let rep = r.run();
        let c = one(&rep, "path");
        assert_eq!(c.status, CheckStatus::Ok);
        assert!(c.fix.is_none());

        r.store.fail_read_user();
        let rep = r.run();
        let c = one(&rep, "path");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(
            c.message.starts_with("could not read the user PATH"),
            "{}",
            c.message
        );
    }

    // ------------------------------------------------------------------ shadowing

    #[test]
    fn shadowing_when_the_shims_are_not_on_this_terminals_path() {
        let mut r = Rig::new();
        // Nothing at all.
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Ok);
        assert!(c.message.starts_with("no node.exe on this terminal's PATH"));

        r.node_in(r"C:\Program Files\nodejs");
        r.node_in(r"C:\Other");
        r.process_path = r"C:\Program Files\nodejs;C:\Other".into();
        let rep = r.run();
        let v = get(&rep, "shadowing");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].status, CheckStatus::Warn);
        assert!(v[0].message.contains("would run instead of rigg"));
        assert!(
            v[0].message.contains("source: node-installer"),
            "{}",
            v[0].message
        );
        assert_eq!(v[1].status, CheckStatus::Ok);
        assert!(v[1].message.contains("would not win"));
        assert!(v.iter().all(|c| c.toolchain.as_deref() == Some("node")));
    }

    #[test]
    fn rigg_managed_node_is_not_a_competitor() {
        let mut r = Rig::new();
        let managed = r.home.join("versions").join("node").join("22.1.0");
        r.node_in(&managed.to_string_lossy());
        r.process_path = managed.to_string_lossy().into_owned();
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Ok);
        assert!(c.message.starts_with("no node.exe on this terminal's PATH"));

        // On the PATH with the shims: managed node before them is fine too.
        r.process_path = format!("{};{}", managed.display(), r.shims().display());
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.message, "no other node.exe comes before rigg");
    }

    #[test]
    fn shadowing_when_the_shims_are_on_the_path() {
        let mut r = Rig::new();
        r.node_in(r"C:\Program Files\nodejs");
        r.node_in(&r.shims().to_string_lossy());
        r.node_in(r"C:\After");
        r.process_path = format!(r"C:\Program Files\nodejs;{};C:\After", r.shims().display());
        let rep = r.run();
        let v = get(&rep, "shadowing");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].status, CheckStatus::Warn);
        assert!(
            v[0].message
                .starts_with(r"Windows finds C:\Program Files\nodejs\node.exe before rigg"),
            "{}",
            v[0].message
        );
        assert!(
            v[0].fix
                .as_deref()
                .unwrap()
                .starts_with("Move rigg's folder")
        );

        r.process_path = format!(r"{};C:\After", r.shims().display());
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Ok);
    }

    // S1: the doctor must agree with the Set up screen about what setup can fix.

    const SETUP_FIX: &str = "Run: rigg setup, then open a new terminal";

    #[test]
    fn s1_machine_path_node_wins_even_after_setup() {
        let mut r = Rig::new();
        let nodejs = r"C:\Program Files\nodejs";
        r.node_in(nodejs);
        r.store = MemoryPathStore::new(None, Some(nodejs));
        r.process_path = nodejs.into();
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("even after setup"), "{}", c.message);
        assert!(c.message.contains("system PATH"), "{}", c.message);
        let fix = c.fix.as_deref().unwrap();
        assert!(fix.contains("from the system PATH (needs admin)"), "{fix}");
        assert!(!fix.contains("rigg setup"), "{fix}");
    }

    #[test]
    fn s1_user_path_node_is_fixed_by_setup() {
        let mut r = Rig::new();
        let dir = r"C:\Users\u\bin";
        r.node_in(dir);
        r.store = MemoryPathStore::new(Some(dir), Some(r"C:\Windows"));
        r.process_path = dir.into();
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("would run instead of rigg"));
        assert_eq!(c.fix.as_deref(), Some(SETUP_FIX));
    }

    #[test]
    fn s1_machine_path_node_before_shims_uses_the_shadow_fix() {
        let mut r = Rig::new();
        let nodejs = r"C:\Program Files\nodejs";
        r.node_in(nodejs);
        r.store = MemoryPathStore::new(Some(&r.shims().to_string_lossy()), Some(nodejs));
        r.process_path = format!("{nodejs};{}", r.shims().display());
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("system PATH"), "{}", c.message);
        let fix = c.fix.as_deref().unwrap();
        assert!(fix.contains("from the system PATH (needs admin)"), "{fix}");
        assert!(!fix.starts_with("Move rigg's folder"), "{fix}");
    }

    #[test]
    fn s1_user_scope_shadow_uses_user_path_wording() {
        let mut r = Rig::new();
        let dir = r"C:\UserNode";
        r.node_in(dir);
        let user = format!("{dir};{}", r.shims().display());
        r.store = MemoryPathStore::new(Some(&user), Some(r"C:\Windows"));
        r.process_path = user.clone();
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("even after setup"), "{}", c.message);
        assert!(c.message.contains("user PATH"), "{}", c.message);
        let fix = c.fix.as_deref().unwrap();
        assert!(fix.contains("from the user PATH"), "{fix}");
        assert!(!fix.contains("rigg setup"), "{fix}");
        assert!(!fix.starts_with("Move rigg's folder"), "{fix}");
    }

    #[test]
    fn s1_rigg_managed_node_on_the_machine_path_never_counts() {
        let mut r = Rig::new();
        let managed = r.home.join("versions").join("node").join("22.1.0");
        let m = managed.to_string_lossy().into_owned();
        r.node_in(&m);
        r.store = MemoryPathStore::new(None, Some(&m));
        r.process_path = m.clone();
        let rep = r.run();
        assert_eq!(one(&rep, "shadowing").status, CheckStatus::Ok);

        r.process_path = format!("{m};{}", r.shims().display());
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.message, "no other node.exe comes before rigg");
    }

    #[test]
    fn shadowing_uses_pathext_and_nvm_env() {
        let mut r = Rig::new();
        r.files.insert(PathBuf::from(r"C:\nvmlink\node.cmd"));
        r.process_path = r"C:\nvmlink".into();
        r.env.insert("PATHEXT".into(), ".CMD".into());
        r.env.insert("NVM_SYMLINK".into(), r"C:\nvmlink".into());
        let rep = r.run();
        let c = one(&rep, "shadowing");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("source: nvm-windows"), "{}", c.message);
    }

    // ------------------------------------------------------------------ default / config / project

    fn install_fake_node(r: &Rig, v: &str) {
        std::fs::create_dir_all(r.home.join("versions").join("node").join(v)).unwrap();
    }

    #[test]
    fn default_check_all_branches() {
        let r = Rig::new();
        let rep = r.run();
        let c = one(&rep, "default");
        assert_eq!(c.status, CheckStatus::Warn);
        assert_eq!(c.message, "no global default is set");
        assert!(c.fix.as_deref().unwrap().contains("rigg install"));

        std::fs::write(
            r.home.join("config.toml"),
            "[defaults]\nnode = \"22.1.0\"\n",
        )
        .unwrap();
        let rep = r.run();
        let c = one(&rep, "default");
        assert_eq!(c.status, CheckStatus::Fail);
        assert_eq!(c.message, "the global default node 22.1.0 is not installed");

        install_fake_node(&r, "22.1.0");
        let rep = r.run();
        let c = one(&rep, "default");
        assert_eq!(c.status, CheckStatus::Ok);
        assert_eq!(c.message, "global default is node v22.1.0");
        assert!(c.fix.is_none());

        std::fs::write(r.home.join("config.toml"), "not [valid").unwrap();
        let rep = r.run();
        let c = one(&rep, "default");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("see the config check"));
    }

    #[test]
    fn config_check_all_branches() {
        let r = Rig::new();
        let rep = r.run();
        let c = one(&rep, "config");
        assert_eq!(c.status, CheckStatus::Ok);
        assert_eq!(c.message, "no config.toml (using defaults)");

        std::fs::write(r.home.join("config.toml"), "[defaults]\n").unwrap();
        let rep = r.run();
        assert_eq!(one(&rep, "config").message, "config.toml is valid");

        std::fs::write(r.home.join("config.toml"), "not [valid").unwrap();
        let rep = r.run();
        let c = one(&rep, "config");
        assert_eq!(c.status, CheckStatus::Fail);
        assert_eq!(c.fix.as_deref(), Some("Fix the syntax or delete the file"));
        assert!(rep.failed());
    }

    #[test]
    fn project_check_all_branches() {
        let mut r = Rig::new();
        let rep = r.run();
        let c = one(&rep, "project");
        assert_eq!(c.status, CheckStatus::Ok);
        assert_eq!(c.message, "no Node version is pinned for this directory");

        std::fs::write(r.work.join(".nvmrc"), "20.1.0\n").unwrap();
        let rep = r.run();
        let c = one(&rep, "project");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(
            c.message.starts_with("node 20.1.0 (from .nvmrc in "),
            "{}",
            c.message
        );
        assert!(c.message.ends_with(") is not installed"));
        assert_eq!(c.fix.as_deref(), Some("Run: rigg install node 20.1.0"));

        install_fake_node(&r, "20.1.0");
        let rep = r.run();
        let c = one(&rep, "project");
        assert_eq!(c.status, CheckStatus::Ok);
        assert!(
            c.message.starts_with("node v20.1.0 (from .nvmrc in "),
            "{}",
            c.message
        );

        // The global default describes itself without nested parentheses.
        std::fs::remove_file(r.work.join(".nvmrc")).unwrap();
        std::fs::write(
            r.home.join("config.toml"),
            "[defaults]\nnode = \"20.1.0\"\n",
        )
        .unwrap();
        let rep = r.run();
        let c = one(&rep, "project");
        assert!(c.message.contains("(global default, "), "{}", c.message);

        // Env override.
        r.env.insert("RIGG_NODE_VERSION".into(), "20.1.0".into());
        let rep = r.run();
        assert!(
            one(&rep, "project")
                .message
                .contains("from env RIGG_NODE_VERSION")
        );
    }

    #[test]
    fn project_check_with_a_broken_config_points_at_the_config_check() {
        let r = Rig::new();
        std::fs::write(r.home.join("config.toml"), "not [valid").unwrap();
        let rep = r.run();
        let c = one(&rep, "project");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.message.contains("see the config check"));
    }

    #[test]
    fn failed_is_driven_by_fail_checks_only() {
        let r = Rig::new();
        assert!(r.run().failed(), "no shims dir is a failure");
        r.install_shims();
        r.on_user_path();
        std::fs::write(r.home.join("config.toml"), "[defaults]\n").unwrap();
        let rep = r.run();
        assert!(!rep.failed(), "{:?}", rep.checks);
    }
}
