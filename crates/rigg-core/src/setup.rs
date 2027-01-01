//! Setting rigg up: the shims directory and the user PATH (`docs/api/setup.md`).
//!
//! Nothing here touches the registry directly. Every PATH read and write goes through a
//! [`PathStore`], file checks go through an injected `exists`, and the process environment
//! through an injected lookup, so tests run against [`MemoryPathStore`] and a temp directory.
//! The CLI and the desktop app use the `real_*` entry points, which wire in the real machine.

use crate::detect::toolchains::{InstallSource, SourceCtx, ToolchainId, classify_install};
use crate::{Error, config, paths, platform, shims};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// ---------------------------------------------------------------------------- the PATH store

/// Where the PATH lives. `RealPathStore` wraps the registry; tests use [`MemoryPathStore`].
pub trait PathStore {
    /// `HKCU\Environment\Path` exactly as stored (`None` when unset).
    fn read_user(&self) -> crate::Result<Option<String>>;
    fn write_user(&self, value: &str) -> crate::Result<()>;
    /// The machine PATH with `%VARS%` expanded (read-only; `None` when unset).
    fn read_machine(&self) -> crate::Result<Option<String>>;
    /// Tell running programs the environment changed (`WM_SETTINGCHANGE`).
    fn broadcast(&self) -> crate::Result<()>;
}

/// The real registry, through `platform::*`.
pub struct RealPathStore;

impl PathStore for RealPathStore {
    fn read_user(&self) -> crate::Result<Option<String>> {
        platform::read_user_path()
    }
    fn write_user(&self, value: &str) -> crate::Result<()> {
        platform::write_user_path(value)
    }
    fn read_machine(&self) -> crate::Result<Option<String>> {
        platform::read_machine_path()
    }
    fn broadcast(&self) -> crate::Result<()> {
        platform::broadcast_env_change()
    }
}

/// An in-memory [`PathStore`] for tests (and dry runs): records writes and broadcasts, and
/// can be told to fail any operation.
#[derive(Default)]
pub struct MemoryPathStore {
    state: Mutex<MemoryState>,
}

#[derive(Default)]
struct MemoryState {
    user: Option<String>,
    machine: Option<String>,
    fail_read_user: bool,
    fail_write_user: bool,
    fail_read_machine: bool,
    fail_broadcast: bool,
    writes: Vec<String>,
    broadcasts: usize,
}

impl MemoryPathStore {
    pub fn new(user: Option<&str>, machine: Option<&str>) -> Self {
        let s = MemoryPathStore::default();
        {
            let mut st = s.state.lock().unwrap();
            st.user = user.map(str::to_string);
            st.machine = machine.map(str::to_string);
        }
        s
    }

    fn with<R>(&self, f: impl FnOnce(&mut MemoryState) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }

    pub fn user(&self) -> Option<String> {
        self.with(|s| s.user.clone())
    }
    /// Change the stored user PATH behind the caller's back (simulates another program).
    pub fn set_user(&self, value: &str) {
        self.with(|s| s.user = Some(value.to_string()));
    }
    /// Every value written with `write_user`, in order.
    pub fn writes(&self) -> Vec<String> {
        self.with(|s| s.writes.clone())
    }
    pub fn broadcasts(&self) -> usize {
        self.with(|s| s.broadcasts)
    }
    pub fn fail_read_user(&self) {
        self.with(|s| s.fail_read_user = true);
    }
    pub fn fail_write_user(&self) {
        self.with(|s| s.fail_write_user = true);
    }
    pub fn fail_read_machine(&self) {
        self.with(|s| s.fail_read_machine = true);
    }
    pub fn fail_broadcast(&self) {
        self.with(|s| s.fail_broadcast = true);
    }
}

fn injected(what: &str) -> Error {
    Error::Detect(format!("injected failure: {what}"))
}

impl PathStore for MemoryPathStore {
    fn read_user(&self) -> crate::Result<Option<String>> {
        self.with(|s| {
            if s.fail_read_user {
                Err(injected("read user PATH"))
            } else {
                Ok(s.user.clone())
            }
        })
    }
    fn write_user(&self, value: &str) -> crate::Result<()> {
        self.with(|s| {
            if s.fail_write_user {
                return Err(injected("write user PATH"));
            }
            s.user = Some(value.to_string());
            s.writes.push(value.to_string());
            Ok(())
        })
    }
    fn read_machine(&self) -> crate::Result<Option<String>> {
        self.with(|s| {
            if s.fail_read_machine {
                Err(injected("read machine PATH"))
            } else {
                Ok(s.machine.clone())
            }
        })
    }
    fn broadcast(&self) -> crate::Result<()> {
        self.with(|s| {
            if s.fail_broadcast {
                return Err(injected("broadcast"));
            }
            s.broadcasts += 1;
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------- environment

/// Everything setup and doctor read from the machine, injectable for tests.
pub struct SetupEnv<'a> {
    pub store: &'a dyn PathStore,
    /// The rigg home (`<home>\bin`, `<home>\config.toml`, ...).
    pub home: &'a Path,
    /// `rigg-shim.exe` next to the running exe, if it exists.
    pub shim_source: Option<&'a Path>,
    /// Does this file exist? (`node.exe` lookups in PATH directories.)
    pub exists: &'a dyn Fn(&Path) -> bool,
    /// The running process's own `PATH`.
    pub process_path: &'a str,
    /// Environment variable lookup (`PATHEXT`, `NVM_HOME`, `RIGG_NODE_VERSION`, ...).
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

impl SetupEnv<'_> {
    pub fn shims_dir(&self) -> PathBuf {
        crate::paths::shims_dir_in(self.home)
    }

    fn env_nonempty(&self, key: &str) -> Option<String> {
        (self.env)(key).filter(|v| !v.is_empty())
    }
}

/// Run `f` against the real machine: the real registry, home, filesystem and environment.
/// In developer mode "the machine" is the sandbox: its `machine.json` is the registry.
pub fn with_real_env<R>(f: impl FnOnce(&SetupEnv<'_>) -> R) -> Result<R, SetupError> {
    let home = paths::home()?;
    let src = shims::shim_source().ok();
    let process_path = std::env::var("PATH").unwrap_or_default();
    let sandbox = crate::sandbox::active().map(crate::sandbox::SandboxStore);
    let env = SetupEnv {
        store: match &sandbox {
            Some(store) => store,
            None => &RealPathStore,
        },
        home: &home,
        shim_source: src.as_deref(),
        exists: &|p| p.is_file(),
        process_path: &process_path,
        env: &|k| std::env::var(k).ok(),
    };
    Ok(f(&env))
}

// ---------------------------------------------------------------------------- wire types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SetupState {
    /// The shims dir is not on the user PATH.
    NotSetUp,
    /// On the user PATH, but a shim is missing or outdated (or cannot be checked).
    NeedsRepair,
    /// On the user PATH and every shim is up to date.
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShimPlanAction {
    Create,
    Update,
    /// There, and it should not be: rigg has no Node.js version to run.
    Remove,
    UpToDate,
}

impl From<shims::ShimAction> for ShimPlanAction {
    fn from(a: shims::ShimAction) -> Self {
        match a {
            shims::ShimAction::Created => ShimPlanAction::Create,
            shims::ShimAction::Updated => ShimPlanAction::Update,
            shims::ShimAction::UpToDate => ShimPlanAction::UpToDate,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShimStatus {
    pub name: String,
    pub action: ShimPlanAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPathPreview {
    /// `HKCU\Environment\Path` as stored (empty when unset).
    pub current: String,
    /// After `apply_setup` (== `current` when nothing is to do).
    pub proposed: String,
    /// After `undo_setup` (== `current` when the shims dir is not on it).
    pub after_undo: String,
    pub on_user_path: bool,
    /// The shims dir is the first user PATH entry.
    pub first: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShadowScope {
    Machine,
    User,
}

/// A `node.exe` that a new terminal would find before rigg's shims.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shadow {
    pub toolchain: ToolchainId,
    pub dir: String,
    pub scope: ShadowScope,
    pub source: InstallSource,
    pub fix: String,
    /// `fix` once the install has been adopted into rigg (no "after adopting" hint).
    pub fix_adopted: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    pub state: SetupState,
    pub shims_dir: String,
    pub shim_source: Option<String>,
    pub shims: Vec<ShimStatus>,
    pub user_path: UserPathPreview,
    /// The shims dir is on this process's own PATH (false until it restarts after setup).
    pub in_this_process: bool,
    pub shadowed_by: Vec<Shadow>,
    /// `config.toml` `[defaults]`, e.g. `{ "node": "22.24.0" }`.
    pub configured_defaults: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupResult {
    pub status: SetupStatus,
    pub shims_written: Vec<String>,
    pub path_changed: bool,
    pub broadcast: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SetupErrorCode {
    /// The registry PATH is not what the caller previewed.
    StalePreview,
    /// `rigg-shim.exe` was not found next to the running exe.
    NoShimSource,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetupError {
    pub code: SetupErrorCode,
    /// Root cause first.
    pub message: String,
    pub hint: Option<String>,
}

impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SetupError {}

impl From<Error> for SetupError {
    fn from(e: Error) -> Self {
        SetupError {
            code: SetupErrorCode::Io,
            message: e.to_string(),
            hint: None,
        }
    }
}

// ---------------------------------------------------------------------------- pure helpers

fn under(path: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let (p, d) = (norm(path), norm(dir));
    let d = d.trim_end_matches('\\');
    !d.is_empty() && p.starts_with(d) && p[d.len()..].starts_with('\\')
}

fn entries(path: &str) -> impl Iterator<Item = &str> {
    path.split(';').filter(|e| !e.trim().is_empty())
}

fn first_entry_is(path: &str, dir: &str) -> bool {
    entries(path)
        .next()
        .is_some_and(|e| platform::path_entries_equal(e, dir))
}

fn remove_clause(dir: &str, scope: ShadowScope) -> String {
    match scope {
        ShadowScope::Machine => format!("remove {dir} from the system PATH (needs admin)"),
        ShadowScope::User => format!("remove {dir} from the user PATH"),
    }
}

/// The fix sentence for a shadow whose install has already been adopted into rigg.
fn fix_adopted_sentence(source: InstallSource, dir: &str, scope: ShadowScope) -> String {
    match source {
        InstallSource::NodeInstaller => format!(
            "Uninstall Node.js from Windows Settings > Apps, or {}.",
            remove_clause(dir, scope)
        ),
        _ => fix_sentence(source, dir, scope),
    }
}

fn fix_sentence(source: InstallSource, dir: &str, scope: ShadowScope) -> String {
    let remove = remove_clause(dir, scope);
    match source {
        InstallSource::NodeInstaller => format!(
            "Uninstall Node.js from Windows Settings > Apps (after adopting it into rigg), or {remove}."
        ),
        InstallSource::NvmWindows => {
            format!("Uninstall nvm-windows (after adopting its versions into rigg), or {remove}.")
        }
        _ => format!("Uninstall the Node.js that lives there, or {remove}."),
    }
}

/// Every directory before `shims_dir` in a new terminal's PATH (machine entries, then the
/// user entries) that holds a `node.exe`, in PATH order. Directories under `rigg_home` never
/// count, and each directory is reported once.
pub fn find_shadows(
    machine_path: &str,
    user_path: &str,
    shims_dir: &str,
    rigg_home: &Path,
    exists: &dyn Fn(&Path) -> bool,
    ctx: &SourceCtx<'_>,
) -> Vec<Shadow> {
    let node = shims::shim_file_name("node");
    let mut out: Vec<Shadow> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    let walk = entries(machine_path)
        .map(|e| (e, ShadowScope::Machine))
        .chain(entries(user_path).map(|e| (e, ShadowScope::User)));
    for (entry, scope) in walk {
        if platform::path_entries_equal(entry, shims_dir) {
            break;
        }
        let dir = entry.trim().trim_matches('"');
        if seen.iter().any(|s| platform::path_entries_equal(s, dir)) {
            continue;
        }
        seen.push(dir);
        let dir_path = Path::new(dir);
        if under(dir_path, rigg_home) || !exists(&dir_path.join(&node)) {
            continue;
        }
        let exe = dir_path.join(&node);
        let source = classify_install(ToolchainId::Node, &exe.to_string_lossy(), ctx);
        out.push(Shadow {
            toolchain: ToolchainId::Node,
            dir: dir.to_string(),
            scope,
            source,
            fix: fix_sentence(source, dir, scope),
            fix_adopted: fix_adopted_sentence(source, dir, scope),
        });
    }
    out
}

/// [`find_shadows`] against the store's machine PATH and the given user PATH, with the source
/// context taken from `env`. Shared by [`status`] and the doctor's shadowing check.
pub(crate) fn shadows_for(env: &SetupEnv<'_>, user_path: &str) -> Vec<Shadow> {
    let dir = env.shims_dir();
    let machine = env.store.read_machine().ok().flatten().unwrap_or_default();
    let nvm_home = env.env_nonempty("NVM_HOME");
    let nvm_symlink = env.env_nonempty("NVM_SYMLINK");
    let home_str = env.home.to_string_lossy();
    let ctx = SourceCtx {
        rigg_home: Some(&home_str),
        nvm_home: nvm_home.as_deref(),
        nvm_symlink: nvm_symlink.as_deref(),
    };
    // Installers write entries such as `%NVM_SYMLINK%`.
    let expand = |path: &str| crate::sandbox::expand(path, &|name| (env.env)(name));
    find_shadows(
        &expand(&machine),
        &expand(user_path),
        &dir.to_string_lossy(),
        env.home,
        env.exists,
        &ctx,
    )
}

/// `config.toml` `[defaults]` entries for known toolchains. A missing or broken file gives an
/// empty map (the doctor's config check reports the details).
pub fn configured_defaults(home: &Path) -> BTreeMap<String, String> {
    let Ok(table) = config::read_table(&home.join("config.toml")) else {
        return BTreeMap::new();
    };
    let Some(defaults) = table.get("defaults").and_then(|d| d.as_table()) else {
        return BTreeMap::new();
    };
    ToolchainId::ALL
        .iter()
        .filter_map(|t| {
            defaults
                .get(t.id())
                .and_then(|v| v.as_str())
                .map(|v| (t.id().to_string(), v.to_string()))
        })
        .collect()
}

// ---------------------------------------------------------------------------- operations

fn no_shim_source() -> SetupError {
    SetupError {
        code: SetupErrorCode::NoShimSource,
        message: format!("{} was not found next to rigg", shims::SHIM_SOURCE_NAME),
        hint: Some(shims::MISSING_SOURCE_HINT.into()),
    }
}

pub(crate) fn read_user(env: &SetupEnv<'_>) -> Result<String, SetupError> {
    Ok(env.store.read_user()?.unwrap_or_default())
}

/// What `apply_setup` would change, and where rigg stands. Read-only.
pub fn status(env: &SetupEnv<'_>) -> Result<SetupStatus, SetupError> {
    let dir = env.shims_dir();
    let dir_str = dir.to_string_lossy().into_owned();
    let current = read_user(env)?;

    let wanted = shims::wanted(env.home);
    let shim_list: Vec<ShimStatus> = match env.shim_source {
        _ if !wanted => shims::SHIM_TOOLS
            .iter()
            .map(|t| shims::shim_file_name(t))
            .filter(|name| (env.exists)(&dir.join(name)))
            .map(|name| ShimStatus {
                name,
                action: ShimPlanAction::Remove,
            })
            .collect(),
        Some(src) => shims::plan(src, &dir)?
            .into_iter()
            .map(|(name, a)| ShimStatus {
                name,
                action: a.into(),
            })
            .collect(),
        // Without the source nothing can be compared: a missing file is created, a present
        // one is assumed current (and the state still cannot be `ready`).
        None => shims::SHIM_TOOLS
            .iter()
            .map(|t| {
                let name = shims::shim_file_name(t);
                let action = if (env.exists)(&dir.join(&name)) {
                    ShimPlanAction::UpToDate
                } else {
                    ShimPlanAction::Create
                };
                ShimStatus { name, action }
            })
            .collect(),
    };

    let on_user_path = platform::path_contains(&current, &dir_str);
    let proposed = platform::prepend_path_entry(&current, &dir_str);
    let after_undo = platform::remove_path_entry(&current, &dir_str);
    let state = if !on_user_path {
        SetupState::NotSetUp
    } else if (wanted && env.shim_source.is_none())
        || shim_list
            .iter()
            .any(|s| s.action != ShimPlanAction::UpToDate)
    {
        SetupState::NeedsRepair
    } else {
        SetupState::Ready
    };

    let shadowed_by = shadows_for(env, &proposed);

    Ok(SetupStatus {
        state,
        shims_dir: dir_str.clone(),
        shim_source: env.shim_source.map(|p| p.to_string_lossy().into_owned()),
        shims: shim_list,
        user_path: UserPathPreview {
            first: first_entry_is(&current, &dir_str),
            on_user_path,
            current,
            proposed,
            after_undo,
        },
        in_this_process: platform::path_contains(env.process_path, &dir_str),
        shadowed_by,
        configured_defaults: configured_defaults(env.home),
    })
}

fn stale(expected: &str, actual: &str) -> SetupError {
    SetupError {
        code: SetupErrorCode::StalePreview,
        message: format!(
            "the user PATH changed since it was previewed (expected '{expected}', found '{actual}')"
        ),
        hint: Some("Review the new PATH and confirm again.".into()),
    }
}

/// Install the shims and put the shims dir first on the user PATH. `expected_user_path` is
/// the PATH the user saw in the preview; anything else is refused as `stale-preview`.
pub fn apply(env: &SetupEnv<'_>, expected_user_path: &str) -> Result<SetupResult, SetupError> {
    let current = read_user(env)?;
    if current != expected_user_path {
        return Err(stale(expected_user_path, &current));
    }
    let src = env.shim_source.ok_or_else(no_shim_source)?;
    let dir = env.shims_dir();
    let dir_str = dir.to_string_lossy().into_owned();

    // Shims first, so the PATH never points at an empty directory.
    let written: Vec<String> = if shims::wanted(env.home) {
        shims::install(src, &dir)?
            .into_iter()
            .filter(|(_, a)| *a != shims::ShimAction::UpToDate)
            .map(|(n, _)| n)
            .collect()
    } else {
        // The folder is there before the PATH names it; `node` comes with the first version.
        std::fs::create_dir_all(&dir).map_err(|source| Error::Io {
            path: dir.clone(),
            source,
        })?;
        shims::remove_all(&dir)?;
        Vec::new()
    };

    let proposed = platform::prepend_path_entry(&current, &dir_str);
    let path_changed = proposed != current;
    let mut broadcast = false;
    if path_changed {
        env.store.write_user(&proposed)?;
        broadcast = env.store.broadcast().is_ok();
    }
    Ok(SetupResult {
        status: status(env)?,
        shims_written: written,
        path_changed,
        broadcast,
    })
}

/// Remove the shims dir from the user PATH (every equal entry). Shim files and installed
/// versions stay.
pub fn undo(env: &SetupEnv<'_>, expected_user_path: &str) -> Result<SetupResult, SetupError> {
    let current = read_user(env)?;
    if current != expected_user_path {
        return Err(stale(expected_user_path, &current));
    }
    let dir_str = env.shims_dir().to_string_lossy().into_owned();
    let updated = platform::remove_path_entry(&current, &dir_str);
    let path_changed = updated != current;
    let mut broadcast = false;
    if path_changed {
        env.store.write_user(&updated)?;
        broadcast = env.store.broadcast().is_ok();
    }
    Ok(SetupResult {
        status: status(env)?,
        shims_written: Vec::new(),
        path_changed,
        broadcast,
    })
}

/// [`status`] on the real machine.
pub fn real_status() -> Result<SetupStatus, SetupError> {
    with_real_env(status)?
}

/// [`apply`] on the real machine. Writes `HKCU\Environment\Path`.
pub fn real_apply(expected_user_path: &str) -> Result<SetupResult, SetupError> {
    with_real_env(|env| apply(env, expected_user_path))?
}

/// [`undo`] on the real machine. Writes `HKCU\Environment\Path`.
pub fn real_undo(expected_user_path: &str) -> Result<SetupResult, SetupError> {
    with_real_env(|env| undo(env, expected_user_path))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashSet;

    const MACHINE_NODE: &str = r"C:\Program Files\nodejs";
    const SYS: &str = r"C:\Windows\System32";

    struct Rig {
        _t: tempfile::TempDir,
        home: PathBuf,
        src: PathBuf,
        store: MemoryPathStore,
        files: HashSet<PathBuf>,
        process_path: String,
    }

    impl Rig {
        fn new(user: Option<&str>, machine: Option<&str>) -> Rig {
            let t = tempfile::tempdir().unwrap();
            let home = t.path().join("home");
            // Most tests are about a rigg that has a Node.js version.
            std::fs::create_dir_all(home.join("versions").join("node").join("22.0.0")).unwrap();
            let src = t.path().join(shims::SHIM_SOURCE_NAME);
            std::fs::write(&src, b"shim v1").unwrap();
            Rig {
                _t: t,
                home,
                src,
                store: MemoryPathStore::new(user, machine),
                files: HashSet::new(),
                process_path: String::new(),
            }
        }

        fn shims(&self) -> PathBuf {
            self.home.join("bin")
        }
        fn shims_str(&self) -> String {
            self.shims().to_string_lossy().into_owned()
        }
        /// Pretend `<dir>\node.exe` exists.
        fn with_node_in(mut self, dir: &str) -> Rig {
            self.files
                .insert(Path::new(dir).join(shims::shim_file_name("node")));
            self
        }

        fn run<R>(&self, with_source: bool, f: impl FnOnce(&SetupEnv<'_>) -> R) -> R {
            let exists = |p: &Path| self.files.contains(p) || p.is_file();
            let env_fn = |_: &str| None;
            let env = SetupEnv {
                store: &self.store,
                home: &self.home,
                shim_source: with_source.then_some(self.src.as_path()),
                exists: &exists,
                process_path: &self.process_path,
                env: &env_fn,
            };
            f(&env)
        }
        fn status(&self) -> SetupStatus {
            self.run(true, |e| status(e).unwrap())
        }
        fn apply(&self) -> Result<SetupResult, SetupError> {
            let cur = self.store.user().unwrap_or_default();
            self.run(true, |e| apply(e, &cur))
        }
    }

    fn actions(s: &SetupStatus) -> Vec<ShimPlanAction> {
        s.shims.iter().map(|x| x.action).collect()
    }

    // ------------------------------------------------------------------ status

    #[test]
    fn a_fresh_machine_is_not_set_up_and_previews_the_change() {
        let r = Rig::new(Some(r"C:\a;C:\b"), Some(SYS));
        let s = r.status();
        assert_eq!(s.state, SetupState::NotSetUp);
        assert_eq!(s.shims_dir, r.shims_str());
        assert_eq!(s.shim_source.as_deref(), Some(r.src.to_str().unwrap()));
        assert_eq!(
            s.shims.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["node.exe", "npm.exe", "npx.exe"]
        );
        assert_eq!(actions(&s), vec![ShimPlanAction::Create; 3]);
        assert_eq!(s.user_path.current, r"C:\a;C:\b");
        assert_eq!(
            s.user_path.proposed,
            format!(r"{};C:\a;C:\b", r.shims_str())
        );
        assert_eq!(s.user_path.after_undo, r"C:\a;C:\b");
        assert!(!s.user_path.on_user_path && !s.user_path.first);
        assert!(!s.in_this_process);
        assert!(s.shadowed_by.is_empty());
        assert!(s.configured_defaults.is_empty());
        // Read-only.
        assert!(r.store.writes().is_empty() && !r.shims().exists());
    }

    #[test]
    fn an_unset_user_path_reads_as_empty() {
        let r = Rig::new(None, None);
        let s = r.status();
        assert_eq!(s.user_path.current, "");
        assert_eq!(s.user_path.proposed, r.shims_str());
        assert_eq!(s.state, SetupState::NotSetUp);
    }

    #[test]
    fn ready_once_applied_and_every_shim_is_current() {
        let r = Rig::new(Some(r"C:\a"), None);
        r.apply().unwrap();
        let s = r.status();
        assert_eq!(s.state, SetupState::Ready);
        assert_eq!(actions(&s), vec![ShimPlanAction::UpToDate; 3]);
        assert!(s.user_path.on_user_path && s.user_path.first);
        assert_eq!(s.user_path.proposed, s.user_path.current);
    }

    #[test]
    fn on_the_path_but_not_first_is_still_ready_and_proposes_moving_it() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        r.store.set_user(&format!(r"C:\a;{}", r.shims_str()));
        let s = r.status();
        assert_eq!(s.state, SetupState::Ready);
        assert!(s.user_path.on_user_path && !s.user_path.first);
        assert_eq!(s.user_path.proposed, format!(r"{};C:\a", r.shims_str()));
    }

    #[test]
    fn needs_repair_when_a_shim_is_missing_or_outdated() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        std::fs::remove_file(r.shims().join("npm.exe")).unwrap();
        let s = r.status();
        assert_eq!(s.state, SetupState::NeedsRepair);
        assert_eq!(
            actions(&s),
            [
                ShimPlanAction::UpToDate,
                ShimPlanAction::Create,
                ShimPlanAction::UpToDate
            ]
        );

        r.apply().unwrap();
        std::fs::write(&r.src, b"shim v2, bigger").unwrap();
        let s = r.status();
        assert_eq!(s.state, SetupState::NeedsRepair);
        assert_eq!(actions(&s), vec![ShimPlanAction::Update; 3]);
    }

    #[test]
    fn without_a_shim_source_the_state_cannot_be_ready() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        let s = r.run(false, |e| status(e).unwrap());
        assert_eq!(s.shim_source, None);
        assert_eq!(s.state, SetupState::NeedsRepair);
        assert_eq!(actions(&s), vec![ShimPlanAction::UpToDate; 3]);

        std::fs::remove_file(r.shims().join("node.exe")).unwrap();
        let s = r.run(false, |e| status(e).unwrap());
        assert_eq!(s.shims[0].action, ShimPlanAction::Create);
        assert_eq!(s.shims[1].action, ShimPlanAction::UpToDate);

        let fresh = Rig::new(None, None);
        let s = fresh.run(false, |e| status(e).unwrap());
        assert_eq!(s.state, SetupState::NotSetUp);
        assert_eq!(actions(&s), vec![ShimPlanAction::Create; 3]);
    }

    #[test]
    fn in_this_process_follows_the_process_path() {
        let mut r = Rig::new(None, None);
        r.process_path = format!(r"C:\x;{}\;C:\y", r.shims_str());
        assert!(r.status().in_this_process);
        r.process_path = r"C:\x".into();
        assert!(!r.status().in_this_process);
    }

    #[test]
    fn a_machine_node_is_reported_as_shadowing_even_after_apply() {
        let r = Rig::new(
            Some(r"C:\a"),
            Some(&format!(r"{SYS};{MACHINE_NODE};C:\Tools")),
        )
        .with_node_in(MACHINE_NODE);
        let s = r.status();
        assert_eq!(s.shadowed_by.len(), 1);
        let sh = &s.shadowed_by[0];
        assert_eq!(sh.toolchain, ToolchainId::Node);
        assert_eq!(sh.dir, MACHINE_NODE);
        assert_eq!(sh.scope, ShadowScope::Machine);
        assert_eq!(sh.source, InstallSource::NodeInstaller);
        assert!(sh.fix.contains("Windows Settings > Apps"), "{}", sh.fix);
        assert!(sh.fix.contains(MACHINE_NODE) && sh.fix.contains("needs admin"));
        assert_eq!(
            sh.fix_adopted,
            format!(
                "Uninstall Node.js from Windows Settings > Apps, or remove {MACHINE_NODE} from the system PATH (needs admin)."
            )
        );

        // Same after the change has been applied.
        r.apply().unwrap();
        assert_eq!(r.status().shadowed_by, s.shadowed_by);
    }

    #[test]
    fn variables_in_path_entries_are_expanded_when_looking_for_shadows() {
        let r = Rig::new(None, None);
        let node = Path::new(r"C:\nvm4w\nodejs").join(shims::shim_file_name("node"));
        let store = MemoryPathStore::new(Some("%NVM_SYMLINK%;%UNKNOWN%"), None);
        let shadows = shadows_for(
            &SetupEnv {
                store: &store,
                home: &r.home,
                shim_source: None,
                exists: &|p| p == node,
                process_path: "",
                env: &|k| (k == "NVM_SYMLINK").then(|| r"C:\nvm4w\nodejs".to_string()),
            },
            "%NVM_SYMLINK%;%UNKNOWN%",
        );
        assert_eq!(shadows.len(), 1, "{shadows:?}");
        assert_eq!(shadows[0].dir, r"C:\nvm4w\nodejs");
        assert_eq!(shadows[0].source, InstallSource::NvmWindows);
    }

    #[test]
    fn a_failing_machine_path_read_means_no_shadow_info_not_an_error() {
        let r = Rig::new(None, Some(MACHINE_NODE)).with_node_in(MACHINE_NODE);
        r.store.fail_read_machine();
        assert!(r.status().shadowed_by.is_empty());
    }

    #[test]
    fn shadow_walk_rules() {
        let home = Path::new(r"C:\Users\me\AppData\Local\rigg");
        let shims_dir = r"C:\Users\me\AppData\Local\rigg\bin";
        let nodes: HashSet<PathBuf> = [
            r"C:\Program Files\nodejs",
            r"C:\Users\me\AppData\Local\rigg\versions\node\22.1.0",
            r"C:\Users\me\AppData\Roaming\nvm",
            r"C:\After",
            r"C:\Program Files\nodejs\",
        ]
        .iter()
        .map(|d| Path::new(d).join("node.exe"))
        .collect();
        let exists = |p: &Path| nodes.contains(p);
        let ctx = SourceCtx {
            rigg_home: home.to_str(),
            ..Default::default()
        };
        let machine = format!(
            r"C:\Windows;{};C:\Program Files\nodejs\;{}",
            r"C:\Program Files\nodejs", r"C:\Users\me\AppData\Local\rigg\versions\node\22.1.0"
        );
        let user = format!(r#"C:\Users\me\AppData\Roaming\nvm;{shims_dir};C:\After"#);
        let out = find_shadows(&machine, &user, shims_dir, home, &exists, &ctx);
        // nodejs once (duplicate spelling skipped), rigg-managed skipped, user nvm is a
        // user-scope shadow, nothing after the shims dir counts.
        let got: Vec<(&str, ShadowScope, InstallSource)> = out
            .iter()
            .map(|s| (s.dir.as_str(), s.scope, s.source))
            .collect();
        assert_eq!(
            got,
            [
                (
                    MACHINE_NODE,
                    ShadowScope::Machine,
                    InstallSource::NodeInstaller
                ),
                (
                    r"C:\Users\me\AppData\Roaming\nvm",
                    ShadowScope::User,
                    InstallSource::NvmWindows
                ),
            ]
        );
        assert!(out[1].fix.contains("nvm-windows") && out[1].fix.contains("user PATH"));
        assert_eq!(out[1].fix_adopted, out[1].fix);
        // A generic source gets the generic sentence.
        let out = find_shadows(r"C:\After", "", shims_dir, home, &exists, &ctx);
        assert_eq!(out[0].source, InstallSource::Other);
        assert_eq!(out[0].fix_adopted, out[0].fix);
        assert!(
            out[0]
                .fix
                .starts_with("Uninstall the Node.js that lives there")
        );
        // No shims dir on the path at all: everything counts.
        assert_eq!(
            find_shadows("", r"C:\After", shims_dir, home, &exists, &ctx).len(),
            1
        );
    }

    #[test]
    fn fix_adopted_drops_the_adopt_first_hint_for_the_node_installer_only() {
        let (m, u) = (ShadowScope::Machine, ShadowScope::User);
        let dir = r"C:\Program Files\nodejs";
        assert_eq!(
            fix_adopted_sentence(InstallSource::NodeInstaller, dir, m),
            format!(
                "Uninstall Node.js from Windows Settings > Apps, or remove {dir} from the system PATH (needs admin)."
            )
        );
        assert_eq!(
            fix_adopted_sentence(InstallSource::NodeInstaller, dir, u),
            format!(
                "Uninstall Node.js from Windows Settings > Apps, or remove {dir} from the user PATH."
            )
        );
        for src in [InstallSource::NvmWindows, InstallSource::Other] {
            for scope in [m, u] {
                assert_eq!(
                    fix_adopted_sentence(src, dir, scope),
                    fix_sentence(src, dir, scope)
                );
            }
        }
        assert!(!fix_sentence(InstallSource::NodeInstaller, dir, m).is_empty());
    }

    #[test]
    fn the_shadow_json_carries_fix_adopted() {
        let r = Rig::new(None, Some(MACHINE_NODE)).with_node_in(MACHINE_NODE);
        let sh = &r.status().shadowed_by[0];
        let v = serde_json::to_value(sh).unwrap();
        assert_eq!(v["fixAdopted"], sh.fix_adopted.as_str());
        assert!(!v["fixAdopted"].as_str().unwrap().contains("after adopting"));
    }

    #[test]
    fn configured_defaults_come_from_config_toml() {
        let r = Rig::new(None, None);
        std::fs::write(
            r.home.join("config.toml"),
            "theme = \"x\"\n[defaults]\nnode = \"22.24.0\"\nnpm = \"10\"\nbun = \"1.2.0\"\ngo = 5\n",
        )
        .unwrap();
        let d = r.status().configured_defaults;
        let want: BTreeMap<String, String> = [("node", "22.24.0"), ("bun", "1.2.0")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(d, want);
    }

    #[test]
    fn broken_or_defaultless_config_gives_no_defaults() {
        let r = Rig::new(None, None);
        std::fs::write(r.home.join("config.toml"), "not [valid").unwrap();
        assert!(r.status().configured_defaults.is_empty());
        std::fs::write(r.home.join("config.toml"), "defaults = 3\n").unwrap();
        assert!(r.status().configured_defaults.is_empty());
        std::fs::write(r.home.join("config.toml"), "[other]\nx = 1\n").unwrap();
        assert!(r.status().configured_defaults.is_empty());
    }

    #[test]
    fn status_errors_are_io_errors() {
        let r = Rig::new(None, None);
        r.store.fail_read_user();
        let e = r.run(true, status).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::Io);
        assert!(e.message.contains("read user PATH"), "{e}");

        // A shim source that vanished between lookup and use.
        let r = Rig::new(None, None);
        std::fs::remove_file(&r.src).unwrap();
        let e = r.run(true, status).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::Io);
        assert!(e.message.contains(shims::SHIM_SOURCE_NAME), "{e}");
    }

    // ------------------------------------------------------------------ no version yet

    fn without_a_version(r: &Rig) {
        std::fs::remove_dir_all(r.home.join("versions")).unwrap();
    }

    #[test]
    fn without_a_node_version_setup_makes_the_folder_and_path_but_no_node() {
        let r = Rig::new(Some(r"C:\a"), None);
        without_a_version(&r);
        assert!(r.status().shims.is_empty(), "no file should be there");
        let res = r.apply().unwrap();
        assert!(res.shims_written.is_empty());
        assert!(res.path_changed);
        assert!(r.shims().is_dir());
        for n in ["node.exe", "npm.exe", "npx.exe"] {
            assert!(!r.shims().join(n).exists(), "{n}");
        }
        assert_eq!(res.status.state, SetupState::Ready);
    }

    #[test]
    fn left_over_node_files_are_listed_for_removal_and_repair_removes_them() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        without_a_version(&r);
        let s = r.status();
        assert_eq!(s.state, SetupState::NeedsRepair);
        assert_eq!(actions(&s), vec![ShimPlanAction::Remove; 3]);
        assert_eq!(
            serde_json::to_value(ShimPlanAction::Remove).unwrap(),
            "remove"
        );
        let res = r.apply().unwrap();
        assert_eq!(res.status.state, SetupState::Ready);
        assert!(res.status.shims.is_empty());
        assert!(!r.shims().join("node.exe").exists());
    }

    // ------------------------------------------------------------------ apply

    #[test]
    fn apply_installs_shims_prepends_the_path_and_broadcasts() {
        let r = Rig::new(Some(r"C:\a;C:\b"), None);
        let res = r.apply().unwrap();
        assert_eq!(res.shims_written, ["node.exe", "npm.exe", "npx.exe"]);
        assert!(res.path_changed && res.broadcast);
        assert_eq!(
            r.store.user().unwrap(),
            format!(r"{};C:\a;C:\b", r.shims_str())
        );
        assert_eq!(r.store.writes().len(), 1);
        assert_eq!(r.store.broadcasts(), 1);
        for n in ["node.exe", "npm.exe", "npx.exe"] {
            assert_eq!(std::fs::read(r.shims().join(n)).unwrap(), b"shim v1");
        }
        assert_eq!(res.status.state, SetupState::Ready);
    }

    #[test]
    fn apply_twice_changes_nothing_the_second_time() {
        let r = Rig::new(Some(r"C:\a"), None);
        r.apply().unwrap();
        let again = r.apply().unwrap();
        assert!(again.shims_written.is_empty());
        assert!(!again.path_changed && !again.broadcast);
        assert_eq!(r.store.writes().len(), 1);
        assert_eq!(r.store.broadcasts(), 1);
    }

    #[test]
    fn apply_repairs_shims_even_when_the_path_is_already_right() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        std::fs::remove_file(r.shims().join("npx.exe")).unwrap();
        let res = r.apply().unwrap();
        assert_eq!(res.shims_written, ["npx.exe"]);
        assert!(!res.path_changed);
        assert_eq!(res.status.state, SetupState::Ready);
    }

    #[test]
    fn apply_with_a_stale_preview_changes_nothing() {
        let r = Rig::new(Some(r"C:\a"), None);
        let e = r.run(true, |e| apply(e, r"C:\other")).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::StalePreview);
        assert!(e.message.contains(r"C:\a") && e.message.contains(r"C:\other"));
        assert!(e.hint.is_some());
        assert!(r.store.writes().is_empty() && r.store.broadcasts() == 0);
        assert!(!r.shims().exists());
        // An unset PATH previews as "".
        let r = Rig::new(None, None);
        r.run(true, |e| apply(e, "")).unwrap();
    }

    #[test]
    fn apply_without_a_shim_source_is_refused_before_writing() {
        let r = Rig::new(Some(r"C:\a"), None);
        let e = r.run(false, |e| apply(e, r"C:\a")).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::NoShimSource);
        assert!(e.message.contains(shims::SHIM_SOURCE_NAME));
        assert!(e.hint.is_some());
        assert!(r.store.writes().is_empty() && !r.shims().exists());
    }

    #[test]
    fn a_stale_preview_beats_a_missing_shim_source() {
        let r = Rig::new(Some(r"C:\a"), None);
        let e = r.run(false, |e| apply(e, "x")).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::StalePreview);
    }

    #[test]
    fn a_failed_write_is_an_io_error_and_does_not_broadcast() {
        let r = Rig::new(Some(r"C:\a"), None);
        r.store.fail_write_user();
        let e = r.apply().unwrap_err();
        assert_eq!(e.code, SetupErrorCode::Io);
        assert_eq!(r.store.broadcasts(), 0);
        assert_eq!(r.store.user().unwrap(), r"C:\a");
    }

    #[test]
    fn a_failed_broadcast_is_reported_not_raised() {
        let r = Rig::new(Some(r"C:\a"), None);
        r.store.fail_broadcast();
        let res = r.apply().unwrap();
        assert!(res.path_changed && !res.broadcast);
        assert_eq!(res.status.state, SetupState::Ready);
    }

    #[test]
    fn a_failed_shim_copy_is_an_io_error_and_leaves_the_path_alone() {
        let r = Rig::new(Some(r"C:\a"), None);
        // A file where the shims directory should go.
        std::fs::write(r.shims(), b"in the way").unwrap();
        let e = r.apply().unwrap_err();
        assert_eq!(e.code, SetupErrorCode::Io);
        assert!(r.store.writes().is_empty());
    }

    // ------------------------------------------------------------------ undo

    #[test]
    fn undo_removes_every_copy_and_keeps_files_and_other_entries() {
        let r = Rig::new(Some(r"C:\a"), None);
        r.apply().unwrap();
        let dir = r.shims_str();
        r.store
            .set_user(&format!(r"C:\a;{dir};{}\;C:\b", dir.to_uppercase()));
        let cur = r.store.user().unwrap();
        let res = r.run(true, |e| undo(e, &cur)).unwrap();
        assert!(res.path_changed && res.broadcast);
        assert!(res.shims_written.is_empty());
        assert_eq!(r.store.user().unwrap(), r"C:\a;C:\b");
        assert!(r.shims().join("node.exe").is_file(), "shims stay");
        assert_eq!(res.status.state, SetupState::NotSetUp);
        assert_eq!(r.store.broadcasts(), 2);
    }

    #[test]
    fn undo_when_not_set_up_is_a_no_op() {
        let r = Rig::new(Some(r"C:\a"), None);
        let res = r.run(true, |e| undo(e, r"C:\a")).unwrap();
        assert!(!res.path_changed && !res.broadcast);
        assert!(r.store.writes().is_empty() && r.store.broadcasts() == 0);
    }

    #[test]
    fn undo_with_a_stale_preview_changes_nothing() {
        let r = Rig::new(Some(r"C:\a"), None);
        r.apply().unwrap();
        let before = r.store.user().unwrap();
        let e = r.run(true, |e| undo(e, r"C:\a")).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::StalePreview);
        assert_eq!(r.store.user().unwrap(), before);
    }

    #[test]
    fn undo_write_failure_is_an_io_error() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        r.store.fail_write_user();
        let cur = r.store.user().unwrap();
        let e = r.run(true, |e| undo(e, &cur)).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::Io);
        let r2 = Rig::new(None, None);
        r2.apply().unwrap();
        r2.store.fail_broadcast();
        let cur = r2.store.user().unwrap();
        let res = r2.run(true, |e| undo(e, &cur)).unwrap();
        assert!(res.path_changed && !res.broadcast);
    }

    #[test]
    fn undo_works_without_a_shim_source() {
        let r = Rig::new(None, None);
        r.apply().unwrap();
        let cur = r.store.user().unwrap();
        let res = r.run(false, |e| undo(e, &cur)).unwrap();
        assert!(res.path_changed);
        assert_eq!(res.status.state, SetupState::NotSetUp);
    }

    // ------------------------------------------------------------------ wire format

    #[test]
    fn status_and_result_serialize_as_the_contract_says() {
        let r = Rig::new(Some(r"C:\a"), Some(MACHINE_NODE)).with_node_in(MACHINE_NODE);
        std::fs::write(
            r.home.join("config.toml"),
            "[defaults]\nnode = \"22.1.0\"\n",
        )
        .unwrap();
        let res = r.apply().unwrap();
        let v = serde_json::to_value(&res).unwrap();
        for k in ["status", "shimsWritten", "pathChanged", "broadcast"] {
            assert!(v.get(k).is_some(), "{k}");
        }
        let s = &v["status"];
        for k in [
            "state",
            "shimsDir",
            "shimSource",
            "shims",
            "userPath",
            "inThisProcess",
            "shadowedBy",
            "configuredDefaults",
        ] {
            assert!(s.get(k).is_some(), "{k}");
        }
        assert_eq!(s["state"], "ready");
        for k in ["current", "proposed", "afterUndo", "onUserPath", "first"] {
            assert!(s["userPath"].get(k).is_some(), "{k}");
        }
        assert_eq!(s["shims"][0]["action"], "up-to-date");
        assert_eq!(s["shadowedBy"][0]["toolchain"], "node");
        assert_eq!(s["shadowedBy"][0]["scope"], "machine");
        assert_eq!(s["shadowedBy"][0]["source"], "node-installer");
        assert_eq!(s["configuredDefaults"]["node"], "22.1.0");

        let fresh = Rig::new(None, None).status();
        let v = serde_json::to_value(&fresh).unwrap();
        assert_eq!(v["state"], "not-set-up");
        assert_eq!(v["shims"][0]["action"], "create");
        assert_eq!(
            serde_json::to_value(SetupState::NeedsRepair).unwrap(),
            "needs-repair"
        );
        assert_eq!(
            serde_json::to_value(ShimPlanAction::Update).unwrap(),
            "update"
        );
    }

    #[test]
    fn errors_serialize_as_code_message_hint() {
        let r = Rig::new(Some(r"C:\a"), None);
        let e = r.run(true, |e| apply(e, "zzz")).unwrap_err();
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["code"], "stale-preview");
        assert!(v["message"].is_string() && v["hint"].is_string());
        let v = serde_json::to_value(SetupError::from(Error::Cancelled)).unwrap();
        assert_eq!(v["code"], "io");
        assert_eq!(v["hint"], serde_json::Value::Null);
        assert_eq!(
            serde_json::to_value(SetupErrorCode::NoShimSource).unwrap(),
            "no-shim-source"
        );
        assert_eq!(e.to_string(), e.message);
    }

    // ------------------------------------------------------------------ the memory store

    #[test]
    fn the_memory_store_records_and_fails_on_demand() {
        let s = MemoryPathStore::new(Some("u"), Some("m"));
        assert_eq!(s.read_user().unwrap().as_deref(), Some("u"));
        assert_eq!(s.read_machine().unwrap().as_deref(), Some("m"));
        s.write_user("v").unwrap();
        s.broadcast().unwrap();
        assert_eq!(
            (s.user().as_deref(), s.writes(), s.broadcasts()),
            (Some("v"), vec!["v".to_string()], 1)
        );
        s.fail_read_user();
        s.fail_write_user();
        s.fail_read_machine();
        s.fail_broadcast();
        assert!(s.read_user().is_err() && s.write_user("x").is_err());
        assert!(s.read_machine().is_err() && s.broadcast().is_err());
    }

    #[cfg(windows)]
    #[test]
    fn the_real_store_reads_the_machine_path_without_writing() {
        let m = RealPathStore.read_machine().unwrap().unwrap();
        assert!(m.to_lowercase().contains("system32"));
        // Reading the user PATH is also safe.
        RealPathStore.read_user().unwrap();
    }

    #[test]
    fn real_status_is_read_only_and_well_formed() {
        // Uses the real registry (read-only) with a temp RIGG_HOME-independent path.
        if let Ok(s) = real_status() {
            // None, when this machine's rigg has no Node.js version.
            assert!(s.shims.len() <= 3);
        }
    }

    // ------------------------------------------------------------------ properties

    fn entry() -> impl Strategy<Value = String> {
        "[A-Za-z]:\\\\[a-z0-9]{1,6}(\\\\[a-z0-9]{1,6}){0,2}"
    }

    proptest! {
        #[test]
        fn apply_then_undo_restores_the_other_entries(
            user in prop::collection::vec(entry(), 0..6),
        ) {
            let user = user.join(";");
            let r = Rig::new(Some(&user), None);
            let before: Vec<String> = entries(&user).map(str::to_string).collect();
            r.apply().unwrap();
            let cur = r.store.user().unwrap();
            prop_assert!(first_entry_is(&cur, &r.shims_str()));
            r.run(true, |e| undo(e, &cur)).unwrap();
            let after: Vec<String> = entries(&r.store.user().unwrap()).map(str::to_string).collect();
            prop_assert_eq!(after, before);
        }

        #[test]
        fn preview_equals_what_apply_writes(user in prop::collection::vec(entry(), 0..6)) {
            let user = user.join(";");
            let r = Rig::new(Some(&user), None);
            let proposed = r.status().user_path.proposed;
            r.apply().unwrap();
            prop_assert_eq!(r.store.user().unwrap(), proposed);
        }
    }
}
