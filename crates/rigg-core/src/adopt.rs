//! Adopt (M2.3, `docs/api/adopt.md`): bring a Node.js that rigg did not install under rigg's
//! management by COPYING its install folder into `<home>\versions\node\<version>`.
//!
//! The original is never linked, moved, edited or deleted, and PATH is never touched.

use crate::detect::process;
use crate::install::CancelToken;
use crate::install::extract::rename_patiently;
use crate::ops::{self, Env};
use crate::{Tool, config, platform};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

type VersionFn = dyn Fn(&Path) -> Result<String, String> + Send + Sync;
type FreeSpaceFn = dyn Fn(&Path) -> Option<u64> + Send + Sync;

/// Everything that touches the machine, injected so tests never run a real `node.exe` or need
/// real disk-space numbers.
#[derive(Clone)]
pub struct AdoptDeps {
    node_version: Arc<VersionFn>,
    free_space: Arc<FreeSpaceFn>,
    shim_source: Option<PathBuf>,
}

impl AdoptDeps {
    pub fn new(
        node_version: impl Fn(&Path) -> Result<String, String> + Send + Sync + 'static,
        free_space: impl Fn(&Path) -> Option<u64> + Send + Sync + 'static,
    ) -> AdoptDeps {
        AdoptDeps {
            node_version: Arc::new(node_version),
            free_space: Arc::new(free_space),
            shim_source: None,
        }
    }

    /// The real machine: runs `node.exe --version`, asks Windows for the free space.
    pub fn real() -> AdoptDeps {
        AdoptDeps::new(real_node_version, platform::free_space)
    }

    /// The `rigg-shim` binary to refresh the shims from after an adopt (`None`: leave them).
    pub fn with_shim_source(mut self, src: Option<PathBuf>) -> AdoptDeps {
        self.shim_source = src;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptPlan {
    pub version: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub already_installed: bool,
    pub will_set_default: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdoptStage {
    Verify,
    Copy,
    Finalize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdoptProgress {
    Stage(AdoptStage),
    /// Bytes copied so far / in total.
    Copy {
        done: u64,
        total: u64,
    },
    /// Something worth telling the user that does not fail the adopt.
    Warn(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adopted {
    pub version: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub already_installed: bool,
    pub set_as_default: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum AdoptError {
    /// Maps to the job error code `invalid-path`.
    #[error("{0}")]
    InvalidPath(String),
    /// Maps to the job error code `io`.
    #[error("{0}")]
    Io(String),
    #[error("cancelled")]
    Cancelled,
}

/// The version in the output of `node --version` (`v1.2.3`, surrounding whitespace and CRLF
/// allowed), without the `v`.
pub fn parse_node_version(output: &str) -> Option<String> {
    let rest = output.trim().strip_prefix('v')?;
    let parts: Vec<&str> = rest.split('.').collect();
    let plain = |p: &&str| {
        !p.is_empty()
            && p.chars().all(|c| c.is_ascii_digit())
            && (p.len() == 1 || !p.starts_with('0'))
            && p.parse::<u64>().is_ok()
    };
    (parts.len() == 3 && parts.iter().all(plain)).then(|| rest.to_string())
}

pub(crate) fn real_node_version(exe: &Path) -> Result<String, String> {
    // Test seam (debug and test builds only, never in a release build): pretend every
    // node.exe reports this version, so tests can adopt a fake folder.
    #[cfg(debug_assertions)]
    if let Some(v) = std::env::var_os("RIGG_ADOPT_FAKE_VERSION") {
        return Ok(v.to_string_lossy().into_owned());
    }
    let out = process::run(exe, &["--version"], Duration::from_secs(10))
        .ok_or_else(|| "it did not run, or took longer than 10 s".to_string())?;
    match out.code {
        Some(0) => Ok(out.stdout),
        Some(c) => Err(format!("it exited with code {c}")),
        None => Err("it was stopped".to_string()),
    }
}

/// Strip the `\\?\` prefix `canonicalize` adds on Windows.
fn clean(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

fn is_node_exe(p: &Path) -> bool {
    p.file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("node.exe"))
}

/// The real install dir and its `node.exe`, links resolved.
fn resolve_source(path: &Path) -> Result<(PathBuf, PathBuf), AdoptError> {
    let no_exe = |dir: &Path| AdoptError::InvalidPath(format!("no node.exe in {}", dir.display()));
    let canon = clean(std::fs::canonicalize(path).map_err(|_| no_exe(path))?);
    let dir = if canon.is_file() {
        if !is_node_exe(&canon) {
            return Err(no_exe(&canon));
        }
        canon
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| no_exe(&canon))?
    } else {
        canon
    };
    let exe = dir.join("node.exe");
    if !exe.is_file() {
        return Err(no_exe(&dir));
    }
    Ok((dir, exe))
}

fn lower_path(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p.to_path_buf()
    }
}

fn is_inside(dir: &Path, home: &Path) -> bool {
    let home = std::fs::canonicalize(home)
        .map(clean)
        .unwrap_or_else(|_| home.to_path_buf());
    lower_path(dir).starts_with(lower_path(&home))
}

/// Every folder and file of the source (relative paths), links skipped.
struct Scan {
    dirs: Vec<PathBuf>,
    files: Vec<(PathBuf, u64)>,
    skipped: Vec<PathBuf>,
}

/// Identifies the source folder of an adopt for the queue's `busy` check: the real dir
/// (links resolved, case folded), or the path as typed when it cannot be resolved.
pub(crate) fn source_key(path: &Path) -> PathBuf {
    match resolve_source(path) {
        Ok((dir, _)) => lower_path(&dir),
        Err(_) => lower_path(Path::new(path.to_string_lossy().trim())),
    }
}

fn io_err(what: &Path, e: std::io::Error) -> AdoptError {
    AdoptError::Io(format!("{}: {e}", what.display()))
}

fn scan(root: &Path) -> Result<Scan, AdoptError> {
    let mut out = Scan {
        dirs: Vec::new(),
        files: Vec::new(),
        skipped: Vec::new(),
    };
    let mut todo = vec![PathBuf::new()];
    while let Some(rel) = todo.pop() {
        let dir = root.join(&rel);
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| io_err(&dir, e))?
            .collect::<Result<_, _>>()
            .map_err(|e| io_err(&dir, e))?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let path = e.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| io_err(&path, e))?;
            let rel_path = rel.join(e.file_name());
            if platform::is_reparse_point(&meta) {
                out.skipped.push(path);
            } else if meta.is_dir() {
                out.dirs.push(rel_path.clone());
                todo.push(rel_path);
            } else {
                out.files.push((rel_path, meta.len()));
            }
        }
    }
    Ok(out)
}

fn versions_node(home: &Path) -> PathBuf {
    home.join("versions").join("node")
}

fn nearest_existing(p: &Path) -> PathBuf {
    let mut p = p.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            break;
        }
    }
    p
}

fn space_error(needed: u64, free: u64, at: &Path) -> AdoptError {
    let mb = |b: u64| b.div_ceil(1 << 20);
    let drive = match at.components().next() {
        Some(std::path::Component::Prefix(p)) => p.as_os_str().to_string_lossy().into_owned(),
        _ => at.display().to_string(),
    };
    AdoptError::Io(format!(
        "not enough disk space: needs {} MB, {} MB free on {drive}",
        mb(needed),
        free >> 20
    ))
}

struct Planned {
    plan: AdoptPlan,
    scan: Scan,
}

fn plan_inner(home: &Path, path: &Path, deps: &AdoptDeps) -> Result<Planned, AdoptError> {
    let (dir, exe) = resolve_source(path)?;
    if is_inside(&dir, home) {
        return Err(AdoptError::InvalidPath(format!(
            "{} is already managed by rigg",
            dir.display()
        )));
    }
    let unreadable = |cause: String| {
        AdoptError::InvalidPath(format!(
            "could not read the version of {}: {cause}",
            exe.display()
        ))
    };
    let out = (deps.node_version)(&exe).map_err(unreadable)?;
    let version = parse_node_version(&out)
        .ok_or_else(|| unreadable(format!("it printed {:?}, not a version", out.trim())))?;

    let scan = scan(&dir)?;
    let bytes: u64 = scan.files.iter().map(|(_, n)| n).sum();
    let to = versions_node(home).join(&version);
    let already_installed = to.exists();
    if !already_installed {
        let at = nearest_existing(&versions_node(home));
        let needed = bytes + bytes / 10;
        if let Some(free) = (deps.free_space)(&at)
            && needed > free
        {
            return Err(space_error(needed, free, &at));
        }
    }
    let will_set_default = config::get_default(&home.join("config.toml"), Tool::Node)
        .map_err(|e| AdoptError::Io(e.to_string()))?
        .is_none();
    let warnings = scan
        .skipped
        .iter()
        .map(|p| format!("skipped 1 link inside the folder: {}", p.display()))
        .collect();
    Ok(Planned {
        plan: AdoptPlan {
            version,
            from: dir,
            to,
            bytes,
            files: scan.files.len() as u64,
            already_installed,
            will_set_default,
            warnings,
        },
        scan,
    })
}

/// What adopting `path` (the install dir or its `node.exe`) would do. Read-only.
pub fn plan(home: &Path, path: &Path, deps: &AdoptDeps) -> Result<AdoptPlan, AdoptError> {
    plan_inner(home, path, deps).map(|p| p.plan)
}

/// Copy the install at `path` into the rigg home. See the module docs and `docs/api/adopt.md`.
pub fn adopt(
    home: &Path,
    path: &Path,
    deps: &AdoptDeps,
    progress: &dyn Fn(AdoptProgress),
    cancel: &CancelToken,
) -> Result<Adopted, AdoptError> {
    progress(AdoptProgress::Stage(AdoptStage::Verify));
    let Planned { plan, scan } = plan_inner(home, path, deps)?;
    let mut out = Adopted {
        version: plan.version.clone(),
        from: plan.from.clone(),
        to: plan.to.clone(),
        already_installed: plan.already_installed,
        set_as_default: false,
    };
    if plan.already_installed {
        return Ok(out);
    }
    cancel.check().map_err(|_| AdoptError::Cancelled)?;
    for w in &plan.warnings {
        progress(AdoptProgress::Warn(w.clone()));
    }

    let tmp = versions_node(home).join(format!(".adopt-{}.tmp", plan.version));
    let result = copy_into(home, &plan, &scan, &tmp, deps, progress, cancel);
    if result.is_err() {
        // Only our own temp dir; never the source and never a finished version.
        let _ = std::fs::remove_dir_all(&tmp);
    }
    out.set_as_default = result?;
    Ok(out)
}

/// Steps 2 and 3 of [`adopt`]. Returns whether the global default was set.
fn copy_into(
    home: &Path,
    plan: &AdoptPlan,
    scan: &Scan,
    tmp: &Path,
    deps: &AdoptDeps,
    progress: &dyn Fn(AdoptProgress),
    cancel: &CancelToken,
) -> Result<bool, AdoptError> {
    let cancelled = |_| AdoptError::Cancelled;
    progress(AdoptProgress::Stage(AdoptStage::Copy));
    if tmp.exists() {
        std::fs::remove_dir_all(tmp).map_err(|e| io_err(tmp, e))?;
    }
    std::fs::create_dir_all(tmp).map_err(|e| io_err(tmp, e))?;
    for d in &scan.dirs {
        std::fs::create_dir_all(tmp.join(d)).map_err(|e| io_err(&tmp.join(d), e))?;
    }
    let total = plan.bytes;
    let mut done = 0u64;
    progress(AdoptProgress::Copy { done, total });
    // Developer mode's switch: the copy breaks at the file that crosses the middle, with
    // what Windows says when the disk fills up.
    let break_halfway = crate::sandbox::copy_fails();
    for (rel, len) in &scan.files {
        cancel.check().map_err(cancelled)?;
        let (from, to) = (plan.from.join(rel), tmp.join(rel));
        if break_halfway && done + len >= total.div_ceil(2) {
            return Err(io_err(&from, std::io::Error::from_raw_os_error(112)));
        }
        std::fs::copy(&from, &to).map_err(|e| io_err(&from, e))?;
        done += len;
        progress(AdoptProgress::Copy { done, total });
    }

    progress(AdoptProgress::Stage(AdoptStage::Finalize));
    cancel.check().map_err(cancelled)?;
    let exe = tmp.join("node.exe");
    let out = (deps.node_version)(&exe).map_err(|e| {
        AdoptError::Io(format!(
            "could not read the version of the copied node.exe: {e}"
        ))
    })?;
    let got = parse_node_version(&out).unwrap_or_else(|| out.trim().to_string());
    if got != plan.version {
        return Err(AdoptError::Io(format!(
            "the copied node.exe reports {got}, expected {}",
            plan.version
        )));
    }
    if plan.to.exists() {
        return Err(AdoptError::Io(format!(
            "{} already exists",
            plan.to.display()
        )));
    }
    rename_patiently(tmp, &plan.to).map_err(|e| io_err(&plan.to, e))?;

    let mut env = Env::new(home.to_path_buf());
    env.shim_source = deps.shim_source.clone();
    ops::after_install(&env, &plan.version, &mut |w| {
        progress(AdoptProgress::Warn(w))
    })
    .map_err(|e| AdoptError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Tool, config, shims};
    use proptest::prelude::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::fs;
    use std::time::SystemTime;

    const V: &str = "26.13.1";

    fn write(p: &Path, bytes: &[u8]) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    /// A fake Node install: `node.exe` holds `EXE-<version>` so the fake `node --version`
    /// can "run" it, plus npm, a padding file and an empty folder.
    fn make_node(dir: &Path, version: &str) {
        write(&dir.join("node.exe"), format!("EXE-{version}").as_bytes());
        write(&dir.join("npm.cmd"), b"@echo npm\r\n");
        write(
            &dir.join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js"),
            b"//npm cli",
        );
        write(
            &dir.join("node_modules").join("npm").join("package.json"),
            b"{\"name\":\"npm\"}",
        );
        write(&dir.join("lib").join("pad.bin"), &vec![7u8; 5000]);
        fs::create_dir_all(dir.join("empty")).unwrap();
    }

    /// Fake `node --version`: reads `EXE-<v>` back out of the exe.
    fn fake_deps() -> AdoptDeps {
        AdoptDeps::new(
            |exe| {
                let s = fs::read_to_string(exe).map_err(|e| e.to_string())?;
                match s.strip_prefix("EXE-") {
                    Some(v) => Ok(format!("v{v}\r\n")),
                    None => Err(format!("not a node: {s}")),
                }
            },
            |_| None,
        )
    }

    fn deps_with_space(free: Option<u64>) -> AdoptDeps {
        let f = fake_deps();
        AdoptDeps {
            free_space: Arc::new(move |_| free),
            ..f
        }
    }

    struct Rig {
        home: tempfile::TempDir,
        src_root: tempfile::TempDir,
    }

    impl Rig {
        fn new() -> Rig {
            let r = Rig {
                home: tempfile::tempdir().unwrap(),
                src_root: tempfile::tempdir().unwrap(),
            };
            make_node(&r.src(), V);
            r
        }
        fn src(&self) -> PathBuf {
            self.src_root.path().join("nodejs")
        }
        fn to(&self, v: &str) -> PathBuf {
            self.home.path().join("versions").join("node").join(v)
        }
        fn tmp(&self) -> PathBuf {
            self.home
                .path()
                .join("versions")
                .join("node")
                .join(format!(".adopt-{V}.tmp"))
        }
        fn set_default(&self, v: &str) {
            config::set_default(&self.home.path().join("config.toml"), Tool::Node, v).unwrap();
        }
        fn default(&self) -> Option<String> {
            config::get_default(&self.home.path().join("config.toml"), Tool::Node).unwrap()
        }
        fn adopt(&self) -> Result<Adopted, AdoptError> {
            adopt(
                self.home.path(),
                &self.src(),
                &fake_deps(),
                &|_| {},
                &CancelToken::new(),
            )
        }
    }

    /// Relative path -> (contents, modified time); folders have no contents.
    type Snapshot = BTreeMap<String, (Option<Vec<u8>>, SystemTime)>;

    fn snapshot(root: &Path) -> Snapshot {
        fn walk(root: &Path, dir: &Path, out: &mut Snapshot) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let meta = fs::symlink_metadata(&p).unwrap();
                let mtime = meta.modified().unwrap();
                if meta.is_dir() {
                    out.insert(rel, (None, mtime));
                    walk(root, &p, out);
                } else {
                    out.insert(rel, (Some(fs::read(&p).unwrap()), mtime));
                }
            }
        }
        let mut out = Snapshot::new();
        walk(root, root, &mut out);
        out
    }

    /// Like [`snapshot`] without modified times (the copy has its own).
    fn layout(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
        snapshot(root)
            .into_iter()
            .map(|(k, (b, _))| (k, b))
            .collect()
    }

    fn canon(p: &Path) -> PathBuf {
        let c = fs::canonicalize(p).unwrap();
        PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\").to_string())
    }

    fn invalid(e: AdoptError) -> String {
        match e {
            AdoptError::InvalidPath(m) => m,
            other => panic!("expected invalid-path, got {other:?}"),
        }
    }

    // ------------------------------------------------------------------ parser

    #[test]
    fn parses_node_version_output() {
        assert_eq!(parse_node_version("v26.13.1"), Some("26.13.1".into()));
        assert_eq!(parse_node_version("v26.13.1\r\n"), Some("26.13.1".into()));
        assert_eq!(parse_node_version("  \tv0.1.2 \n\n"), Some("0.1.2".into()));
    }

    #[test]
    fn rejects_anything_that_is_not_a_plain_version() {
        for bad in [
            "",
            "   ",
            "26.13.1",
            "v26.13",
            "v26.13.1.4",
            "node v26.13.1",
            "v26.13.1-rc.1",
            "v26.13.1\nv1.2.3",
            "v01.2.3",
            "v1.2.x",
            "Error: boom",
            "v-1.2.3",
            "v1.2.3\\..\\x",
        ] {
            assert_eq!(parse_node_version(bad), None, "{bad:?}");
        }
    }

    proptest! {
        #[test]
        fn any_numeric_version_round_trips_through_whitespace_and_crlf(
            a in 0u32..100_000, b in 0u32..100_000, c in 0u32..100_000,
            pre in "[ \t]{0,3}", post in "(\r?\n| |\t){0,3}",
        ) {
            let out = format!("{pre}v{a}.{b}.{c}{post}");
            prop_assert_eq!(parse_node_version(&out), Some(format!("{a}.{b}.{c}")));
        }

        #[test]
        fn garbage_is_never_accepted_unless_it_is_a_version(s in any::<String>()) {
            if let Some(v) = parse_node_version(&s) {
                let parts: Vec<&str> = v.split('.').collect();
                prop_assert_eq!(parts.len(), 3);
                prop_assert!(parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())));
                prop_assert_eq!(s.trim(), format!("v{v}"));
                // and it is always a safe folder name under `versions\node`
                prop_assert!(crate::paths::is_safe_version_name(&v));
            }
        }
    }

    // ------------------------------------------------------------------ plan

    #[test]
    fn plans_for_the_install_dir_and_for_the_node_exe() {
        let r = Rig::new();
        let by_dir = plan(r.home.path(), &r.src(), &fake_deps()).unwrap();
        let by_exe = plan(r.home.path(), &r.src().join("node.exe"), &fake_deps()).unwrap();
        assert_eq!(by_dir, by_exe);
        assert_eq!(by_dir.version, V);
        assert_eq!(by_dir.from, canon(&r.src()));
        assert_eq!(by_dir.to, r.home.path().join("versions/node").join(V));
        assert_eq!(by_dir.files, 5);
        let total: u64 = snapshot(&r.src())
            .values()
            .filter_map(|(b, _)| b.as_ref().map(|b| b.len() as u64))
            .sum();
        assert_eq!(by_dir.bytes, total);
        assert!(!by_dir.already_installed);
        assert!(by_dir.will_set_default);
        assert!(by_dir.warnings.is_empty());
    }

    #[test]
    fn planning_writes_nothing() {
        let r = Rig::new();
        let before = snapshot(&r.src());
        plan(r.home.path(), &r.src(), &fake_deps()).unwrap();
        assert_eq!(snapshot(&r.src()), before);
        assert!(!r.home.path().join("versions").exists());
        assert_eq!(r.default(), None);
    }

    #[test]
    fn a_missing_path_is_refused() {
        let r = Rig::new();
        let gone = r.src_root.path().join("gone");
        let m = invalid(plan(r.home.path(), &gone, &fake_deps()).unwrap_err());
        assert!(m.starts_with("no node.exe in "), "{m}");
        assert!(m.contains("gone"), "{m}");
    }

    #[test]
    fn a_folder_without_node_exe_is_refused() {
        let r = Rig::new();
        let other = r.src_root.path().join("other");
        write(&other.join("readme.txt"), b"hi");
        let m = invalid(plan(r.home.path(), &other, &fake_deps()).unwrap_err());
        assert!(m.starts_with("no node.exe in "), "{m}");
        // A file that is not node.exe is no install either.
        let m = invalid(plan(r.home.path(), &other.join("readme.txt"), &fake_deps()).unwrap_err());
        assert!(m.starts_with("no node.exe in "), "{m}");
    }

    #[test]
    fn a_folder_inside_the_rigg_home_is_refused() {
        let r = Rig::new();
        let managed = r.to("22.1.0");
        make_node(&managed, "22.1.0");
        for p in [managed.clone(), managed.join("node.exe")] {
            let m = invalid(plan(r.home.path(), &p, &fake_deps()).unwrap_err());
            assert!(m.ends_with("is already managed by rigg"), "{m}");
        }
        // A sibling that merely starts with the same text is fine.
        let sibling = PathBuf::from(format!("{}-other", r.home.path().display()));
        make_node(&sibling, V);
        let ok = plan(r.home.path(), &sibling, &fake_deps());
        fs::remove_dir_all(&sibling).unwrap();
        assert!(ok.is_ok(), "{ok:?}");
    }

    #[test]
    fn an_unreadable_version_is_refused() {
        let r = Rig::new();
        let fail = AdoptDeps::new(|_| Err("timed out after 10 s".into()), |_| None);
        let m = invalid(plan(r.home.path(), &r.src(), &fail).unwrap_err());
        assert!(m.starts_with("could not read the version of "), "{m}");
        assert!(m.contains("node.exe"), "{m}");
        assert!(m.ends_with("timed out after 10 s"), "{m}");

        let garbage = AdoptDeps::new(|_| Ok("hello world".into()), |_| None);
        let m = invalid(plan(r.home.path(), &r.src(), &garbage).unwrap_err());
        assert!(m.starts_with("could not read the version of "), "{m}");
        assert!(m.contains("hello world"), "{m}");
    }

    #[test]
    fn not_enough_disk_space_is_an_io_refusal_with_a_10_percent_margin() {
        let r = Rig::new();
        let p = plan(r.home.path(), &r.src(), &fake_deps()).unwrap();
        let needed = p.bytes + p.bytes / 10;
        // Exactly enough: fine. One byte less: refused.
        assert!(plan(r.home.path(), &r.src(), &deps_with_space(Some(needed))).is_ok());
        let e = plan(r.home.path(), &r.src(), &deps_with_space(Some(needed - 1))).unwrap_err();
        let AdoptError::Io(m) = e else {
            panic!("expected io, got {e:?}")
        };
        assert!(m.starts_with("not enough disk space: needs "), "{m}");
        assert!(m.contains("MB free on "), "{m}");
        // Unknown free space never blocks.
        assert!(plan(r.home.path(), &r.src(), &deps_with_space(None)).is_ok());
    }

    #[test]
    fn an_already_installed_version_skips_the_space_check() {
        let r = Rig::new();
        fs::create_dir_all(r.to(V)).unwrap();
        let p = plan(r.home.path(), &r.src(), &deps_with_space(Some(1))).unwrap();
        assert!(p.already_installed);
    }

    #[test]
    fn will_set_default_only_when_there_is_none() {
        let r = Rig::new();
        assert!(
            plan(r.home.path(), &r.src(), &fake_deps())
                .unwrap()
                .will_set_default
        );
        r.set_default("22.1.0");
        assert!(
            !plan(r.home.path(), &r.src(), &fake_deps())
                .unwrap()
                .will_set_default
        );
    }

    #[test]
    fn links_are_resolved_to_the_real_dir() {
        if !cfg!(windows) {
            return;
        }
        let r = Rig::new();
        let link = r.src_root.path().join("NVM_SYMLINK");
        crate::platform::create_junction(&link, &r.src()).unwrap();
        let p = plan(r.home.path(), &link, &fake_deps());
        crate::platform::remove_junction(&link).unwrap();
        assert_eq!(p.unwrap().from, canon(&r.src()));
    }

    // ------------------------------------------------------------------ adopt

    #[test]
    fn adopt_copies_the_folder_byte_for_byte() {
        let r = Rig::new();
        let before = snapshot(&r.src());
        let out = r.adopt().unwrap();
        assert_eq!(out.version, V);
        assert_eq!(out.to, r.to(V));
        assert_eq!(out.from, canon(&r.src()));
        assert!(!out.already_installed);
        assert!(out.set_as_default);
        assert_eq!(layout(&r.to(V)), layout(&r.src()));
        assert!(r.to(V).join("empty").is_dir(), "empty folders are kept");
        assert!(!r.tmp().exists());
        assert_eq!(r.default().as_deref(), Some(V));
        assert_eq!(snapshot(&r.src()), before, "the original is untouched");
    }

    /// Antivirus opens the new `node.exe` while rigg is about to move the copy into place.
    #[cfg(windows)]
    #[test]
    fn adopt_waits_for_a_file_that_is_briefly_held_open() {
        let r = Rig::new();
        let held = Arc::new(std::sync::Mutex::new(None));
        let scanner = held.clone();
        let fake = fake_deps();
        let run = fake.node_version.clone();
        let deps = AdoptDeps {
            node_version: Arc::new(move |exe| {
                let said = run(exe);
                *scanner.lock().unwrap() = Some(fs::File::open(exe).unwrap());
                said
            }),
            ..fake
        };
        crate::install::extract::before_retry(move || drop(held.lock().unwrap().take()));
        adopt(r.home.path(), &r.src(), &deps, &|_| {}, &CancelToken::new()).unwrap();
        assert!(r.to(V).join("node.exe").is_file());
        assert!(!r.tmp().exists());
    }

    #[test]
    fn adopt_reports_stages_in_order_and_bytes_that_add_up() {
        let r = Rig::new();
        let plan = plan(r.home.path(), &r.src(), &fake_deps()).unwrap();
        let events = RefCell::new(Vec::new());
        adopt(
            r.home.path(),
            &r.src(),
            &fake_deps(),
            &|e| events.borrow_mut().push(e),
            &CancelToken::new(),
        )
        .unwrap();
        let events = events.into_inner();
        let stages: Vec<&AdoptStage> = events
            .iter()
            .filter_map(|e| match e {
                AdoptProgress::Stage(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(
            stages,
            [
                &AdoptStage::Verify,
                &AdoptStage::Copy,
                &AdoptStage::Finalize
            ]
        );
        let copies: Vec<(u64, u64)> = events
            .iter()
            .filter_map(|e| match e {
                AdoptProgress::Copy { done, total } => Some((*done, *total)),
                _ => None,
            })
            .collect();
        assert!(copies.iter().all(|(_, t)| *t == plan.bytes));
        assert!(copies.windows(2).all(|w| w[0].0 <= w[1].0), "monotonic");
        assert_eq!(copies.last(), Some(&(plan.bytes, plan.bytes)));
        // The copy stage starts before its first byte count and ends before finalize.
        let pos = |f: &dyn Fn(&AdoptProgress) -> bool| events.iter().position(f).unwrap();
        let copy_stage = pos(&|e| *e == AdoptProgress::Stage(AdoptStage::Copy));
        let first_copy = pos(&|e| matches!(e, AdoptProgress::Copy { .. }));
        let finalize = pos(&|e| *e == AdoptProgress::Stage(AdoptStage::Finalize));
        assert!(copy_stage < first_copy && first_copy < finalize);
    }

    #[test]
    fn an_already_installed_version_is_a_no_op() {
        let r = Rig::new();
        fs::create_dir_all(r.to(V)).unwrap();
        write(&r.to(V).join("marker"), b"keep me");
        let before = snapshot(&r.src());
        let out = r.adopt().unwrap();
        assert!(out.already_installed);
        assert!(!out.set_as_default);
        assert_eq!(out.to, r.to(V));
        assert_eq!(fs::read(r.to(V).join("marker")).unwrap(), b"keep me");
        assert!(!r.to(V).join("node.exe").exists(), "nothing was copied");
        assert!(!r.tmp().exists());
        assert_eq!(r.default(), None, "an existing install is left alone");
        assert_eq!(snapshot(&r.src()), before);
    }

    #[test]
    fn the_default_is_set_only_when_there_was_none() {
        let r = Rig::new();
        r.set_default("22.1.0");
        let out = r.adopt().unwrap();
        assert!(!out.set_as_default);
        assert_eq!(r.default().as_deref(), Some("22.1.0"));
        assert!(r.to(V).join("node.exe").is_file());
    }

    #[test]
    fn refusals_write_nothing() {
        let r = Rig::new();
        let gone = r.src_root.path().join("gone");
        let e = adopt(
            r.home.path(),
            &gone,
            &fake_deps(),
            &|_| {},
            &CancelToken::new(),
        )
        .unwrap_err();
        assert!(matches!(e, AdoptError::InvalidPath(_)));
        assert!(!r.home.path().join("versions").exists());
    }

    #[test]
    fn cancelling_mid_copy_removes_only_the_temp_dir() {
        let r = Rig::new();
        let other = r.to("22.1.0");
        write(&other.join("node.exe"), b"other");
        let before = snapshot(&r.src());
        let cancel = CancelToken::new();
        let seen_tmp = RefCell::new(false);
        let e = adopt(
            r.home.path(),
            &r.src(),
            &fake_deps(),
            &|ev| {
                if let AdoptProgress::Copy { done, .. } = ev
                    && done > 0
                {
                    *seen_tmp.borrow_mut() = r.tmp().is_dir();
                    cancel.cancel();
                }
            },
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(e, AdoptError::Cancelled), "{e:?}");
        assert!(*seen_tmp.borrow(), "the copy was in progress");
        assert!(!r.tmp().exists(), "temp dir removed");
        assert!(!r.to(V).exists(), "no version dir");
        assert_eq!(fs::read(other.join("node.exe")).unwrap(), b"other");
        assert_eq!(r.default(), None);
        assert_eq!(snapshot(&r.src()), before, "the original is untouched");
    }

    #[test]
    fn cancelling_before_the_copy_leaves_nothing() {
        let r = Rig::new();
        let cancel = CancelToken::new();
        cancel.cancel();
        let e = adopt(r.home.path(), &r.src(), &fake_deps(), &|_| {}, &cancel).unwrap_err();
        assert!(matches!(e, AdoptError::Cancelled), "{e:?}");
        assert!(!r.tmp().exists() && !r.to(V).exists());
    }

    #[test]
    fn a_copy_that_reports_another_version_is_removed() {
        let r = Rig::new();
        let before = snapshot(&r.src());
        let home = r.home.path().to_path_buf();
        // The source reports 26.13.1; the copy (under the rigg home) claims 9.9.9.
        let deps = AdoptDeps::new(
            move |exe| {
                if exe.starts_with(&home) {
                    Ok("v9.9.9".into())
                } else {
                    Ok(format!("v{V}"))
                }
            },
            |_| None,
        );
        let e = adopt(r.home.path(), &r.src(), &deps, &|_| {}, &CancelToken::new()).unwrap_err();
        let AdoptError::Io(m) = e else {
            panic!("expected io, got {e:?}")
        };
        assert_eq!(
            m,
            format!("the copied node.exe reports 9.9.9, expected {V}")
        );
        assert!(!r.tmp().exists());
        assert!(!r.to(V).exists());
        assert_eq!(r.default(), None);
        assert_eq!(snapshot(&r.src()), before);
    }

    #[test]
    fn a_copy_whose_version_cannot_be_read_is_removed() {
        let r = Rig::new();
        let home = r.home.path().to_path_buf();
        let deps = AdoptDeps::new(
            move |exe| {
                if exe.starts_with(&home) {
                    Err("exited with code 1".into())
                } else {
                    Ok(format!("v{V}"))
                }
            },
            |_| None,
        );
        let e = adopt(r.home.path(), &r.src(), &deps, &|_| {}, &CancelToken::new()).unwrap_err();
        assert!(matches!(e, AdoptError::Io(_)), "{e:?}");
        assert!(!r.tmp().exists() && !r.to(V).exists());
    }

    #[test]
    fn a_stale_temp_dir_from_an_earlier_crash_is_replaced() {
        let r = Rig::new();
        write(&r.tmp().join("leftover.txt"), b"old");
        r.adopt().unwrap();
        assert!(!r.to(V).join("leftover.txt").exists());
        assert_eq!(layout(&r.to(V)), layout(&r.src()));
    }

    #[test]
    fn a_link_inside_the_source_is_skipped_with_a_warning() {
        if !cfg!(windows) {
            return;
        }
        let r = Rig::new();
        let outside = r.src_root.path().join("outside");
        write(&outside.join("secret.txt"), b"do not copy");
        let link = r.src().join("linked");
        crate::platform::create_junction(&link, &outside).unwrap();
        let before = snapshot(&outside);

        let p = plan(r.home.path(), &r.src(), &fake_deps()).unwrap();
        assert_eq!(p.warnings.len(), 1, "{:?}", p.warnings);
        assert!(p.warnings[0].starts_with("skipped 1 link inside the folder: "));
        assert!(p.warnings[0].contains("linked"));
        assert_eq!(p.files, 5, "files behind the link are not counted");

        let warns = RefCell::new(Vec::new());
        let out = adopt(
            r.home.path(),
            &r.src(),
            &fake_deps(),
            &|e| {
                if let AdoptProgress::Warn(w) = e {
                    warns.borrow_mut().push(w)
                }
            },
            &CancelToken::new(),
        );
        crate::platform::remove_junction(&link).unwrap();
        out.unwrap();
        assert_eq!(warns.into_inner(), p.warnings);
        assert!(!r.to(V).join("linked").exists(), "the link is not copied");
        assert!(!r.to(V).join("linked").join("secret.txt").exists());
        assert_eq!(
            snapshot(&outside),
            before,
            "never followed out of the source"
        );
    }

    #[test]
    fn shims_are_refreshed_and_a_shim_problem_is_only_a_warning() {
        let r = Rig::new();
        let shim = r.src_root.path().join(shims::SHIM_SOURCE_NAME);
        write(&shim, b"shim");
        let out = adopt(
            r.home.path(),
            &r.src(),
            &fake_deps().with_shim_source(Some(shim)),
            &|_| {},
            &CancelToken::new(),
        );
        out.unwrap();
        assert!(
            r.home
                .path()
                .join("bin")
                .join(shims::shim_file_name("node"))
                .is_file()
        );

        let r = Rig::new();
        let warns = RefCell::new(Vec::new());
        let missing = r.src_root.path().join("no-such-shim");
        adopt(
            r.home.path(),
            &r.src(),
            &fake_deps().with_shim_source(Some(missing)),
            &|e| {
                if let AdoptProgress::Warn(w) = e {
                    warns.borrow_mut().push(w)
                }
            },
            &CancelToken::new(),
        )
        .unwrap();
        let warns = warns.into_inner();
        assert!(
            warns
                .iter()
                .any(|w| w.starts_with("could not put rigg's files in place: ")),
            "{warns:?}"
        );
        assert!(r.to(V).join("node.exe").is_file());
    }

    #[test]
    fn plan_and_result_serialize_as_camel_case_json() {
        let r = Rig::new();
        let p = plan(r.home.path(), &r.src(), &fake_deps()).unwrap();
        let v = serde_json::to_value(&p).unwrap();
        let obj = v.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "alreadyInstalled",
                "bytes",
                "files",
                "from",
                "to",
                "version",
                "warnings",
                "willSetDefault"
            ]
        );
        assert_eq!(v["version"], V);
        assert_eq!(v["from"], p.from.to_string_lossy().as_ref());
        assert_eq!(v["files"], 5);
        let done = r.adopt().unwrap();
        let v = serde_json::to_value(&done).unwrap();
        assert_eq!(v["alreadyInstalled"], false);
        assert_eq!(v["setAsDefault"], true);
        assert_eq!(v["version"], V);
    }

    #[test]
    fn error_messages_are_the_bare_message() {
        assert_eq!(AdoptError::InvalidPath("a".into()).to_string(), "a");
        assert_eq!(AdoptError::Io("b".into()).to_string(), "b");
        assert_eq!(AdoptError::Cancelled.to_string(), "cancelled");
    }

    /// Plans (never copies) against the Node on this machine. Run by hand:
    /// `cargo test -p rigg-core real_machine_adopt_plan -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_machine_adopt_plan() {
        let Some(exe) = ["C:\\Program Files\\nodejs\\node.exe"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        else {
            eprintln!("skipped: no Node.js in Program Files");
            return;
        };
        let home = tempfile::tempdir().unwrap();
        let p = plan(home.path(), &exe, &AdoptDeps::real()).unwrap();
        println!("{p:#?}");
        assert!(p.bytes > 0 && p.files > 0);
        assert!(parse_node_version(&format!("v{}", p.version)).is_some());
        assert!(
            !home.path().join("versions").exists(),
            "planning writes nothing"
        );
    }
}
