//! rigg-shim: copied/renamed to `node.exe`, `npm.exe`, `npx.exe`, ... in the
//! shims directory. Resolves the version for the current directory, then runs
//! the real executable with the same arguments. Kept dependency-light on
//! purpose: it runs on every `node` invocation.
//!
//! Startup-sensitive: the common case (no env override, no project file that
//! could pin a version, plain global default in `config.toml`) is handled by
//! a tiny resolver here. Anything unusual falls back to the full
//! `rigg_core::resolve`.

use rigg_core::{Tool, paths, resolve};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    win::ignore_ctrl_c();
    std::process::exit(run());
}

fn run() -> i32 {
    let exe = std::env::current_exe()
        .ok()
        .or_else(|| std::env::args_os().next().map(PathBuf::from));
    let name = exe
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    run_as(&name)
}

/// [`run`] for a shim called `name` (the executable's file stem).
fn run_as(name: &str) -> i32 {
    let result = match Tool::from_id(name) {
        Some(tool) => launch(tool),
        None if name.is_empty()
            || rigg_core::globals::RESERVED_BINS
                .iter()
                .any(|r| r.eq_ignore_ascii_case(name)) =>
        {
            eprintln!(
                "rigg-shim: '{name}' is not a known tool. rigg runs this program under other names, \
                 such as node.exe. Reinstall rigg if one of them shows this message."
            );
            return 1;
        }
        // Any other name is the bin shim of an npm global.
        None => std::env::current_dir()
            .map_err(|e| format!("cannot read current directory: {e}"))
            .and_then(|cwd| launch_bin_in(name, &cwd, std::env::args_os().skip(1).collect())),
    };

    match result {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("rigg: {msg}");
            1
        }
    }
}

/// A resolved spec plus where it came from (described lazily, on errors only).
struct Spec {
    spec: String,
    origin: Origin,
}

enum Origin {
    Full(resolve::Source),
    Config(PathBuf),
}

impl Origin {
    fn describe(&self) -> String {
        match self {
            Origin::Full(s) => s.describe(),
            Origin::Config(p) => format!("from global default ({})", p.display()),
        }
    }
}

fn resolve_spec(tool: Tool, cwd: &Path) -> Result<Option<Spec>, String> {
    if let Some(spec) = fast_resolve(tool, cwd) {
        return Ok(Some(spec));
    }
    Ok(resolve::resolve(tool, cwd)
        .map_err(|e| e.to_string())?
        .map(|r| Spec {
            spec: r.spec,
            origin: Origin::Full(r.source),
        }))
}

/// Handles only the unambiguous common case; `None` means "use the full resolver".
fn fast_resolve(tool: Tool, cwd: &Path) -> Option<Spec> {
    if tool.version_tool() != Tool::Node {
        return None;
    }
    // Any env override goes through the full resolver (it normalizes values).
    if std::env::var_os(tool.env_var()).is_some() {
        return None;
    }
    // Any project file that could pin a version also goes through the full resolver.
    for dir in cwd.ancestors() {
        for name in [".nvmrc", ".node-version", ".tool-versions"] {
            if exists(&dir.join(name)) {
                return None;
            }
        }
        let pkg = dir.join("package.json");
        if exists(&pkg) {
            // A package.json without these keys cannot pin Node.
            match std::fs::read_to_string(&pkg) {
                Ok(text) if !text.contains("\"volta\"") && !text.contains("ngines\"") => {}
                _ => return None,
            }
        }
    }
    // Global default: a plain `node = "x.y.z"` line under `[defaults]`.
    let cfg = paths::config_file().ok()?;
    let text = std::fs::read_to_string(&cfg).ok()?;
    let spec = scan_default(&text)?;
    Some(Spec {
        spec,
        origin: Origin::Config(cfg),
    })
}

fn scan_default(text: &str) -> Option<String> {
    let mut in_defaults = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_defaults = line == "[defaults]";
        } else if in_defaults
            && let Some(rest) = line.strip_prefix("node")
            && let Some(rest) = rest.trim_start().strip_prefix('=')
        {
            let v = rest.trim().strip_prefix('"')?;
            let v = &v[..v.find('"')?];
            // Only trust plain exact versions; anything fancy: full resolver.
            if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                return Some(v.to_string());
            }
            return None;
        }
    }
    None
}

#[cfg(windows)]
fn exists(p: &Path) -> bool {
    win::exists(p)
}
#[cfg(not(windows))]
fn exists(p: &Path) -> bool {
    p.exists()
}

#[cfg(windows)]
fn is_dir(p: &Path) -> bool {
    win::is_dir(p)
}
#[cfg(not(windows))]
fn is_dir(p: &Path) -> bool {
    p.is_dir()
}

fn launch(tool: Tool) -> Result<i32, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("cannot read current directory: {e}"))?;
    launch_in(tool, &cwd, std::env::args_os().skip(1).collect())
}

/// [`launch`] for an explicit working directory and argument list.
fn launch_in(tool: Tool, cwd: &Path, args: Vec<OsString>) -> Result<i32, String> {
    let vtool = tool.version_tool();

    let resolved = resolve_spec(tool, cwd)?.ok_or_else(|| {
        format!("no version of {vtool} is configured. Run: rigg default {vtool} <version>")
    })?;
    let version = pick_version(tool, &resolved)?;

    let (program, lead_args) = paths::launch_command(tool, &version).map_err(|e| e.to_string())?;
    let missing = format!(
        "{vtool} {version} is not installed correctly ({} is missing). \
         Run: rigg install {vtool} {version}",
        program.display()
    );
    let global_change = tool == Tool::Npm && is_global_change(&args);
    let code = exec(
        &program,
        &lead_args,
        args,
        program.parent(),
        vtool == Tool::Node,
        &missing,
    )?;
    if global_change
        && code == 0
        && let (Ok(home), Ok(src)) = (paths::home(), std::env::current_exe())
    {
        for w in refresh_globals(&home, &version, &src) {
            eprintln!("rigg: warning: {w}");
        }
    }
    Ok(code)
}

/// The installed version a resolved spec stands for.
fn pick_version(tool: Tool, resolved: &Spec) -> Result<String, String> {
    let vtool = tool.version_tool();
    // Exact version directory present? (the usual case: no directory listing)
    // The spec comes from a project file, so only a plain name may be tried as a folder
    // (`..\..\x`, `C:\x` and the like must never be joined onto the versions folder); ranges
    // and aliases (`>=20`, `lts/*`) fall through to matching against the installed names.
    if paths::is_safe_version_name(&resolved.spec) {
        let exact = paths::version_dir(tool, &resolved.spec).map_err(|e| e.to_string())?;
        if is_dir(&exact) {
            return Ok(resolved.spec.clone());
        }
    }
    let installed = paths::installed_versions(vtool).map_err(|e| e.to_string())?;
    // Slow path only: aliases (lts/*, latest, ...) may read the cached release index.
    resolve::match_installed_cached(&resolved.spec, &installed).ok_or_else(|| {
        format!(
            "{vtool} {} is not installed ({}). Run: {}",
            resolved.spec,
            resolved.origin.describe(),
            // The spec comes from the project (a range like `>=20` must not be pasted
            // into the command line): plain `rigg install` covers it.
            rigg_core::install::install_hint(&vtool.to_string(), &resolved.spec, true)
        )
    })
}

/// Run `program` and wait. The directory of the program goes first on PATH so e.g. npm
/// scripts find the same node; for Node programs the npm global prefix is that directory.
fn exec(
    program: &Path,
    lead_args: &[OsString],
    args: Vec<OsString>,
    bin_dir: Option<&Path>,
    node_family: bool,
    missing: &str,
) -> Result<i32, String> {
    let mut cmd = Command::new(program);
    cmd.args(lead_args).args(args);
    if let Some(bin) = bin_dir {
        let mut path = OsString::from(bin);
        if let Some(existing) = std::env::var_os("PATH") {
            path.push(";");
            path.push(existing);
        }
        // SAFETY: the shim is single-threaded at this point.
        unsafe { std::env::set_var("PATH", path) };
        if node_family {
            cmd.env("NPM_CONFIG_PREFIX", bin);
        }
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            missing.to_string()
        } else {
            format!("failed to start {}: {e}", program.display())
        }
    })?;

    // Kill the child (and its descendants) if the shim is killed.
    #[cfg(windows)]
    let job = {
        use std::os::windows::io::AsRawHandle;
        let job = win::KillOnCloseJob::new();
        if let Some(j) = &job {
            j.assign(child.as_raw_handle());
        }
        job
    };

    let status = child
        .wait()
        .map_err(|e| format!("failed waiting for {}: {e}", program.display()))?;

    #[cfg(windows)]
    if let Some(j) = &job {
        j.release();
    }

    // On Windows `code()` is the raw u32 exit code (e.g. 0xC000013A)
    // reinterpreted as i32, and `process::exit` casts it back, so the value
    // round-trips unchanged.
    Ok(status.code().unwrap_or(1))
}

/// Whether `npm <args>` changes the global packages (`-g` plus an install-like command).
fn is_global_change(args: &[OsString]) -> bool {
    /// Options of npm that take a separate value (so the value is not the command).
    const WITH_VALUE: [&str; 6] = [
        "--registry",
        "--prefix",
        "--loglevel",
        "--cache",
        "--userconfig",
        "--workspace",
    ];
    let mut global = false;
    let mut command: Option<String> = None;
    let mut it = args.iter().map(|a| a.to_string_lossy());
    while let Some(a) = it.next() {
        match &*a {
            "-g" | "--global" | "--location=global" => global = true,
            "--location" => global |= it.next().is_some_and(|v| v == "global"),
            o if WITH_VALUE.contains(&o) => {
                it.next();
            }
            o if o.starts_with("--") => {}
            o if o.len() > 1 && o.starts_with('-') => {
                // Short flags may be combined (`-gD`).
                if o[1..].bytes().all(|b| b.is_ascii_alphabetic()) && o[1..].contains('g') {
                    global = true;
                }
            }
            o => {
                if command.is_none() {
                    command = Some(o.to_ascii_lowercase());
                }
            }
        }
    }
    const CHANGING: [&str; 23] = [
        "install",
        "i",
        "in",
        "ins",
        "inst",
        "insta",
        "instal",
        "isnt",
        "isnta",
        "isntal",
        "add",
        "uninstall",
        "un",
        "unlink",
        "remove",
        "rm",
        "r",
        "update",
        "up",
        "upgrade",
        "udpate",
        "link",
        "ln",
    ];
    global && command.is_some_and(|c| CHANGING.contains(&c.as_str()))
}

/// Rebuild the bin index and shims after a global npm change; returns warnings.
fn refresh_globals(home: &Path, version: &str, source: &Path) -> Vec<String> {
    match rigg_core::globals::refresh_bins(home, version, Some(source)) {
        Ok(r) => r.warnings,
        Err(e) => vec![format!(
            "could not update the commands of your global packages: {e}"
        )],
    }
}

/// [`launch_in`] for a bin shim (a command installed by `npm i -g`).
fn launch_bin_in(name: &str, cwd: &Path, args: Vec<OsString>) -> Result<i32, String> {
    let tool = Tool::Node;
    let resolved = resolve_spec(tool, cwd)?.ok_or_else(|| {
        "no version of node is configured. Run: rigg default node <version>".to_string()
    })?;
    let version = pick_version(tool, &resolved)?;
    let vdir = paths::version_dir(tool, &version).map_err(|e| e.to_string())?;
    let index = rigg_core::globals::read_index(&vdir);
    let Some((_, entry)) = index.find(name) else {
        let mut msg = format!(
            "{name} is not installed for Node {version} ({}).",
            resolved.origin.describe()
        );
        let mut others = Vec::new();
        let mut package = None;
        for v in rigg_core::ops::installed_sorted(&paths::home().map_err(|e| e.to_string())?)
            .unwrap_or_default()
        {
            if v == version {
                continue;
            }
            let dir = paths::version_dir(tool, &v).map_err(|e| e.to_string())?;
            if let Some((_, e)) = rigg_core::globals::read_index(&dir).find(name) {
                package.get_or_insert_with(|| e.package.clone());
                others.push(v);
            }
        }
        if let Some(p) = package {
            msg.push_str(&format!(
                " It is installed for Node {}. Run: npm i -g {p}",
                others.join(", ")
            ));
        }
        return Err(msg);
    };
    let target = vdir.join(&entry.target);
    let safe = Path::new(&entry.target)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !safe {
        return Err(format!(
            "invalid entry for {name} in {} (target {})",
            vdir.join("rigg-bins.json").display(),
            entry.target
        ));
    }
    let (program, lead) = match entry.kind {
        rigg_core::globals::BinKind::Node => (vdir.join("node.exe"), vec![target.into_os_string()]),
        rigg_core::globals::BinKind::Exe => (target, Vec::new()),
    };
    let missing = format!(
        "{name} for Node {version} is damaged ({} is missing). Reinstall it with: npm i -g {}",
        program.display(),
        entry.package
    );
    exec(&program, &lead, args, Some(&vdir), true, &missing)
}

#[cfg(test)]
mod tests {
    //! In-process tests. The shim ends with `process::exit`, which skips the coverage runtime's
    //! exit hook on Windows, so the integration tests in `tests/` cannot be measured; these run
    //! the same logic inside the test process (serialized, because they change environment
    //! variables and the working directory).
    use super::*;
    use std::sync::{Mutex, MutexGuard, OnceLock};
    use tempfile::TempDir;

    const FAKE_SRC: &str = include_str!("../tests/support/fake_node.rs");
    static LOCK: Mutex<()> = Mutex::new(());

    fn fake() -> &'static Path {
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
            assert!(st.success());
            out
        })
    }

    /// A private RIGG_HOME and working directory; restores the process state on drop.
    struct Rig {
        _guard: MutexGuard<'static, ()>,
        home: TempDir,
        work: TempDir,
        old_cwd: PathBuf,
        old_path: Option<OsString>,
    }

    const TEST_VARS: [&str; 5] = [
        "RIGG_HOME",
        "RIGG_NODE_VERSION",
        "RIGG_PNPM_VERSION",
        "FAKE_NODE_MODE",
        "FAKE_NODE_CODE",
    ];

    impl Rig {
        fn new() -> Rig {
            let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let rig = Rig {
                _guard: guard,
                home: TempDir::new().unwrap(),
                work: TempDir::new().unwrap(),
                old_cwd: std::env::current_dir().unwrap(),
                old_path: std::env::var_os("PATH"),
            };
            // SAFETY: serialized by LOCK; no other thread reads these variables meanwhile.
            unsafe {
                for v in TEST_VARS {
                    std::env::remove_var(v);
                }
                std::env::set_var("RIGG_HOME", rig.home.path());
            }
            std::env::set_current_dir(rig.work.path()).unwrap();
            rig
        }

        fn install(&self, version: &str) -> PathBuf {
            let dir = self.home.path().join("versions").join("node").join(version);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(fake(), dir.join("node.exe")).unwrap();
            dir
        }

        fn config(&self, text: &str) {
            std::fs::write(self.home.path().join("config.toml"), text).unwrap();
        }

        fn default(&self, spec: &str) {
            self.config(&format!("[defaults]\nnode = \"{spec}\"\n"));
        }

        fn work(&self) -> &Path {
            self.work.path()
        }

        fn launch(&self, tool: Tool, mode: &str, code: &str) -> Result<i32, String> {
            // SAFETY: serialized by LOCK.
            unsafe {
                std::env::set_var("FAKE_NODE_MODE", mode);
                std::env::set_var("FAKE_NODE_CODE", code);
            }
            launch_in(tool, self.work(), vec![])
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.old_cwd);
            // SAFETY: still holding LOCK.
            unsafe {
                match &self.old_path {
                    Some(p) => std::env::set_var("PATH", p),
                    None => std::env::remove_var("PATH"),
                }
                for v in TEST_VARS {
                    std::env::remove_var(v);
                }
            }
        }
    }

    // ---------------------------------------------------------------- scan_default

    #[test]
    fn scan_default_reads_a_plain_exact_default() {
        for (text, want) in [
            ("[defaults]\nnode = \"22.12.0\"\n", Some("22.12.0")),
            ("[defaults]\nnode=\"22.12.0\"", Some("22.12.0")),
            ("[defaults]\n  node  =  \"22\"  ", Some("22")),
            ("[defaults]\r\nnode = \"22.12.0\"\r\n", Some("22.12.0")),
            ("[defaults]\nnode = \"22.12.0\" # note", Some("22.12.0")),
            (
                "[a]\nnode = \"1.0.0\"\n[defaults]\nnode = \"2.0.0\"",
                Some("2.0.0"),
            ),
            (
                "[defaults]\nbun = \"1.0.0\"\nnode = \"2.0.0\"",
                Some("2.0.0"),
            ),
            (
                "[defaults]\nnode = \"1.0.0\"\nnode = \"2.0.0\"",
                Some("1.0.0"),
            ),
            // Anything fancier is left to the full resolver.
            ("[defaults]\nnode = \"lts/*\"", None),
            ("[defaults]\nnode = \"v22.12.0\"", None),
            ("[defaults]\nnode = \"\"", None),
            ("[defaults]\nnode = '22.12.0'", None),
            ("[defaults]\nnode = 22", None),
            ("[defaults]\nnode = \"22.12.0", None),
            ("[defaults]\nnodejs = \"22.12.0\"", None),
            ("[defaults]\nnode_extra = \"22.12.0\"", None),
            ("[other]\nnode = \"22.12.0\"", None),
            ("node = \"22.12.0\"", None),
            ("defaults = { node = \"22.12.0\" }", None),
            ("[defaults.sub]\nnode = \"22.12.0\"", None),
            ("", None),
            ("[defaults]", None),
            ("[defaults]\nnode", None),
            ("[defaults]\nnode =", None),
        ] {
            assert_eq!(scan_default(text).as_deref(), want, "{text:?}");
        }
    }

    #[test]
    fn scan_default_never_panics_on_odd_input() {
        let alphabet: Vec<char> = "[]=\"'. \t\r\nnodefaults0123456789#\u{e9}"
            .chars()
            .collect();
        let mut x: u64 = 0x1234_5678_9ABC_DEF1;
        for _ in 0..3000 {
            let mut s = String::new();
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            for _ in 0..(x % 40) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                s.push(alphabet[(x % alphabet.len() as u64) as usize]);
            }
            if let Some(v) = scan_default(&s) {
                assert!(!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
            }
        }
    }

    #[test]
    fn origin_descriptions() {
        let p = PathBuf::from(r"C:\h\config.toml");
        assert_eq!(
            Origin::Config(p).describe(),
            r"from global default (C:\h\config.toml)"
        );
        let src = resolve::Source::Env {
            var: "RIGG_NODE_VERSION".into(),
        };
        assert_eq!(Origin::Full(src).describe(), "from env RIGG_NODE_VERSION");
    }

    // ---------------------------------------------------------------- fast_resolve

    #[test]
    fn fast_path_handles_the_plain_global_default() {
        let r = Rig::new();
        r.default("22.12.0");
        let s = fast_resolve(Tool::Node, r.work()).expect("fast path");
        assert_eq!(s.spec, "22.12.0");
        assert!(matches!(s.origin, Origin::Config(_)));
        // npm shares node's versions.
        assert!(fast_resolve(Tool::Npm, r.work()).is_some());
    }

    #[test]
    fn fast_path_steps_aside_for_anything_unusual() {
        let r = Rig::new();
        r.default("22.12.0");

        // Other tools never use it.
        assert!(fast_resolve(Tool::Bun, r.work()).is_none());
        assert!(fast_resolve(Tool::Pnpm, r.work()).is_none());

        // Project files, at any level.
        for name in [".nvmrc", ".node-version", ".tool-versions"] {
            let f = r.work().join(name);
            std::fs::write(&f, "20").unwrap();
            assert!(fast_resolve(Tool::Node, r.work()).is_none(), "{name}");
            let sub = r.work().join("deep").join("er");
            std::fs::create_dir_all(&sub).unwrap();
            assert!(fast_resolve(Tool::Node, &sub).is_none(), "{name} above cwd");
            std::fs::remove_file(f).unwrap();
        }

        // package.json: only ones that could pin Node.
        let pkg = r.work().join("package.json");
        std::fs::write(&pkg, r#"{"name":"x"}"#).unwrap();
        assert!(fast_resolve(Tool::Node, r.work()).is_some());
        std::fs::write(&pkg, r#"{"engines":{"node":"22"}}"#).unwrap();
        assert!(fast_resolve(Tool::Node, r.work()).is_none());
        std::fs::write(&pkg, r#"{"volta":{"node":"22"}}"#).unwrap();
        assert!(fast_resolve(Tool::Node, r.work()).is_none());
        std::fs::remove_file(&pkg).unwrap();
        // A package.json that cannot even be read as text.
        std::fs::create_dir(&pkg).unwrap();
        assert!(fast_resolve(Tool::Node, r.work()).is_none());
        std::fs::remove_dir(&pkg).unwrap();

        // The environment override.
        // SAFETY: serialized by LOCK.
        unsafe { std::env::set_var("RIGG_NODE_VERSION", "20") };
        assert!(fast_resolve(Tool::Node, r.work()).is_none());
        // SAFETY: still holding LOCK, so no other test thread touches the environment.
        unsafe { std::env::remove_var("RIGG_NODE_VERSION") };
        assert!(fast_resolve(Tool::Node, r.work()).is_some());

        // A default the scanner does not trust.
        r.default("lts/*");
        assert!(fast_resolve(Tool::Node, r.work()).is_none());
        // No config at all.
        std::fs::remove_file(r.home.path().join("config.toml")).unwrap();
        assert!(fast_resolve(Tool::Node, r.work()).is_none());
    }

    // ---------------------------------------------------------------- resolve_spec

    #[test]
    fn resolve_spec_falls_back_to_the_full_resolver() {
        let r = Rig::new();
        r.default("lts/*"); // not handled by the fast path
        let s = resolve_spec(Tool::Node, r.work()).unwrap().unwrap();
        assert_eq!(s.spec, "lts/*");
        assert!(matches!(s.origin, Origin::Full(_)));
        assert!(s.origin.describe().starts_with("from global default ("));

        std::fs::write(r.work().join(".nvmrc"), "v20\n").unwrap();
        let s = resolve_spec(Tool::Node, r.work()).unwrap().unwrap();
        assert_eq!(s.spec, "20");
        assert!(s.origin.describe().starts_with("from .nvmrc in "));
    }

    #[test]
    fn resolve_spec_with_nothing_configured_is_none() {
        let r = Rig::new();
        assert!(resolve_spec(Tool::Node, r.work()).unwrap().is_none());
    }

    #[test]
    fn resolve_spec_reports_a_broken_config() {
        let r = Rig::new();
        r.config("[defaults\nnode = ");
        let err = resolve_spec(Tool::Node, r.work()).err().expect("an error");
        assert!(err.contains("invalid config file"), "{err}");
    }

    // ---------------------------------------------------------------- run_as

    #[test]
    fn run_as_rejects_unknown_tool_names() {
        let _r = Rig::new();
        assert_eq!(run_as("python"), 1);
        assert_eq!(run_as(""), 1);
        assert_eq!(run_as("rigg-shim"), 1);
    }

    #[test]
    fn run_as_reports_launch_errors_with_exit_code_1() {
        let _r = Rig::new(); // nothing configured
        assert_eq!(run_as("node"), 1);
        assert_eq!(run_as("npm"), 1);
        assert_eq!(run_as("NPX"), 1);
    }

    #[test]
    fn run_as_runs_the_real_tool_and_returns_its_exit_code() {
        let r = Rig::new();
        r.install("22.12.0");
        r.default("22.12.0");
        // SAFETY: serialized by LOCK.
        unsafe { std::env::set_var("FAKE_NODE_MODE", "major") };
        assert_eq!(run_as("node"), 22);
        assert_eq!(run_as("nodejs"), 22);
    }

    #[test]
    fn run_takes_the_tool_from_the_executable_name() {
        let _r = Rig::new();
        // The test executable is not called node/npm/...: same path as a misnamed shim.
        assert_eq!(run(), 1);
    }

    // ---------------------------------------------------------------- launch_in

    #[test]
    fn launch_returns_the_exit_code_unchanged() {
        let r = Rig::new();
        r.install("24.12.0");
        r.default("24.12.0");
        for (given, want) in [
            ("0", 0),
            ("1", 1),
            ("42", 42),
            ("255", 255),
            ("0xC000013A", 0xC000_013Au32 as i32),
            ("0xFFFFFFFF", -1),
        ] {
            assert_eq!(r.launch(Tool::Node, "exit", given), Ok(want), "{given}");
        }
    }

    #[test]
    fn launch_puts_the_version_directory_first_on_path() {
        let r = Rig::new();
        let dir = r.install("24.12.0");
        r.default("24.12.0");
        // SAFETY: serialized by LOCK; restored by Rig::drop.
        unsafe { std::env::set_var("PATH", r"C:\Fake1;C:\Fake2") };
        assert_eq!(r.launch(Tool::Node, "exit", "0"), Ok(0));
        assert_eq!(
            std::env::var("PATH").unwrap(),
            format!(r"{};C:\Fake1;C:\Fake2", dir.display())
        );
        // And with no PATH at all.
        // SAFETY: still holding LOCK, so no other test thread touches the environment.
        unsafe { std::env::remove_var("PATH") };
        assert_eq!(r.launch(Tool::Node, "exit", "0"), Ok(0));
        assert_eq!(std::env::var("PATH").unwrap(), dir.display().to_string());
    }

    #[test]
    fn launch_runs_npm_through_node() {
        let r = Rig::new();
        r.install("24.12.0");
        r.default("24.12.0");
        assert_eq!(r.launch(Tool::Npm, "exit", "3"), Ok(3));
        assert_eq!(r.launch(Tool::Npx, "exit", "4"), Ok(4));
    }

    #[test]
    fn launch_selects_installed_versions_by_partial_spec() {
        let r = Rig::new();
        r.install("22.11.0");
        r.install("22.12.0");
        r.install("24.12.0");
        r.default("22");
        assert_eq!(r.launch(Tool::Node, "major", "0"), Ok(22));
        r.default("22.11.0");
        assert_eq!(r.launch(Tool::Node, "major", "0"), Ok(22));
        r.default("lts/*");
        assert_eq!(r.launch(Tool::Node, "major", "0"), Ok(24));
    }

    #[test]
    fn launch_error_messages() {
        let r = Rig::new();
        // Nothing configured.
        assert_eq!(
            r.launch(Tool::Node, "exit", "0"),
            Err("no version of node is configured. Run: rigg default node <version>".into())
        );
        assert_eq!(
            r.launch(Tool::Npm, "exit", "0"),
            Err("no version of node is configured. Run: rigg default node <version>".into())
        );

        // Configured but not installed.
        r.default("24.12.0");
        let cfg = r.home.path().join("config.toml");
        assert_eq!(
            r.launch(Tool::Node, "exit", "0"),
            Err(format!(
                "node 24.12.0 is not installed (from global default ({})). Run: rigg install node 24.12.0",
                cfg.display()
            ))
        );

        // Directory present, executable missing.
        let dir = r.home.path().join("versions").join("node").join("24.12.0");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            r.launch(Tool::Node, "exit", "0"),
            Err(format!(
                "node 24.12.0 is not installed correctly ({} is missing). Run: rigg install node 24.12.0",
                dir.join("node.exe").display()
            ))
        );

        // Executable that is not a program.
        std::fs::write(dir.join("node.exe"), b"nope").unwrap();
        let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
        assert!(
            err.starts_with(&format!(
                "failed to start {}: ",
                dir.join("node.exe").display()
            )),
            "{err}"
        );
    }

    #[test]
    fn launch_error_names_the_origin_of_the_spec() {
        let r = Rig::new();
        std::fs::write(r.work().join(".nvmrc"), "18\n").unwrap();
        let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
        assert!(
            err.starts_with("node 18 is not installed (from .nvmrc in "),
            "{err}"
        );
        assert!(err.ends_with("Run: rigg install node 18"), "{err}");

        // SAFETY: serialized by LOCK.
        unsafe { std::env::set_var("RIGG_NODE_VERSION", "16") };
        let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
        assert_eq!(
            err,
            "node 16 is not installed (from env RIGG_NODE_VERSION). Run: rigg install node 16"
        );
    }

    #[test]
    fn the_install_hint_for_a_range_is_a_valid_command() {
        let r = Rig::new();
        for spec in [">=99", "^98", "98 || 99", ">=98 <100"] {
            // SAFETY: serialized by LOCK.
            unsafe { std::env::set_var("RIGG_NODE_VERSION", spec) };
            let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
            assert!(
                err.starts_with(&format!("node {spec} is not installed (from env ")),
                "{err}"
            );
            assert!(err.ends_with(". Run: rigg install"), "{err}");
        }
        // Plain specs keep the explicit form.
        // SAFETY: still holding LOCK, so no other test thread touches the environment.
        unsafe { std::env::set_var("RIGG_NODE_VERSION", "16") };
        let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
        assert!(err.ends_with("Run: rigg install node 16"), "{err}");
    }

    #[test]
    fn launch_reports_an_unreadable_versions_directory() {
        let r = Rig::new();
        std::fs::create_dir_all(r.home.path().join("versions")).unwrap();
        std::fs::write(r.home.path().join("versions").join("node"), b"file").unwrap();
        r.default("24");
        let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn launch_reports_a_broken_config() {
        let r = Rig::new();
        r.config("[defaults\nnode = ");
        let err = r.launch(Tool::Node, "exit", "0").unwrap_err();
        assert!(err.contains("invalid config file"), "{err}");
    }

    #[test]
    fn launch_in_accepts_arbitrary_arguments() {
        let r = Rig::new();
        r.install("24.12.0");
        r.default("24.12.0");
        // SAFETY: serialized by LOCK.
        unsafe { std::env::set_var("FAKE_NODE_MODE", "exit") };
        let args: Vec<OsString> = vec!["a b".into(), "".into(), "\"q\"".into()];
        assert_eq!(launch_in(Tool::Node, r.work(), args), Ok(0));
    }

    #[test]
    fn launch_uses_the_process_directory() {
        let r = Rig::new();
        r.install("24.12.0");
        r.default("24.12.0");
        // SAFETY: serialized by LOCK.
        unsafe {
            std::env::set_var("FAKE_NODE_MODE", "exit");
            std::env::set_var("FAKE_NODE_CODE", "11");
        }
        assert_eq!(launch(Tool::Node), Ok(11));
    }

    // ---------------------------------------------------------------- bin shims

    fn os(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn global_changes_are_recognised() {
        for yes in [
            &["i", "-g", "x"][..],
            &["install", "--global", "x"],
            &["install", "x", "--location=global"],
            &["install", "--location", "global", "x"],
            &["uninstall", "-g", "x"],
            &["rm", "-g", "x"],
            &["up", "-g"],
            &["update", "-g", "x"],
            &["link", "-g"],
            &["add", "-g", "x"],
            &["-g", "install", "x"],
            &["--registry", "http://r", "i", "-g", "x"],
            &["i", "-gD", "x"],
            &["INSTALL", "-g", "x"],
        ] {
            assert!(is_global_change(&os(yes)), "{yes:?}");
        }
        for no in [
            &[][..],
            &["i", "x"],
            &["install", "-D", "x"],
            &["ls", "-g"],
            &["list", "--global"],
            &["config", "get", "prefix", "-g"],
            &["run", "-g"],
            &["install", "--location=project", "x"],
            &["install", "--location", "user", "x"],
            &["g"],
            &["-g"],
            &["--global"],
        ] {
            assert!(!is_global_change(&os(no)), "{no:?}");
        }
        assert!(!is_global_change(&[OsString::from("")]));
    }

    fn write_index(dir: &Path, json: &str) {
        std::fs::write(dir.join("rigg-bins.json"), json).unwrap();
    }

    const TSC: &str = r#"{"bins":{"tsc":{"package":"typescript","target":"node_modules\\typescript\\bin\\tsc","kind":"node"}}}"#;

    #[test]
    fn a_bin_shim_runs_the_target_with_that_versions_node() {
        let r = Rig::new();
        let d = r.install("22.12.0");
        r.default("22.12.0");
        write_index(&d, TSC);
        // SAFETY: serialized by LOCK.
        unsafe { std::env::set_var("FAKE_NODE_MODE", "major") };
        assert_eq!(run_as("tsc"), 22);
        assert_eq!(run_as("TSC"), 22, "case-insensitive");
    }

    #[test]
    fn an_exe_bin_runs_directly() {
        let r = Rig::new();
        let d = r.install("22.12.0");
        r.default("22.12.0");
        std::fs::create_dir_all(d.join("tools")).unwrap();
        std::fs::copy(fake(), d.join("tools").join("x.exe")).unwrap();
        write_index(
            &d,
            r#"{"bins":{"xt":{"package":"xp","target":"tools\\x.exe","kind":"exe"}}}"#,
        );
        // SAFETY: serialized by LOCK.
        unsafe {
            std::env::set_var("FAKE_NODE_MODE", "exit");
            std::env::set_var("FAKE_NODE_CODE", "7");
        }
        assert_eq!(launch_bin_in("xt", r.work(), vec![]), Ok(7));
    }

    #[test]
    fn a_missing_bin_names_the_version_and_where_it_is_installed() {
        let r = Rig::new();
        let old = r.install("20.0.0");
        let cur = r.install("22.12.0");
        r.default("22.12.0");
        let cfg = r.home.path().join("config.toml");
        // No index at all: no bins.
        assert_eq!(
            launch_bin_in("tsc", r.work(), vec![]),
            Err(format!(
                "tsc is not installed for Node 22.12.0 (from global default ({})).",
                cfg.display()
            ))
        );
        write_index(&old, TSC);
        write_index(&cur, "{ broken");
        assert_eq!(
            launch_bin_in("tsc", r.work(), vec![]),
            Err(format!(
                "tsc is not installed for Node 22.12.0 (from global default ({})). It is installed for Node 20.0.0. Run: npm i -g typescript",
                cfg.display()
            ))
        );
    }

    #[test]
    fn a_bin_shim_needs_a_configured_node() {
        let r = Rig::new();
        assert_eq!(
            launch_bin_in("tsc", r.work(), vec![]),
            Err("no version of node is configured. Run: rigg default node <version>".into())
        );
    }

    #[test]
    fn a_bin_target_that_leaves_the_version_directory_is_refused() {
        let r = Rig::new();
        let d = r.install("22.12.0");
        r.default("22.12.0");
        for t in [r"..\\evil.js", r"C:\\x.js", r"\\x.js"] {
            write_index(
                &d,
                &format!(r#"{{"bins":{{"tsc":{{"package":"p","target":"{t}","kind":"node"}}}}}}"#),
            );
            let e = launch_bin_in("tsc", r.work(), vec![]).unwrap_err();
            assert!(e.contains("invalid"), "{t}: {e}");
        }
    }

    #[test]
    fn reserved_shim_names_are_not_bins() {
        let _r = Rig::new();
        assert_eq!(run_as("rigg"), 1);
        assert_eq!(run_as("rigg-shim"), 1);
    }

    #[test]
    fn refresh_globals_builds_shims_and_reports_problems_as_warnings() {
        let r = Rig::new();
        let d = r.install("22.12.0");
        let pkg = d.join("node_modules").join("typescript");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"typescript","version":"5.0.0","bin":{"tsc":"bin/tsc"}}"#,
        )
        .unwrap();
        let src = r.work().join("rigg-shim.exe");
        std::fs::write(&src, b"shim").unwrap();
        assert!(refresh_globals(r.home.path(), "22.12.0", &src).is_empty());
        assert!(r.home.path().join("bin").join("tsc.exe").is_file());
        assert!(d.join("rigg-bins.json").is_file());
        let w = refresh_globals(r.home.path(), "22.12.0", &r.work().join("none.exe"));
        assert_eq!(w.len(), 1, "{w:?}");
    }

    // ---------------------------------------------------------------- Windows helpers

    #[cfg(windows)]
    #[test]
    fn cheap_existence_checks_agree_with_std() {
        let r = Rig::new();
        let file = r.work().join("f.txt");
        std::fs::write(&file, b"x").unwrap();
        let dir = r.work().join("d");
        std::fs::create_dir(&dir).unwrap();
        let missing = r.work().join("nope");
        assert!(exists(&file) && !is_dir(&file));
        assert!(exists(&dir) && is_dir(&dir));
        assert!(!exists(&missing) && !is_dir(&missing));
        assert!(exists(r.work()) && is_dir(r.work()));
        let uni = r.work().join("h\u{e9}llo \u{65e5}\u{672c}");
        std::fs::create_dir(&uni).unwrap();
        assert!(is_dir(&uni));
    }

    #[cfg(windows)]
    #[test]
    fn job_object_lifecycle() {
        use std::os::windows::io::AsRawHandle;
        let _r = Rig::new();
        win::ignore_ctrl_c(); // installing the handler twice must be harmless
        win::ignore_ctrl_c();
        let job = win::KillOnCloseJob::new().expect("job object");
        // SAFETY: serialized by LOCK.
        unsafe { std::env::set_var("FAKE_NODE_MODE", "sleep") };
        let mut child = Command::new(fake())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        job.assign(child.as_raw_handle());
        job.release();
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
