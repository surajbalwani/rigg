//! `sandbox_add`, `sandbox_fail`, `sandbox_reset` and `sandbox_status`.

use super::{
    ErrorCode, Failures, Machine, PretendProduct, PretendRecord, Sandbox, SandboxError,
    SandboxInstall, SandboxStatus, make_dirs,
};
use crate::install::extract::rename_patiently;
use crate::install::{self, CancelToken, DownloadOptions};
use crate::{Error, globals, paths, platform};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// The two small packages `globals: true` installs.
const PACKAGES: [&str; 2] = ["cowsay", "semver"];
const PRODUCT_CODE: &str = "{5A4D0B0C-0000-4000-8000-00000000C0DE}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxKind {
    NodeInstaller,
    NvmWindows,
}

/// `(spec, scratch home, cache dir)` to the version and the folder that holds it.
type GetNode = dyn Fn(&str, &Path, &Path) -> crate::Result<(String, PathBuf)>;
/// `(node folder, global prefix, environment)`.
type InstallGlobals = dyn Fn(&Path, &Path, &[(String, OsString)]) -> Result<(), String>;

/// The two steps of `add` that need the network, injected so tests need none.
pub struct AddDeps {
    get_node: Box<GetNode>,
    install_globals: Box<InstallGlobals>,
}

impl AddDeps {
    pub fn new(
        get_node: impl Fn(&str, &Path, &Path) -> crate::Result<(String, PathBuf)> + 'static,
        install_globals: impl Fn(&Path, &Path, &[(String, OsString)]) -> Result<(), String> + 'static,
    ) -> AddDeps {
        AddDeps {
            get_node: Box::new(get_node),
            install_globals: Box::new(install_globals),
        }
    }

    /// The official zip, checked as usual, and that Node's own npm.
    pub fn real() -> AddDeps {
        AddDeps::new(real_node, real_globals)
    }
}

fn real_node(spec: &str, scratch: &Path, cache: &Path) -> crate::Result<(String, PathBuf)> {
    let installed = install::install_node_keeping(
        install::NODE_DIST_URL,
        install::host_node_arch(),
        spec,
        scratch,
        &cache.join("node"),
        DownloadOptions::default(),
        &install::verify::verify_node_signature,
        |_| {},
    )?;
    Ok((installed.version, installed.dir))
}

/// The npm command: only the sandbox's environment, never this process's.
fn globals_command(
    node_dir: &Path,
    prefix: &Path,
    environment: &[(String, OsString)],
) -> std::process::Command {
    let args: Vec<String> = [
        "install",
        "-g",
        "--prefer-offline",
        "--no-audit",
        "--no-fund",
    ]
    .iter()
    .chain(PACKAGES.iter())
    .map(|s| s.to_string())
    .collect();
    let mut cmd = globals::npm_command(node_dir, &args);
    cmd.env_clear()
        .envs(environment.iter().map(|(k, v)| (k, v)))
        .current_dir(prefix);
    let mut path = OsString::from(node_dir);
    if let Some((_, rest)) = environment
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
    {
        path.push(";");
        path.push(rest);
    }
    cmd.env("PATH", path)
        .env("NPM_CONFIG_PREFIX", prefix)
        .env("NPM_CONFIG_COLOR", "false");
    cmd
}

fn real_globals(
    node_dir: &Path,
    prefix: &Path,
    environment: &[(String, OsString)],
) -> Result<(), String> {
    let run = globals::run_process(
        globals_command(node_dir, prefix, environment),
        globals::NPM_TIMEOUT,
        &mut |_| {},
        &CancelToken::new(),
    )
    .map_err(|e| format!("npm did not finish: {e:?}"))?;
    match run.code {
        Some(0) => Ok(()),
        code => Err(format!(
            "npm failed ({code:?}): {}",
            run.stderr.join("\n").trim()
        )),
    }
}

/// npm's codes for "there is no internet".
fn is_network_error(message: &str) -> bool {
    [
        "ENOTFOUND",
        "ENOTCACHED",
        "ETIMEDOUT",
        "ECONNREFUSED",
        "ECONNRESET",
        "EAI_AGAIN",
    ]
    .iter()
    .any(|code| message.contains(code))
}

/// One change of the sandbox's contents at a time.
fn change_lock(change: &Mutex<()>) -> Result<MutexGuard<'_, ()>, SandboxError> {
    match change.try_lock() {
        Ok(guard) => Ok(guard),
        Err(std::sync::TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => Err(SandboxError::busy()),
    }
}

fn io_error(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// What `add` changed on disk, so a later failure can put it all back.
struct Journal {
    old: PathBuf,
    undo: Vec<Undo>,
}

enum Undo {
    /// Rename `.0` back to `.1`.
    Rename(PathBuf, PathBuf),
    /// Point the link at `.1` again, or remove it.
    Link(PathBuf, Option<PathBuf>),
    RemoveEmptyDir(PathBuf),
}

impl Journal {
    fn new(scratch: &Path) -> Journal {
        Journal {
            old: scratch.join("old"),
            undo: Vec::new(),
        }
    }

    fn dirs(&mut self, dir: &Path) -> crate::Result<()> {
        let missing: Vec<&Path> = dir.ancestors().take_while(|p| !p.exists()).collect();
        make_dirs(dir)?;
        self.undo.extend(
            missing
                .into_iter()
                .rev()
                .map(|p| Undo::RemoveEmptyDir(p.to_path_buf())),
        );
        Ok(())
    }

    fn rename(&mut self, from: &Path, to: &Path) -> crate::Result<()> {
        rename_patiently(from, to).map_err(|e| io_error(to, e))?;
        self.undo
            .push(Undo::Rename(to.to_path_buf(), from.to_path_buf()));
        Ok(())
    }

    /// Move `new` to `dest`, keeping what was there in the scratch folder.
    fn replace(&mut self, new: &Path, dest: &Path) -> crate::Result<()> {
        if let Some(parent) = dest.parent() {
            self.dirs(parent)?;
        }
        if fs::symlink_metadata(dest).is_ok() {
            make_dirs(&self.old)?;
            let kept = self.old.join(self.undo.len().to_string());
            self.rename(dest, &kept)?;
        }
        self.rename(new, dest)
    }

    fn link(&mut self, link: &Path, target: &Path) -> crate::Result<()> {
        if let Some(parent) = link.parent() {
            self.dirs(parent)?;
        }
        let was = platform::read_junction_target(link).ok();
        platform::create_junction(link, target)?;
        self.undo.push(Undo::Link(link.to_path_buf(), was));
        Ok(())
    }

    /// Best effort, newest first.
    fn undo(self) {
        for step in self.undo.into_iter().rev() {
            let _ = match step {
                Undo::Rename(from, to) => rename_patiently(&from, &to).ok(),
                Undo::Link(link, Some(target)) => platform::create_junction(&link, &target).ok(),
                Undo::Link(link, None) => platform::remove_junction(&link).ok(),
                Undo::RemoveEmptyDir(dir) => fs::remove_dir(dir).ok(),
            };
        }
    }
}

/// Move what npm put in `from` into the folder `to`, package by package.
fn merge_globals(journal: &mut Journal, from: &Path, to: &Path) -> crate::Result<()> {
    let list = |dir: &Path| -> crate::Result<Vec<OsString>> {
        match fs::read_dir(dir) {
            Ok(entries) => entries
                .map(|e| e.map(|e| e.file_name()).map_err(|e| io_error(dir, e)))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(io_error(dir, e)),
        }
    };
    for name in list(from)? {
        if name != "node_modules" {
            journal.replace(&from.join(&name), &to.join(&name))?;
        }
    }
    for name in list(&from.join("node_modules"))? {
        let dest = to.join("node_modules").join(&name);
        journal.replace(&from.join("node_modules").join(&name), &dest)?;
    }
    Ok(())
}

/// `path` with `entry` at its end, unless it is there already.
fn with_entry(path: &str, entry: &str) -> String {
    if platform::path_contains(path, entry) {
        path.to_string()
    } else if path.is_empty() || path.ends_with(';') {
        format!("{path}{entry}")
    } else {
        format!("{path};{entry}")
    }
}

impl Sandbox {
    fn node_installer_dir(&self) -> PathBuf {
        self.program_files().join("nodejs")
    }
    fn appdata_npm(&self) -> PathBuf {
        self.user_dir().join("AppData").join("Roaming").join("npm")
    }
    fn nvm_home(&self) -> PathBuf {
        self.user_dir().join("AppData").join("Local").join("nvm")
    }
    fn nvm_link(&self) -> PathBuf {
        self.root().join("nvm4w").join("nodejs")
    }

    /// What is installed in the sandbox, and which failures are switched on.
    pub fn status(&self) -> Result<SandboxStatus, SandboxError> {
        let machine = self.load()?;
        let names = |prefix: &Path| -> Vec<String> {
            globals::list_packages(&prefix.join("node_modules"))
                .into_iter()
                .map(|p| p.name)
                .collect()
        };
        let mut installs: Vec<SandboxInstall> = machine
            .records
            .iter()
            .map(|r| SandboxInstall {
                kind: SandboxKind::NodeInstaller,
                version: r.version.clone(),
                dir: r.dir.trim_end_matches('\\').to_string(),
                globals: names(&self.appdata_npm()),
            })
            .collect();
        if machine.env.contains_key("NVM_HOME") {
            let mut nvm: Vec<SandboxInstall> = fs::read_dir(self.nvm_home())
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let dir = e.path();
                    let version = e.file_name().to_str()?.strip_prefix('v')?.to_string();
                    dir.join("node.exe").is_file().then(|| SandboxInstall {
                        kind: SandboxKind::NvmWindows,
                        version,
                        globals: names(&dir),
                        dir: dir.display().to_string(),
                    })
                })
                .collect();
            nvm.sort_by(|a, b| crate::detect::toolchains::cmp_versions(&a.version, &b.version));
            installs.extend(nvm);
        }
        Ok(SandboxStatus {
            active: true,
            root: Some(self.root().display().to_string()),
            installs,
            failures: machine.failures,
        })
    }

    pub fn set_failures(&self, failures: Failures) -> Result<SandboxStatus, SandboxError> {
        let _lock = change_lock(&self.change)?;
        self.update(|m| m.failures = failures)?;
        self.status()
    }

    /// Delete the sandbox and make it again, empty. `dev\cache` stays.
    pub fn reset(&self) -> Result<SandboxStatus, SandboxError> {
        let _lock = change_lock(&self.change)?;
        // A damaged machine.json must not stop the reset that repairs it.
        let before = self.load().unwrap_or_default();
        // Windows cannot delete the folder a process is in.
        let cwd = std::env::current_dir().ok();
        let inside = cwd.as_ref().is_some_and(|c| c.starts_with(self.root()));
        if inside {
            std::env::set_current_dir(self.dev_dir()).map_err(|e| io_error(self.dev_dir(), e))?;
        }
        let done = self.delete(self.root()).and_then(|()| self.initialise());
        if let Some(cwd) = cwd.filter(|_| inside) {
            let _ = std::env::set_current_dir(cwd);
        }
        done?;
        self.follow(&before, &Machine::default());
        self.status()
    }

    /// Put a Node.js where the chosen installer would have put it. A failure leaves the
    /// sandbox as it was.
    pub fn add(
        &self,
        kind: SandboxKind,
        version: &str,
        globals: bool,
        deps: &AddDeps,
    ) -> Result<SandboxStatus, SandboxError> {
        let _lock = change_lock(&self.change)?;
        let scratch = self.tmp_dir().join("add");
        self.delete(&scratch)?;
        make_dirs(&scratch)?;
        let mut journal = Journal::new(&scratch);
        let done = self.place(kind, version, globals, deps, &scratch, &mut journal);
        if done.is_err() {
            journal.undo();
        }
        // Leftovers here are harmless and go with the next add or reset.
        let _ = self.delete(&scratch);
        done?;
        self.status()
    }

    fn place(
        &self,
        kind: SandboxKind,
        spec: &str,
        globals: bool,
        deps: &AddDeps,
        scratch: &Path,
        journal: &mut Journal,
    ) -> Result<(), SandboxError> {
        let machine = self.load()?;
        let (version, staged) = (deps.get_node)(spec, scratch, &self.cache_dir())?;
        if !paths::is_safe_version_name(&version) {
            return Err(Error::InvalidVersion(version).into());
        }
        if !staged.join("node.exe").is_file() {
            return Err(SandboxError::io(format!(
                "there is no node.exe in {}",
                staged.display()
            )));
        }
        let environment = self.environment(&machine, std::env::vars_os());
        let install_globals = |prefix: &Path| -> Result<(), SandboxError> {
            make_dirs(prefix)?;
            (deps.install_globals)(&staged, prefix, &environment).map_err(|message| {
                if machine.failures.offline || is_network_error(&message) {
                    SandboxError::offline(message)
                } else {
                    SandboxError {
                        code: ErrorCode::Io,
                        message,
                        hint: None,
                    }
                }
            })
        };

        match kind {
            SandboxKind::NodeInstaller => {
                let npm = staged.join("node_modules").join("npm");
                make_dirs(&npm)?;
                let npmrc = npm.join("npmrc");
                fs::write(&npmrc, "prefix=${APPDATA}\\npm\r\n").map_err(|e| io_error(&npmrc, e))?;
                let staged_globals = scratch.join("globals");
                if globals {
                    install_globals(&staged_globals)?;
                }
                let dir = self.node_installer_dir();
                let prefix = self.appdata_npm();
                journal.replace(&staged, &dir)?;
                journal.dirs(&prefix)?;
                merge_globals(journal, &staged_globals, &prefix)?;

                let dir = dir.display().to_string();
                let prefix = prefix.display().to_string();
                self.update(|m| {
                    m.products.retain(|p| p.code != PRODUCT_CODE);
                    m.products.push(PretendProduct {
                        code: PRODUCT_CODE.into(),
                        name: "Node.js".into(),
                        version: version.clone(),
                        uninstall: format!("MsiExec.exe /I{PRODUCT_CODE}"),
                    });
                    m.records = vec![PretendRecord {
                        dir: format!(r"{dir}\"),
                        version: version.clone(),
                    }];
                    m.machine_path = with_entry(&m.machine_path, &dir);
                    m.user_path = with_entry(&m.user_path, &prefix);
                })?;
            }
            SandboxKind::NvmWindows => {
                if globals {
                    install_globals(&staged)?;
                }
                let home = self.nvm_home();
                let link = self.nvm_link();
                let dir = home.join(format!("v{version}"));
                journal.replace(&staged, &dir)?;
                let settings = scratch.join("settings.txt");
                let text = format!(
                    "root: {}\r\npath: {}\r\narch: 64\r\nproxy: none\r\n",
                    home.display(),
                    link.display()
                );
                fs::write(&settings, text).map_err(|e| io_error(&settings, e))?;
                journal.replace(&settings, &home.join("settings.txt"))?;
                journal.link(&link, &dir)?;
                self.update(|m| {
                    m.env.insert("NVM_HOME".into(), home.display().to_string());
                    m.env
                        .insert("NVM_SYMLINK".into(), link.display().to_string());
                    m.user_path = with_entry(&m.user_path, "%NVM_HOME%");
                    m.user_path = with_entry(&m.user_path, "%NVM_SYMLINK%");
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn npm_is_run_with_the_sandbox_environment_only() {
        let environment = vec![
            ("Path".to_string(), OsString::from(r"C:\sandbox\path")),
            ("APPDATA".to_string(), OsString::from(r"C:\sandbox\appdata")),
        ];
        let cmd = globals_command(
            Path::new(r"C:\sandbox\node"),
            Path::new(r"C:\sandbox\prefix"),
            &environment,
        );
        let vars: std::collections::BTreeMap<String, String> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().to_uppercase(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(vars["PATH"], r"C:\sandbox\node;C:\sandbox\path");
        assert_eq!(vars["NPM_CONFIG_PREFIX"], r"C:\sandbox\prefix");
        assert_eq!(vars["APPDATA"], r"C:\sandbox\appdata");
        assert!(
            cmd.get_program()
                .to_string_lossy()
                .starts_with(r"C:\sandbox\node")
        );
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
        for want in ["install", "-g", "cowsay", "semver"] {
            assert!(args.iter().any(|a| a == want), "{want}: {args:?}");
        }
    }

    #[test]
    fn moving_an_install_waits_for_a_file_that_is_briefly_held_open() {
        let t = tempfile::tempdir().unwrap();
        let (new, dest) = (t.path().join("new"), t.path().join("dest"));
        fs::create_dir(&new).unwrap();
        fs::write(new.join("node.exe"), "x").unwrap();
        let held = fs::File::open(new.join("node.exe")).unwrap();
        let mut held = Some(held);
        install::extract::before_retry(move || drop(held.take()));
        let mut journal = Journal::new(&t.path().join("scratch"));
        journal.replace(&new, &dest).unwrap();
        assert!(dest.join("node.exe").is_file());
    }

    #[test]
    fn a_path_entry_is_added_once() {
        assert_eq!(with_entry("", r"C:\a"), r"C:\a");
        assert_eq!(with_entry("x;", r"C:\a"), r"x;C:\a");
        assert_eq!(with_entry(r"c:\A\;y", r"C:\a"), r"c:\A\;y");
    }

    proptest! {
        #[test]
        fn network_errors_are_found_in_any_output(a in "\\PC{0,30}", b in "\\PC{0,30}") {
            let _ = is_network_error(&a);
            let message = format!("{a} ENOTFOUND {b}");
            prop_assert!(is_network_error(&message));
        }
    }
}
