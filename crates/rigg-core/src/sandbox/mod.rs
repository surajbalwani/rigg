//! Developer mode's sandbox (`docs/api/sandbox.md`): a throwaway folder with a pretend PATH
//! and a pretend list of installed programs.
//!
//! [`Sandbox`] works on an explicit folder and touches nothing else. [`activate`] makes it
//! what this whole process sees: the environment, the PATH store and the uninstallers.

mod add;
mod delete;
mod env;
mod machine;
mod movein;

pub use add::{AddDeps, SandboxKind};
pub use delete::{check_target, guarded_delete};
pub use env::expand;
pub use machine::{Machine, PretendProduct, PretendRecord};
pub use movein::SandboxMachine;

use crate::setup::PathStore;
use crate::{Error, Result, config, platform};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Without this file in the sandbox folder, nothing there is ever deleted.
pub const MARKER: &str = ".rigg-sandbox";

static ACTIVE: OnceLock<Sandbox> = OnceLock::new();
/// One read-modify-write of `machine.json` at a time.
static MACHINE: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------- wire types

/// The things that can be made to fail, each as the real failure would.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failures {
    /// Copying an install into rigg fails halfway.
    pub copy: bool,
    /// The uninstaller reports that the user said no to Windows (1602).
    pub permission: bool,
    /// Every download fails as if there were no internet.
    pub offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SandboxInstall {
    pub kind: SandboxKind,
    pub version: String,
    pub dir: String,
    pub globals: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SandboxStatus {
    pub active: bool,
    pub root: Option<String>,
    pub installs: Vec<SandboxInstall>,
    pub failures: Failures,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    NotActive,
    Busy,
    Offline,
    Io,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SandboxError {
    pub code: ErrorCode,
    pub message: String,
    pub hint: Option<String>,
}

impl SandboxError {
    pub fn not_active() -> SandboxError {
        SandboxError {
            code: ErrorCode::NotActive,
            message: "developer mode is off".into(),
            hint: Some("Set enabled = true under [developer] in config.toml and restart.".into()),
        }
    }

    pub fn busy() -> SandboxError {
        SandboxError {
            code: ErrorCode::Busy,
            message: "something else is still running".into(),
            hint: Some("Wait for it to finish, then try again.".into()),
        }
    }

    fn offline(message: String) -> SandboxError {
        SandboxError {
            code: ErrorCode::Offline,
            message,
            hint: Some("Check the internet connection, then try again.".into()),
        }
    }

    pub fn io(message: impl std::fmt::Display) -> SandboxError {
        SandboxError {
            code: ErrorCode::Io,
            message: message.to_string(),
            hint: None,
        }
    }
}

impl std::fmt::Display for SandboxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SandboxError {}

impl From<Error> for SandboxError {
    fn from(e: Error) -> Self {
        match e {
            Error::Download(_) => SandboxError::offline(e.to_string()),
            other => SandboxError::io(other),
        }
    }
}

// ---------------------------------------------------------------------------- the folder

fn io_error(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn make_dirs(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| io_error(path, e))
}

/// The sandbox under one `<rigg home>\dev` folder.
#[derive(Debug, Clone)]
pub struct Sandbox {
    dev: PathBuf,
    root: PathBuf,
    /// Held while the contents change; shared by clones.
    change: Arc<Mutex<()>>,
}

impl Sandbox {
    /// Only the paths; [`Sandbox::open`] makes the folders.
    pub fn new(dev: PathBuf) -> Sandbox {
        let root = dev.join("sandbox");
        Sandbox {
            dev,
            root,
            change: Arc::default(),
        }
    }

    /// Create the sandbox under `dev`, or open the one that is there. A folder rigg did not
    /// make, a link, and a damaged `machine.json` are errors.
    pub fn open(dev: PathBuf) -> Result<Sandbox> {
        if !dev.is_absolute() {
            return Err(Error::Detect(format!(
                "the sandbox needs an absolute path, not {}",
                dev.display()
            )));
        }
        let sandbox = Sandbox::new(dev);
        let root = &sandbox.root;
        make_dirs(&sandbox.dev)?;
        let initialised = match fs::symlink_metadata(root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(io_error(root, e)),
            Ok(meta) if !meta.is_dir() || platform::is_reparse_point(&meta) => {
                return Err(Error::Detect(format!(
                    "{} is not a real folder, so it cannot be the sandbox",
                    root.display()
                )));
            }
            Ok(_) if root.join(MARKER).is_file() => true,
            Ok(_) => {
                if fs::read_dir(root)
                    .map_err(|e| io_error(root, e))?
                    .next()
                    .is_some()
                {
                    return Err(Error::Detect(format!(
                        "{} has files in it but no {MARKER} marker, so rigg leaves it alone",
                        root.display()
                    )));
                }
                false
            }
        };
        if initialised {
            sandbox.load()?;
            sandbox.make_layout()?;
        } else {
            sandbox.initialise()?;
        }
        Ok(sandbox)
    }

    fn initialise(&self) -> Result<()> {
        make_dirs(&self.root)?;
        let marker = self.root.join(MARKER);
        fs::write(&marker, "rigg developer mode\r\n").map_err(|e| io_error(&marker, e))?;
        machine::write(&self.root, &Machine::default())?;
        self.make_layout()
    }

    fn make_layout(&self) -> Result<()> {
        let app_data = self.user_dir().join("AppData");
        for dir in [
            self.home_dir(),
            app_data.join("Roaming"),
            app_data.join("Local"),
            self.program_files(),
            self.tmp_dir(),
            self.temp_dir(),
            self.cache_dir().join("npm"),
        ] {
            make_dirs(&dir)?;
        }
        Ok(())
    }

    /// `<rigg home>\dev`.
    pub fn dev_dir(&self) -> &Path {
        &self.dev
    }
    /// `dev\sandbox`.
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// `dev\cache`, which Reset keeps.
    pub fn cache_dir(&self) -> PathBuf {
        self.dev.join("cache")
    }
    /// `dev\webview`, the window's own browser storage. Reset keeps it.
    pub fn webview_dir(&self) -> PathBuf {
        self.dev.join("webview")
    }
    fn home_dir(&self) -> PathBuf {
        self.root.join("home")
    }
    fn user_dir(&self) -> PathBuf {
        self.root.join("user")
    }
    fn program_files(&self) -> PathBuf {
        self.root.join("Program Files")
    }
    /// `dev\temp`, the process's TEMP. Reset keeps it: the running window holds files open there.
    fn temp_dir(&self) -> PathBuf {
        self.dev.join("temp")
    }
    /// Where `add` builds an install before moving it into place.
    fn tmp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// Delete a file or folder of this sandbox (see [`guarded_delete`]).
    pub fn delete(&self, target: &Path) -> Result<()> {
        guarded_delete(&self.root, target)
    }

    pub fn load(&self) -> Result<Machine> {
        machine::read(&self.root)
    }

    fn lock() -> MutexGuard<'static, ()> {
        MACHINE.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Change `machine.json`, and this process's environment with it when active.
    pub fn update(&self, change: impl FnOnce(&mut Machine)) -> Result<()> {
        let _lock = Sandbox::lock();
        let before = self.load()?;
        let mut after = before.clone();
        change(&mut after);
        machine::write(&self.root, &after)?;
        self.follow(&before, &after);
        Ok(())
    }

    /// Rebuild the PATH and the machine's variables of this process.
    fn follow(&self, before: &Machine, after: &Machine) {
        if !active().is_some_and(|a| a.root == self.root) {
            return;
        }
        let wanted = self.environment(after, std::env::vars_os());
        let find = |name: &str| wanted.iter().find(|(k, _)| k.eq_ignore_ascii_case(name));
        let names = before
            .env
            .keys()
            .chain(after.env.keys())
            .map(String::as_str)
            .chain(["PATH", env::OFFLINE]);
        for name in names {
            // The old values in this process are not on the allowlist, so only what the new
            // machine has is found.
            match find(name) {
                Some((_, value)) => set_var(name, value),
                None if !name.is_empty() && !name.contains(['=', '\0']) => remove_var(name),
                None => {}
            }
        }
    }
}

#[cfg(windows)]
fn set_var(name: impl AsRef<std::ffi::OsStr>, value: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: on Windows the environment may be changed while other threads read it; the
    // platform API is thread safe. Only reached on Windows.
    unsafe { std::env::set_var(name, value) }
}

#[cfg(windows)]
fn remove_var(name: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: as for `set_var`.
    unsafe { std::env::remove_var(name) }
}

// Activation is refused on other systems, so there is never an environment to follow.
#[cfg(not(windows))]
fn set_var(_: impl AsRef<std::ffi::OsStr>, _: impl AsRef<std::ffi::OsStr>) {}
#[cfg(not(windows))]
fn remove_var(_: impl AsRef<std::ffi::OsStr>) {}

// ---------------------------------------------------------------------------- activation

/// The sandbox this process works in, when developer mode is on.
pub fn active() -> Option<&'static Sandbox> {
    ACTIVE.get()
}

/// The active sandbox, or the `not-active` error.
pub fn current() -> std::result::Result<&'static Sandbox, SandboxError> {
    active().ok_or_else(SandboxError::not_active)
}

/// `sandbox_status`, which also answers when developer mode is off.
pub fn status() -> std::result::Result<SandboxStatus, SandboxError> {
    match active() {
        Some(sandbox) => sandbox.status(),
        None => Ok(SandboxStatus::default()),
    }
}

/// Read `[developer] enabled` in the real `<home>\config.toml` and activate the sandbox
/// under `<home>\dev` when it is `true`. Call before any other thread exists. An error
/// means the caller must stop: carrying on would work on the real PC.
pub fn start(real_home: &Path) -> Result<Option<&'static Sandbox>> {
    if !config::developer_enabled(&real_home.join("config.toml"))? {
        return Ok(None);
    }
    activate(Sandbox::open(real_home.join("dev"))?).map(Some)
}

/// Make `sandbox` all this process sees. Call before any other thread exists.
pub fn activate(sandbox: Sandbox) -> Result<&'static Sandbox> {
    if !cfg!(windows) {
        return Err(Error::Unimplemented("developer mode on this platform"));
    }
    let machine = sandbox.load()?;
    let environment = sandbox.environment(&machine, std::env::vars_os());
    // Away from the real project folders, whose pin files the scans would read.
    let cwd = sandbox.user_dir();
    std::env::set_current_dir(&cwd).map_err(|e| io_error(&cwd, e))?;
    ACTIVE
        .set(sandbox)
        .map_err(|_| Error::Detect("developer mode is already on".into()))?;
    let old: Vec<_> = std::env::vars_os().map(|(name, _)| name).collect();
    for name in old {
        // `=C:` style entries are the shell's own and cannot be removed.
        if !name.is_empty() && !name.to_string_lossy().contains('=') {
            remove_var(name);
        }
    }
    for (name, value) in environment {
        set_var(name, value);
    }
    ACTIVE
        .get()
        .ok_or_else(|| Error::Detect("developer mode did not start".into()))
}

/// The "no internet" switch of the active sandbox.
pub(crate) fn offline() -> bool {
    active().is_some_and(|s| s.load().is_ok_and(|m| m.failures.offline))
}

/// The "copy fails" switch of the active sandbox.
pub(crate) fn copy_fails() -> bool {
    active().is_some_and(|s| s.load().is_ok_and(|m| m.failures.copy))
}

// ---------------------------------------------------------------------------- the machine

/// The PATH in `machine.json`.
pub struct SandboxStore<'a>(pub &'a Sandbox);

impl PathStore for SandboxStore<'_> {
    fn read_user(&self) -> Result<Option<String>> {
        Ok(Some(self.0.load()?.user_path).filter(|p| !p.is_empty()))
    }
    fn write_user(&self, value: &str) -> Result<()> {
        self.0.update(|m| m.user_path = value.to_string())
    }
    fn read_machine(&self) -> Result<Option<String>> {
        let machine = self.0.load()?;
        let environment = self.0.environment(&machine, std::env::vars_os());
        let expanded = expand(&machine.machine_path, &|name| lookup(&environment, name));
        Ok(Some(expanded).filter(|p| !p.is_empty()))
    }
    fn broadcast(&self) -> Result<()> {
        Ok(())
    }
}

fn lookup(environment: &[(String, std::ffi::OsString)], name: &str) -> Option<String> {
    environment
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.to_string_lossy().into_owned())
}
