//! State-changing actions shared by the CLI and the app's job queue (`rigg_core::jobs`).
//!
//! Everything here is keyed by an explicit rigg home (never the `RIGG_HOME` environment
//! variable), so tests and the job queue work in a temporary directory. The CLI passes
//! `paths::home()`.
//!
//! Failures that the UI wants to tell apart from plain core errors are [`OpError`]s; their
//! messages are the exact sentences the CLI prints.

use crate::install::{
    self, CancelToken, DownloadOptions, InstalledVersion, NODE_DIST_URL, NodeRelease, Progress,
};
use crate::{Tool, config, platform, resolve, shims};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How long a cached release index counts as fresh.
pub const INDEX_MAX_AGE: Duration = Duration::from_secs(3600);

/// A failed action.
#[derive(Debug, thiserror::Error)]
pub enum OpError {
    /// The spec matches no installed version (lists what is installed).
    #[error("node {spec} is not installed. Installed versions: {}", list_versions(.have))]
    NotInstalled { spec: String, have: Vec<String> },
    /// The spec matches no installed version (suggests the install command).
    #[error("node {spec} is not installed. Run: {hint}")]
    NotInstalledHint { spec: String, hint: String },
    #[error(
        "node v{version} is the global default. Set another default first (rigg default node <version>) or pass --force"
    )]
    IsDefault { version: String },
    #[error("{0}")]
    InvalidSpec(String),
    #[error("could not fetch the release index: {0}")]
    IndexFetch(String),
    #[error(transparent)]
    Core(#[from] crate::Error),
}

impl OpError {
    pub fn is_cancelled(&self) -> bool {
        matches!(self, OpError::Core(crate::Error::Cancelled))
    }
}

fn list_versions(have: &[String]) -> String {
    if have.is_empty() {
        "none".to_string()
    } else {
        have.iter()
            .map(|v| format!("v{v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Where and how actions run.
#[derive(Clone)]
pub struct Env {
    pub home: PathBuf,
    /// Base URL of the Node.js distribution (a mirror in tests).
    pub dist_url: String,
    /// Architecture token of the archive to install (`x64`, `arm64`).
    pub arch: String,
    pub download: DownloadOptions,
    /// The `rigg-shim` binary to copy into `bin\` after an install (`None`: leave shims alone).
    pub shim_source: Option<PathBuf>,
    /// What adopt needs from the machine (running `node --version`, free disk space).
    pub adopt_deps: crate::adopt::AdoptDeps,
    /// Runs npm for the global-package actions (a fake in tests).
    pub npm: Arc<dyn crate::globals::NpmRunner>,
    /// The PC a `move` job works on. `None` (the default): it cannot move anything.
    pub machine: Option<Arc<dyn crate::movein::Machine>>,
    pub(crate) verify: Arc<install::SignatureCheck>,
}

impl Env {
    /// The real distribution, host architecture and OpenPGP verification.
    pub fn new(home: PathBuf) -> Env {
        Env {
            home,
            dist_url: NODE_DIST_URL.to_string(),
            arch: install::host_node_arch().to_string(),
            download: DownloadOptions::default(),
            shim_source: None,
            adopt_deps: crate::adopt::AdoptDeps::real(),
            npm: Arc::new(crate::globals::RealNpmRunner::default()),
            machine: None,
            verify: Arc::new(install::verify::verify_node_signature),
        }
    }

    fn config_file(&self) -> PathBuf {
        self.home.join("config.toml")
    }

    fn cache_dir(&self) -> PathBuf {
        self.home.join("cache")
    }

    /// `versions\node\<version>`; an error when `version` is not a plain folder name.
    fn version_dir(&self, version: &str) -> crate::Result<PathBuf> {
        crate::paths::version_dir_in(&self.home, Tool::Node, version)
    }
}

// ---------------------------------------------------------------- installed versions

/// Installed Node versions, newest first.
pub fn installed_sorted(home: &Path) -> crate::Result<Vec<String>> {
    let mut v = crate::paths::installed_versions_in(home, Tool::Node)?;
    v.sort_by(
        |a, b| match (semver::Version::parse(a), semver::Version::parse(b)) {
            (Ok(x), Ok(y)) => y.cmp(&x),
            _ => b.cmp(a),
        },
    );
    Ok(v)
}

/// Match `spec` against installed versions, aliases included (via the cached release index,
/// never the network).
pub fn match_installed(home: &Path, spec: &str, installed: &[String]) -> Option<String> {
    resolve::match_installed_cached_in(Some(&home.join("cache")), spec, installed)
}

/// The global default: its configured spec and the installed version it matches.
pub fn global_default(
    home: &Path,
    installed: &[String],
) -> crate::Result<Option<(String, Option<String>)>> {
    let cfg = home.join("config.toml");
    Ok(config::get_default(&cfg, Tool::Node)?.map(|spec| {
        let m = match_installed(home, &spec, installed);
        (spec, m)
    }))
}

// ---------------------------------------------------------------- release index

pub struct LoadedIndex {
    pub releases: Vec<NodeRelease>,
    /// Something worth telling the user (e.g. "offline, using cached copy").
    pub note: Option<String>,
}

fn read_cached(path: &Path) -> Option<(Vec<NodeRelease>, Duration)> {
    let meta = std::fs::metadata(path).ok()?;
    let body = std::fs::read(path).ok()?;
    let releases = install::index::parse_index(&body).ok()?;
    let age = SystemTime::now()
        .duration_since(meta.modified().ok()?)
        .unwrap_or_default();
    Some((releases, age))
}

/// The release index: the cache (`<home>\cache\index.json`) when younger than `max_age`,
/// otherwise fetched from `dist_url` (and cached). Offline with a cached copy: that copy plus
/// a note. `on_fetch` runs just before a network fetch starts.
pub fn load_index(
    home: &Path,
    dist_url: &str,
    max_age: Duration,
    on_fetch: &mut dyn FnMut(),
) -> Result<LoadedIndex, OpError> {
    let path = home.join("cache").join("index.json");
    let cached = read_cached(&path);
    if let Some((releases, age)) = &cached
        && *age < max_age
    {
        return Ok(LoadedIndex {
            releases: releases.clone(),
            note: None,
        });
    }
    on_fetch();
    let fetched = install::http::get_bytes(
        &install::http::agent(),
        &format!("{}/index.json", dist_url.trim_end_matches('/')),
        16 * 1024 * 1024,
    )
    .and_then(|body| {
        let releases = install::index::parse_index(&body)?;
        Ok((body, releases))
    });
    match fetched {
        Ok((body, releases)) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if std::fs::write(&path, body).is_ok()
                && let Some(dir) = path.parent()
            {
                // Older builds also cached the index as `node-index.json`; one copy is enough.
                let _ = std::fs::remove_file(dir.join("node-index.json"));
            }
            Ok(LoadedIndex {
                releases,
                note: None,
            })
        }
        Err(e) => match cached {
            Some((releases, age)) => Ok(LoadedIndex {
                releases,
                note: Some(format!(
                    "could not refresh the release index ({e}); using the cached copy from {} min ago",
                    age.as_secs() / 60
                )),
            }),
            None => Err(OpError::IndexFetch(e.to_string())),
        },
    }
}

// ---------------------------------------------------------------- install

fn is_exact(spec: &str) -> bool {
    let parts: Vec<&str> = spec.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// What installing a spec would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    /// Exact version (no `v`).
    pub version: String,
    pub already_installed: bool,
}

/// Resolve `spec` to an exact version. An exact version already on disk needs no network at
/// all; otherwise the index is loaded ([`load_index`]; `on_fetch` runs before a fetch, `note`
/// receives a warning such as "using the cached copy").
pub fn plan_install(
    env: &Env,
    spec: &str,
    on_fetch: &mut dyn FnMut(),
    note: &mut dyn FnMut(&str),
) -> Result<InstallPlan, OpError> {
    let norm = resolve::normalize_spec(spec).unwrap_or_else(|| spec.trim().to_string());
    if is_exact(&norm) && env.version_dir(&norm)?.is_dir() {
        return Ok(InstallPlan {
            version: norm,
            already_installed: true,
        });
    }
    let loaded = load_index(&env.home, &env.dist_url, INDEX_MAX_AGE, on_fetch)?;
    if let Some(n) = &loaded.note {
        note(n);
    }
    let artifact = format!("win-{}-zip", env.arch);
    let candidates: Vec<NodeRelease> = loaded
        .releases
        .into_iter()
        .filter(|r| r.has_file(&artifact))
        .collect();
    let release = install::resolve_spec(&norm, &candidates)?;
    let version = release.bare_version().to_string();
    // The version comes from the release index (a download): check before it is a path.
    let already_installed = env.version_dir(&version)?.is_dir();
    Ok(InstallPlan {
        version,
        already_installed,
    })
}

#[derive(Debug, Clone)]
pub struct InstallOutcome {
    pub version: String,
    pub dir: PathBuf,
    pub already_installed: bool,
}

/// Carry out a plan: download, verify and extract (nothing when already installed).
pub fn install_planned(
    env: &Env,
    plan: &InstallPlan,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> crate::Result<InstallOutcome> {
    cancel.check()?;
    // A plan is a plain struct: its version is checked again here.
    let dir = env.version_dir(&plan.version)?;
    if plan.already_installed {
        return Ok(InstallOutcome {
            version: plan.version.clone(),
            dir,
            already_installed: true,
        });
    }
    let done: InstalledVersion = install::install_node_cancellable(
        &env.dist_url,
        &env.arch,
        &plan.version,
        &env.home,
        env.download,
        &*env.verify,
        cancel,
        progress,
    )?;
    Ok(InstallOutcome {
        version: done.version,
        dir: done.dir,
        already_installed: false,
    })
}

/// [`plan_install`] then [`install_planned`].
pub fn install_spec(
    env: &Env,
    spec: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
    note: &mut dyn FnMut(&str),
) -> Result<InstallOutcome, OpError> {
    let plan = plan_install(env, spec, &mut || {}, note)?;
    Ok(install_planned(env, &plan, cancel, progress)?)
}

/// After an install: make sure a global default exists (returns `true` when this call set it)
/// and, given a shim binary, that the shims are in place. A shim failure only calls `warn`.
pub fn after_install(
    env: &Env,
    version: &str,
    warn: &mut dyn FnMut(String),
) -> crate::Result<bool> {
    let cfg = env.config_file();
    let mut set = false;
    if config::get_default(&cfg, Tool::Node)?.is_none() {
        config::set_default(&cfg, Tool::Node, version)?;
        set = true;
    }
    if let Some(src) = &env.shim_source
        && let Err(e) = shims::install(src, &crate::paths::shims_dir_in(&env.home))
    {
        warn(format!("could not put rigg's files in place: {e}"));
    } else if let Some(src) = &env.shim_source {
        match crate::globals::refresh_bins(&env.home, version, Some(src)) {
            Ok(r) => r.warnings.into_iter().for_each(&mut *warn),
            Err(e) => warn(format!(
                "could not update the commands of your global packages: {e}"
            )),
        }
    }
    Ok(set)
}

/// After an uninstall: drop the bin shims that only the removed version provided. A problem
/// only calls `warn`.
pub fn after_uninstall(env: &Env, warn: &mut dyn FnMut(String)) {
    if !shims::wanted(&env.home)
        && let Err(e) = shims::remove_all(&crate::paths::shims_dir_in(&env.home))
    {
        warn(format!("could not remove rigg's node files: {e}"));
    }
    if let Err(e) = crate::globals::sync_shims(&env.home, env.shim_source.as_deref()) {
        warn(format!(
            "could not update the commands of your global packages: {e}"
        ));
    }
}

// ---------------------------------------------------------------- uninstall / default / pin

/// Remove a version directory without ever recursing through a junction.
pub(crate) fn remove_version_dir(dir: &Path) -> crate::Result<()> {
    let io = |source| crate::Error::Io {
        path: dir.to_path_buf(),
        source,
    };
    let meta = std::fs::symlink_metadata(dir).map_err(io)?;
    if platform::read_junction_target(dir).is_ok() {
        platform::remove_junction(dir)?;
    } else if meta.file_type().is_symlink() {
        std::fs::remove_dir(dir)
            .or_else(|_| std::fs::remove_file(dir))
            .map_err(io)?;
    } else {
        std::fs::remove_dir_all(dir).map_err(io)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstalled {
    pub version: String,
    pub cleared_default: bool,
}

/// Uninstall the installed version matching `spec`. The global default is refused unless
/// `force`, in which case it is cleared.
pub fn uninstall_node(home: &Path, spec: &str, force: bool) -> Result<Uninstalled, OpError> {
    let installed = installed_sorted(home)?;
    let Some(version) = match_installed(home, spec, &installed) else {
        return Err(OpError::NotInstalled {
            spec: spec.to_string(),
            have: installed,
        });
    };
    let is_default = global_default(home, &installed)?
        .is_some_and(|(_, m)| m.as_deref() == Some(version.as_str()));
    if is_default && !force {
        return Err(OpError::IsDefault { version });
    }
    remove_version_dir(&crate::paths::version_dir_in(home, Tool::Node, &version)?)?;
    if is_default {
        config::clear_default(&home.join("config.toml"), Tool::Node)?;
    }
    Ok(Uninstalled {
        version,
        cleared_default: is_default,
    })
}

/// Make the installed version matching `spec` the global default; returns that version.
pub fn set_default_node(home: &Path, spec: &str) -> Result<String, OpError> {
    let installed = installed_sorted(home)?;
    let Some(version) = match_installed(home, spec, &installed) else {
        return Err(OpError::NotInstalledHint {
            spec: spec.to_string(),
            hint: install::install_hint("node", spec, false),
        });
    };
    config::set_default(&home.join("config.toml"), Tool::Node, &version)?;
    Ok(version)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub file: PathBuf,
    /// Whether the pinned spec matches an installed version.
    pub installed: bool,
}

/// Write the project pin file for `spec` in `dir` (`rigg use`).
pub fn pin_project(home: &Path, dir: &Path, spec: &str) -> Result<Pinned, OpError> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(OpError::InvalidSpec("missing version spec".into()));
    }
    let file = config::write_node_pin(dir, spec)?;
    let installed = installed_sorted(home)?;
    Ok(Pinned {
        file,
        installed: match_installed(home, spec, &installed).is_some(),
    })
}

// ---------------------------------------------------------------- preview

/// What an install of a spec would pick.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SpecPreview {
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Preview of [`plan_install`] for the UI: uses the cached index whatever its age, and only
/// goes to the network when no index is cached.
pub fn preview_spec(env: &Env, spec: &str) -> SpecPreview {
    let none = |reason: String| SpecPreview {
        version: None,
        reason: Some(reason),
    };
    if spec.trim().is_empty() {
        return none("Enter a version, for example 22 or lts/*".into());
    }
    let norm = resolve::normalize_spec(spec).unwrap_or_else(|| spec.trim().to_string());
    let releases = match resolve::load_cached_index_in(&env.cache_dir()) {
        Some(r) => r,
        None => match load_index(&env.home, &env.dist_url, INDEX_MAX_AGE, &mut || {}) {
            Ok(l) => l.releases,
            Err(e) => return none(e.to_string()),
        },
    };
    let artifact = format!("win-{}-zip", env.arch);
    let candidates: Vec<NodeRelease> = releases
        .into_iter()
        .filter(|r| r.has_file(&artifact))
        .collect();
    match install::resolve_spec(&norm, &candidates) {
        Ok(r) => SpecPreview {
            version: Some(r.bare_version().to_string()),
            reason: None,
        },
        Err(e) => none(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::testutil::{Reply, serve, serve_with};

    fn home() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn fake_install(home: &Path, version: &str) {
        let d = home.join("versions").join("node").join(version);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("node.exe"), b"x").unwrap();
    }

    fn env_for(home: &Path, url: &str) -> Env {
        let mut e = Env::new(home.to_path_buf());
        e.dist_url = url.to_string();
        e.arch = "x64".into();
        e
    }

    const INDEX: &str = r#"[
      {"version":"v24.12.0","date":"2025-12-01","files":["win-x64-zip"],"lts":"Krypton"},
      {"version":"v22.12.0","date":"2025-01-01","files":["win-x64-zip"],"lts":"Jod"},
      {"version":"v21.0.0","date":"2023-01-01","files":["linux-x64"],"lts":false}
    ]"#;

    fn seed_index(home: &Path) {
        let dir = home.join("cache");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.json"), INDEX).unwrap();
    }

    const DEAD: &str = "http://127.0.0.1:1";

    #[test]
    fn installed_versions_sort_newest_first() {
        let h = home();
        for v in ["20.1.0", "22.12.0", "9.0.0"] {
            fake_install(h.path(), v);
        }
        assert_eq!(
            installed_sorted(h.path()).unwrap(),
            vec!["22.12.0", "20.1.0", "9.0.0"]
        );
        assert!(installed_sorted(&h.path().join("nope")).unwrap().is_empty());
    }

    #[test]
    fn installed_sort_tolerates_non_semver_names() {
        let h = home();
        for v in ["junk", "1.0.0"] {
            fake_install(h.path(), v);
        }
        assert_eq!(installed_sorted(h.path()).unwrap().len(), 2);
    }

    #[test]
    fn uninstall_removes_the_version_and_refuses_the_default() {
        let h = home();
        fake_install(h.path(), "22.12.0");
        fake_install(h.path(), "24.12.0");
        config::set_default(&h.path().join("config.toml"), Tool::Node, "22.12.0").unwrap();

        let err = uninstall_node(h.path(), "22", false).unwrap_err();
        assert!(matches!(err, OpError::IsDefault { ref version } if version == "22.12.0"));
        assert!(err.to_string().contains("--force"));
        assert!(h.path().join("versions/node/22.12.0").is_dir());

        let u = uninstall_node(h.path(), "24", false).unwrap();
        assert_eq!(
            u,
            Uninstalled {
                version: "24.12.0".into(),
                cleared_default: false
            }
        );
        assert!(!h.path().join("versions/node/24.12.0").exists());

        let u = uninstall_node(h.path(), "22.12.0", true).unwrap();
        assert!(u.cleared_default);
        assert_eq!(
            config::get_default(&h.path().join("config.toml"), Tool::Node).unwrap(),
            None
        );
    }

    #[test]
    fn uninstall_of_a_missing_version_lists_what_is_installed() {
        let h = home();
        let err = uninstall_node(h.path(), "20", false).unwrap_err();
        assert_eq!(
            err.to_string(),
            "node 20 is not installed. Installed versions: none"
        );
        fake_install(h.path(), "24.12.0");
        fake_install(h.path(), "22.12.0");
        assert_eq!(
            uninstall_node(h.path(), "20", false)
                .unwrap_err()
                .to_string(),
            "node 20 is not installed. Installed versions: v24.12.0, v22.12.0"
        );
    }

    #[test]
    fn uninstall_matches_aliases_through_the_cached_index() {
        let h = home();
        seed_index(h.path());
        fake_install(h.path(), "22.12.0");
        fake_install(h.path(), "24.12.0");
        let u = uninstall_node(h.path(), "lts/jod", false).unwrap();
        assert_eq!(u.version, "22.12.0");
    }

    #[test]
    fn set_default_writes_the_config_or_suggests_the_install() {
        let h = home();
        fake_install(h.path(), "22.12.0");
        assert_eq!(set_default_node(h.path(), "22").unwrap(), "22.12.0");
        assert_eq!(
            config::get_default(&h.path().join("config.toml"), Tool::Node)
                .unwrap()
                .as_deref(),
            Some("22.12.0")
        );
        let err = set_default_node(h.path(), "24").unwrap_err();
        assert_eq!(
            err.to_string(),
            "node 24 is not installed. Run: rigg install node 24"
        );
        assert!(matches!(err, OpError::NotInstalledHint { .. }));
    }

    #[test]
    fn pin_project_writes_the_file_and_reports_whether_it_is_installed() {
        let h = home();
        let proj = home();
        fake_install(h.path(), "22.12.0");
        let p = pin_project(h.path(), proj.path(), " 22 ").unwrap();
        assert_eq!(p.file, proj.path().join(".node-version"));
        assert!(p.installed);
        assert_eq!(std::fs::read_to_string(&p.file).unwrap(), "22\n");
        let p = pin_project(h.path(), proj.path(), "18").unwrap();
        assert!(!p.installed);
        // An existing .nvmrc wins.
        std::fs::write(proj.path().join(".nvmrc"), "1\n").unwrap();
        let p = pin_project(h.path(), proj.path(), "20").unwrap();
        assert_eq!(p.file, proj.path().join(".nvmrc"));
        assert!(matches!(
            pin_project(h.path(), proj.path(), "  ").unwrap_err(),
            OpError::InvalidSpec(_)
        ));
        let missing = proj.path().join("gone");
        assert!(matches!(
            pin_project(h.path(), &missing, "22").unwrap_err(),
            OpError::Core(crate::Error::Io { .. })
        ));
    }

    #[test]
    fn global_default_reports_spec_and_matching_version() {
        let h = home();
        assert!(global_default(h.path(), &[]).unwrap().is_none());
        fake_install(h.path(), "22.12.0");
        config::set_default(&h.path().join("config.toml"), Tool::Node, "22").unwrap();
        let installed = installed_sorted(h.path()).unwrap();
        assert_eq!(
            global_default(h.path(), &installed).unwrap(),
            Some(("22".into(), Some("22.12.0".into())))
        );
    }

    // ------------------------------------------------------------ index and plans

    #[test]
    fn a_fresh_cached_index_is_used_without_the_network() {
        let h = home();
        seed_index(h.path());
        let mut fetched = false;
        let l = load_index(h.path(), DEAD, INDEX_MAX_AGE, &mut || fetched = true).unwrap();
        assert_eq!(l.releases.len(), 3);
        assert!(l.note.is_none());
        assert!(!fetched);
    }

    #[test]
    fn a_missing_index_is_fetched_and_cached() {
        let h = home();
        let srv = serve(
            vec![("/index.json".into(), INDEX.as_bytes().to_vec())],
            true,
        );
        let mut fetched = false;
        let l = load_index(
            h.path(),
            &format!("{}/", srv.url),
            INDEX_MAX_AGE,
            &mut || fetched = true,
        )
        .unwrap();
        assert!(fetched);
        assert_eq!(l.releases.len(), 3);
        assert!(h.path().join("cache/index.json").is_file());
        // The legacy copy is removed on a successful fetch.
        std::fs::write(h.path().join("cache/node-index.json"), "[]").unwrap();
        load_index(h.path(), &srv.url, Duration::ZERO, &mut || {}).unwrap();
        assert!(!h.path().join("cache/node-index.json").exists());
    }

    #[test]
    fn a_stale_index_falls_back_to_the_cache_with_a_note() {
        let h = home();
        seed_index(h.path());
        let l = load_index(h.path(), DEAD, Duration::ZERO, &mut || {}).unwrap();
        assert_eq!(l.releases.len(), 3);
        let note = l.note.unwrap();
        assert!(
            note.starts_with("could not refresh the release index ("),
            "{note}"
        );
        assert!(
            note.contains("using the cached copy from 0 min ago"),
            "{note}"
        );
    }

    #[test]
    fn no_index_and_no_network_is_an_index_fetch_error() {
        let h = home();
        let err = load_index(h.path(), DEAD, INDEX_MAX_AGE, &mut || {})
            .err()
            .unwrap();
        assert!(
            err.to_string()
                .starts_with("could not fetch the release index: "),
            "{err}"
        );
        assert!(matches!(err, OpError::IndexFetch(_)));
        // A body that is not an index is an error too, and is not cached.
        let srv = serve_with(|_| Reply::bytes(b"not json".to_vec()));
        assert!(load_index(h.path(), &srv.url, INDEX_MAX_AGE, &mut || {}).is_err());
        assert!(!h.path().join("cache/index.json").exists());
    }

    #[test]
    fn plan_install_resolves_through_the_index() {
        let h = home();
        seed_index(h.path());
        let env = env_for(h.path(), DEAD);
        let mut notes = vec![];
        let plan = plan_install(&env, "lts/*", &mut || {}, &mut |n| {
            notes.push(n.to_string())
        })
        .unwrap();
        assert_eq!(
            plan,
            InstallPlan {
                version: "24.12.0".into(),
                already_installed: false
            }
        );
        assert!(notes.is_empty());
        fake_install(h.path(), "22.12.0");
        let plan = plan_install(&env, "22", &mut || {}, &mut |_| {}).unwrap();
        assert!(plan.already_installed);
        // A release without a zip for this arch is not a candidate.
        let err = plan_install(&env, "21", &mut || {}, &mut |_| {}).unwrap_err();
        assert!(
            matches!(err, OpError::Core(crate::Error::Resolve(_))),
            "{err}"
        );
    }

    #[test]
    fn a_release_index_cannot_name_a_version_that_leaves_the_versions_folder() {
        let h = home();
        let dir = h.path().join("cache");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("index.json"),
            r#"[{"version":"v..\\..\\evil","date":"2025-01-01","files":["win-x64-zip"],"lts":false},
                {"version":"v../../evil","date":"2025-01-01","files":["win-x64-zip"],"lts":false}]"#,
        )
        .unwrap();
        std::fs::create_dir_all(h.path().join("evil")).unwrap();
        let env = env_for(h.path(), DEAD);
        for spec in [r"..\..\evil", "../../evil"] {
            let err = plan_install(&env, spec, &mut || {}, &mut |_| {}).unwrap_err();
            assert!(
                matches!(err, OpError::Core(crate::Error::InvalidVersion(_))),
                "{spec}: {err}"
            );
        }
    }

    #[test]
    fn a_plan_with_an_escaping_version_is_refused_before_anything_runs() {
        let h = home();
        std::fs::create_dir_all(h.path().join("evil")).unwrap();
        let env = env_for(h.path(), DEAD);
        for v in [r"..\..\evil", "..", "C:\\x"] {
            for already_installed in [true, false] {
                let plan = InstallPlan {
                    version: v.to_string(),
                    already_installed,
                };
                let err =
                    install_planned(&env, &plan, &CancelToken::new(), &mut |_| {}).unwrap_err();
                assert!(matches!(err, crate::Error::InvalidVersion(_)), "{v}: {err}");
            }
        }
        assert!(h.path().join("evil").is_dir());
        assert!(!h.path().join("versions").exists());
    }

    #[test]
    fn an_exact_installed_version_needs_no_index() {
        let h = home();
        fake_install(h.path(), "22.12.0");
        let env = env_for(h.path(), DEAD);
        let plan = plan_install(&env, "v22.12.0", &mut || panic!("no fetch"), &mut |_| {}).unwrap();
        assert!(plan.already_installed);
        assert_eq!(plan.version, "22.12.0");
    }

    #[test]
    fn plan_install_passes_the_offline_note_on() {
        let h = home();
        seed_index(h.path());
        // Make the cache stale by using a zero max age through a very old mtime.
        let idx = h.path().join("cache/index.json");
        let f = std::fs::File::options().write(true).open(&idx).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(7200))
            .unwrap();
        drop(f);
        let env = env_for(h.path(), DEAD);
        let mut notes = vec![];
        let mut fetches = 0;
        plan_install(&env, "22", &mut || fetches += 1, &mut |n| {
            notes.push(n.to_string())
        })
        .unwrap();
        assert_eq!(fetches, 1);
        assert!(
            notes[0].contains("using the cached copy from 120 min ago"),
            "{notes:?}"
        );
    }

    #[test]
    fn install_planned_of_an_installed_version_does_nothing() {
        let h = home();
        fake_install(h.path(), "22.12.0");
        let env = env_for(h.path(), DEAD);
        let plan = InstallPlan {
            version: "22.12.0".into(),
            already_installed: true,
        };
        let out = install_planned(&env, &plan, &CancelToken::new(), &mut |_| {}).unwrap();
        assert!(out.already_installed);
        assert_eq!(out.dir, h.path().join("versions/node/22.12.0"));
        let c = CancelToken::new();
        c.cancel();
        assert!(matches!(
            install_planned(&env, &plan, &c, &mut |_| {}),
            Err(crate::Error::Cancelled)
        ));
        let err = OpError::from(crate::Error::Cancelled);
        assert!(err.is_cancelled());
        assert!(!OpError::InvalidSpec("x".into()).is_cancelled());
    }

    #[test]
    fn install_spec_surfaces_resolution_errors() {
        let h = home();
        seed_index(h.path());
        let env = env_for(h.path(), DEAD);
        let err =
            install_spec(&env, "99", &CancelToken::new(), &mut |_| {}, &mut |_| {}).unwrap_err();
        assert!(err.to_string().contains("no Node.js release matches '99'"));
    }

    // ------------------------------------------------------------ after_install

    #[test]
    fn after_install_sets_a_default_only_when_there_is_none() {
        let h = home();
        let env = env_for(h.path(), DEAD);
        assert!(after_install(&env, "22.12.0", &mut |_| {}).unwrap());
        assert!(!after_install(&env, "24.12.0", &mut |_| {}).unwrap());
        assert_eq!(
            config::get_default(&h.path().join("config.toml"), Tool::Node)
                .unwrap()
                .as_deref(),
            Some("22.12.0")
        );
    }

    #[test]
    fn after_install_copies_shims_or_warns() {
        let h = home();
        let src_dir = home();
        let src = src_dir.path().join(shims::SHIM_SOURCE_NAME);
        std::fs::write(&src, b"shim").unwrap();
        let mut env = env_for(h.path(), DEAD);
        env.shim_source = Some(src);
        let mut warns = vec![];
        after_install(&env, "22.12.0", &mut |w| warns.push(w)).unwrap();
        assert!(warns.is_empty());
        assert!(
            h.path()
                .join("bin")
                .join(shims::shim_file_name("node"))
                .is_file()
        );

        env.shim_source = Some(src_dir.path().join("missing"));
        after_install(&env, "22.12.0", &mut |w| warns.push(w)).unwrap();
        assert!(
            warns[0].starts_with("could not put rigg's files in place: "),
            "{warns:?}"
        );
    }

    #[test]
    fn after_install_and_uninstall_keep_the_bin_shims_in_line() {
        let h = home();
        let src_dir = home();
        let src = src_dir.path().join(shims::SHIM_SOURCE_NAME);
        std::fs::write(&src, b"shim").unwrap();
        let mut env = env_for(h.path(), DEAD);
        env.shim_source = Some(src);
        let pkg = h.path().join("versions/node/22.12.0/node_modules/ts");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"ts","version":"1.0.0","bin":{"tsc":"b/tsc"}}"#,
        )
        .unwrap();
        let mut warns = vec![];
        after_install(&env, "22.12.0", &mut |w| warns.push(w)).unwrap();
        assert!(warns.is_empty(), "{warns:?}");
        let tsc = h.path().join("bin").join(shims::shim_file_name("tsc"));
        assert!(tsc.is_file());
        assert!(
            h.path()
                .join("versions/node/22.12.0/rigg-bins.json")
                .is_file()
        );

        std::fs::remove_dir_all(h.path().join("versions/node/22.12.0")).unwrap();
        after_uninstall(&env, &mut |w| warns.push(w));
        assert!(warns.is_empty(), "{warns:?}");
        assert!(!tsc.exists());

        env.shim_source = Some(src_dir.path().join("missing"));
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            h.path().join("versions/node/22.12.0/rigg-bins.json"),
            r#"{"bins":{"tsc":{"package":"ts","target":"node_modules\\ts\\b\\tsc","kind":"node"}}}"#,
        )
        .unwrap();
        after_uninstall(&env, &mut |w| warns.push(w));
        assert_eq!(warns.len(), 1, "{warns:?}");
    }

    #[test]
    fn node_files_are_there_only_while_rigg_has_a_version() {
        let h = home();
        let src_dir = home();
        let src = src_dir.path().join(shims::SHIM_SOURCE_NAME);
        std::fs::write(&src, b"shim").unwrap();
        let mut env = env_for(h.path(), DEAD);
        env.shim_source = Some(src);
        let node = h.path().join("bin").join(shims::shim_file_name("node"));
        let v1 = h.path().join("versions/node/22.12.0");
        let v2 = h.path().join("versions/node/24.0.0");
        let pkg = v1.join("node_modules/ts");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::create_dir_all(&v2).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"ts","version":"1.0.0","bin":{"tsc":"b/tsc"}}"#,
        )
        .unwrap();
        after_install(&env, "22.12.0", &mut |w| panic!("{w}")).unwrap();
        let tsc = h.path().join("bin").join(shims::shim_file_name("tsc"));
        assert!(node.is_file() && tsc.is_file());

        std::fs::remove_dir_all(&v2).unwrap();
        after_uninstall(&env, &mut |w| panic!("{w}"));
        assert!(node.is_file(), "another version is still there");

        std::fs::remove_dir_all(&v1).unwrap();
        // Even without the shim binary next to rigg, nothing is left behind.
        env.shim_source = None;
        after_uninstall(&env, &mut |w| panic!("{w}"));
        assert!(!node.exists(), "node is left alone again");
        assert!(!tsc.exists(), "no command of a global tool is left");
    }

    // ------------------------------------------------------------ preview

    #[test]
    fn preview_uses_the_cached_index_whatever_its_age() {
        let h = home();
        seed_index(h.path());
        let env = env_for(h.path(), DEAD);
        assert_eq!(
            preview_spec(&env, "lts/*"),
            SpecPreview {
                version: Some("24.12.0".into()),
                reason: None
            }
        );
        assert_eq!(preview_spec(&env, "22").version.as_deref(), Some("22.12.0"));
        assert_eq!(
            preview_spec(&env, ">=20 <23").version.as_deref(),
            Some("22.12.0")
        );
        let none = preview_spec(&env, "99");
        assert_eq!(none.version, None);
        assert!(
            none.reason
                .unwrap()
                .contains("no Node.js release matches '99'")
        );
        let blank = preview_spec(&env, "  ");
        assert!(blank.version.is_none() && blank.reason.is_some());
    }

    #[test]
    fn preview_goes_to_the_network_only_when_nothing_is_cached() {
        let h = home();
        let srv = serve(
            vec![("/index.json".into(), INDEX.as_bytes().to_vec())],
            true,
        );
        let env = env_for(h.path(), &srv.url);
        assert_eq!(preview_spec(&env, "24").version.as_deref(), Some("24.12.0"));
        assert_eq!(srv.count("GET", "/index.json"), 1);
        preview_spec(&env, "22");
        assert_eq!(
            srv.count("GET", "/index.json"),
            1,
            "second call uses the cache"
        );

        let h2 = home();
        let dead = preview_spec(&env_for(h2.path(), DEAD), "22");
        assert!(dead.version.is_none());
        assert!(
            dead.reason
                .unwrap()
                .contains("could not fetch the release index")
        );
    }
}
