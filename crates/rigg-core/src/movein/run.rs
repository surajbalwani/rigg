//! The move job (`docs/api/move.md`, "The job" and "Removing").

use super::guard::{self, Expected, Facts};
use super::scan::{Found, Inventory, Route, inventory, real};
use super::{FoundVersion, Machine, RecycleError};
use crate::adopt::{self, AdoptError, AdoptProgress};
use crate::detect::toolchains::InstallSource;
use crate::globals::{self, GlobalPackage};
use crate::install::{CancelToken, Progress};
use crate::ops::{self, Env, OpError};
use crate::setup::{self, SetupEnv};
use crate::{Tool, config, paths, platform};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoveMode {
    Everything,
    Fresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoveStep {
    Install,
    Copy,
    Tools,
    Path,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LeftReason {
    Declined,
    InUse,
    Failed,
    Manual,
    Restart,
    Profile,
    Tool,
}

/// Something the job left behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    /// `MoveGroup.id`; `None` for something that is not a group.
    pub group: Option<String>,
    pub name: String,
    pub reason: LeftReason,
    /// One sentence, root cause first.
    pub message: String,
    pub step: Option<LeftStep>,
    /// Running the same mode again can fix it.
    pub retry: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftStep {
    pub text: String,
    pub command: Option<String>,
    pub open_apps: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moved {
    /// Now in rigg because of this job (also those that were there already).
    pub versions: Vec<String>,
    /// Brought along.
    pub tools: Vec<String>,
    /// Empty: done.
    pub left: Vec<Left>,
}

#[derive(Debug, Clone)]
pub enum MoveEvent {
    /// Before each step. `index` counts from 1.
    Step {
        step: MoveStep,
        name: String,
        index: usize,
        total: usize,
        can_stop: bool,
    },
    Adopt(AdoptProgress),
    Install(Progress),
    Log(String),
}

/// Why the job stopped. Nothing was removed in any of these cases.
#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error("what is installed on this PC has changed since it was shown")]
    Stale,
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Adopt(AdoptError),
    #[error(transparent)]
    Op(#[from] OpError),
    #[error(transparent)]
    Core(#[from] crate::Error),
    #[error("{0}")]
    Path(String),
}

/// Move or remove the installs of the scan `scan_id` into `env.home`.
pub fn run(
    env: &Env,
    machine: &dyn Machine,
    mode: MoveMode,
    scan_id: &str,
    cancel: &CancelToken,
    on: &dyn Fn(MoveEvent),
) -> Result<Moved, MoveError> {
    let inventory = inventory(machine, &env.home)?;
    if inventory.scan.id != scan_id {
        return Err(MoveError::Stale);
    }
    let mut job = Job {
        env,
        machine,
        cancel,
        on,
        index: 0,
        total: 0,
        copied: Vec::new(),
        out: Moved::default(),
    };
    match mode {
        MoveMode::Everything => job.everything(&inventory)?,
        MoveMode::Fresh => job.fresh(&inventory)?,
    }
    Ok(job.out)
}

/// A folder of global packages, and the rigg version they go into.
struct Unit<'a> {
    /// The group it belongs to; `None` for npm's shared folder.
    group: Option<&'a str>,
    version: Option<String>,
    node_modules: PathBuf,
}

/// Something to remove.
enum Target<'a> {
    Group(&'a Found),
    Shared(&'a Path),
}

impl Target<'_> {
    fn name(&self) -> &str {
        match self {
            Target::Group(f) => gone(f),
            Target::Shared(_) => SHARED_NAME,
        }
    }
}

/// What goes when `f` is removed: the installer leaves Node.js, and the rest are themselves.
fn gone(f: &Found) -> &str {
    match f.group.source {
        InstallSource::NodeInstaller => "Node.js",
        _ => &f.group.name,
    }
}

const SHARED_NAME: &str = "npm's shared folder";

/// Permission late, so a "no" never leaves the rest half done. The shared folder after all of
/// them: it only goes when every Node.js that uses it did.
fn removal_order<'a>(groups: Vec<&'a Found>, shared: Option<&'a Path>) -> Vec<Target<'a>> {
    let (last, first): (Vec<_>, Vec<_>) = groups.into_iter().partition(|f| f.route.asks());
    first
        .into_iter()
        .chain(last)
        .map(Target::Group)
        .chain(shared.map(Target::Shared))
        .collect()
}

/// A route that did not get there.
struct Stop {
    reason: LeftReason,
    message: String,
}

fn stop(reason: LeftReason, message: String) -> Stop {
    Stop { reason, message }
}

fn failed(message: String) -> Stop {
    stop(LeftReason::Failed, message)
}

/// Exit codes: learn.microsoft.com/windows/win32/msi/error-codes
fn exit(ran: crate::Result<Option<i32>>, name: &str) -> Result<(), Stop> {
    match ran {
        // 1605: it was already uninstalled.
        Ok(Some(0 | 1605)) => Ok(()),
        Ok(Some(3010 | 1641)) => Err(stop(
            LeftReason::Restart,
            format!("Windows has to restart to finish removing {name}."),
        )),
        Ok(Some(1602 | 1223)) => Err(stop(
            LeftReason::Declined,
            format!("You said no to Windows, so {name} is still installed."),
        )),
        Ok(Some(1618)) => Err(failed(format!(
            "Another install or uninstall is running, so {name} was not removed."
        ))),
        Ok(Some(code)) => Err(failed(format!(
            "The uninstaller of {name} failed with error {code}."
        ))),
        Ok(None) => Err(failed(format!(
            "The uninstaller of {name} is still running; finish it in its own window."
        ))),
        Err(e) => Err(failed(format!(
            "The uninstaller of {name} did not run: {e}."
        ))),
    }
}

fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| platform::is_reparse_point(&m))
}

/// Copy a package folder. A link inside it is refused: what it points to is not ours to copy.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if is_link(from) {
        return Err(std::io::Error::other("it is a link to a folder elsewhere"));
    }
    if !std::fs::symlink_metadata(from)?.is_dir() {
        std::fs::copy(from, to)?;
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let name = entry?.file_name();
        copy_tree(&from.join(&name), &to.join(&name))?;
    }
    Ok(())
}

/// Copy one package of `node_modules`, and npm's launcher files beside that folder, into the
/// rigg version in `version_dir`. What the version already has is kept, unless `replace`.
fn bring(
    node_modules: &Path,
    package: &str,
    bins: &[String],
    version_dir: &Path,
    replace: bool,
) -> std::io::Result<()> {
    let relative: PathBuf = package.split('/').collect();
    let to = version_dir.join("node_modules").join(&relative);
    if replace || !to.exists() {
        let parent = to.parent().unwrap_or(version_dir);
        std::fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(
            ".rigg-{}.tmp",
            to.file_name().unwrap_or_default().to_string_lossy()
        ));
        // Only ever a left-over of our own.
        let _ = std::fs::remove_dir_all(&tmp);
        let copied = copy_tree(&node_modules.join(&relative), &tmp).and_then(|()| {
            if to.exists() {
                std::fs::remove_dir_all(&to)?;
            }
            std::fs::rename(&tmp, &to)
        });
        if let Err(e) = copied {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    }
    let Some(prefix) = node_modules.parent() else {
        return Ok(());
    };
    for bin in bins {
        for name in [bin.clone(), format!("{bin}.cmd"), format!("{bin}.ps1")] {
            let (from, to) = (prefix.join(&name), version_dir.join(&name));
            if from.is_file() && (replace || !to.exists()) {
                std::fs::copy(&from, &to)?;
            }
        }
    }
    Ok(())
}

/// A PATH entry or folder, for comparing as text: what it names may be gone already.
fn norm(entry: &str) -> String {
    let entry = entry.trim().trim_matches('"').replace('/', "\\");
    format!("{}\\", entry.trim_end_matches('\\').to_lowercase())
}

/// The user PATH after removing: the entries of `before` that are gone from `after` and still
/// exist come back, and those inside a removed folder go. `before` holds each entry with its
/// expanded form.
fn tidy(
    before: &[(String, String)],
    after: &str,
    removed: &[String],
    expand: &dyn Fn(&str) -> String,
) -> String {
    let removed: Vec<String> = removed.iter().map(|r| norm(r)).collect();
    let dead = |expanded: &str| {
        removed
            .iter()
            .any(|r| norm(expanded).starts_with(r.as_str()))
    };
    let mut kept: Vec<&str> = after
        .split(';')
        .filter(|entry| {
            let expanded = before
                .iter()
                .find(|(raw, _)| raw.eq_ignore_ascii_case(entry))
                .map_or_else(|| expand(entry), |(_, x)| x.clone());
            entry.trim().is_empty() || !dead(&expanded)
        })
        .collect();
    for (raw, expanded) in before {
        if !kept.iter().any(|k| norm(k) == norm(raw))
            && !dead(expanded)
            && Path::new(expanded).is_dir()
        {
            kept.push(raw);
        }
    }
    let mut out = kept.join(";");
    while out.starts_with(';') {
        out.remove(0);
    }
    out
}

const VARIABLES: [&str; 4] = ["NVM_HOME", "NVM_SYMLINK", "VOLTA_HOME", "FNM_DIR"];

/// The line of a PowerShell profile that still starts fnm: file, line number, text.
fn fnm_profiles(machine: &dyn Machine) -> Vec<(PathBuf, usize, String)> {
    let roots = [machine.env("USERPROFILE"), machine.env("OneDrive")];
    let mut out = Vec::new();
    for root in roots.into_iter().flatten() {
        for shell in ["PowerShell", "WindowsPowerShell"] {
            for name in ["Microsoft.PowerShell_profile.ps1", "profile.ps1"] {
                let file = Path::new(&root).join("Documents").join(shell).join(name);
                let Ok(text) = std::fs::read_to_string(&file) else {
                    continue;
                };
                let line = text.lines().enumerate().find(|(_, line)| {
                    !line.trim_start().starts_with('#') && line.contains("fnm env")
                });
                if let Some((n, line)) = line {
                    out.push((file, n + 1, line.trim().to_string()));
                }
            }
        }
    }
    out
}

struct Job<'a> {
    env: &'a Env,
    machine: &'a dyn Machine,
    cancel: &'a CancelToken,
    on: &'a dyn Fn(MoveEvent),
    index: usize,
    total: usize,
    /// The versions this job copied; rigg had the others before.
    copied: Vec<String>,
    out: Moved,
}

impl Job<'_> {
    fn check_cancel(&self) -> Result<(), MoveError> {
        self.cancel.check().map_err(|_| MoveError::Cancelled)
    }

    fn step(&mut self, step: MoveStep, name: &str) {
        self.index += 1;
        (self.on)(MoveEvent::Step {
            step,
            name: name.to_string(),
            index: self.index,
            total: self.total,
            can_stop: step != MoveStep::Remove,
        });
    }

    fn log(&self, line: String) {
        (self.on)(MoveEvent::Log(line));
    }

    fn installed(&self) -> crate::Result<Vec<String>> {
        paths::installed_versions_in(&self.env.home, Tool::Node)
    }

    fn version_dir(&self, version: &str) -> crate::Result<PathBuf> {
        paths::version_dir_in(&self.env.home, Tool::Node, version)
    }

    fn default_version(&self) -> crate::Result<Option<String>> {
        config::get_default(&self.env.home.join("config.toml"), Tool::Node)
    }

    fn everything(&mut self, inventory: &Inventory) -> Result<(), MoveError> {
        let scan = &inventory.scan;
        // Each version once, the active one first: it becomes rigg's default when there is none.
        let mut wanted: Vec<&FoundVersion> = inventory
            .found
            .iter()
            .flat_map(|f| &f.group.versions)
            .collect();
        wanted.sort_by_key(|v| !v.active);
        let mut seen = Vec::new();
        wanted.retain(|v| {
            let new = !seen.contains(&v.version);
            seen.push(v.version.clone());
            new
        });
        let have = self.installed()?;
        let copies: Vec<&FoundVersion> = wanted
            .iter()
            .copied()
            .filter(|v| !have.contains(&v.version))
            .collect();
        let units = self.units(inventory)?;
        let has_tools = units.iter().any(|(_, names)| !names.is_empty())
            || inventory
                .found
                .iter()
                .any(|f| f.group.source == InstallSource::Volta && !f.group.tools.is_empty());
        let removable = inventory
            .found
            .iter()
            .filter(|f| f.route != Route::Manual && f.unread.is_empty())
            .count()
            + usize::from(scan.shared_dir.is_some());
        self.total =
            copies.len() + usize::from(has_tools) + usize::from(scan.needs_path) + removable;

        let deps = self
            .env
            .adopt_deps
            .clone()
            .with_shim_source(self.env.shim_source.clone());
        // Asked before copying: adopt sets a default of its own when there is none.
        let had_default = self.default_version()?.is_some();
        for v in copies {
            self.check_cancel()?;
            self.step(MoveStep::Copy, &format!("Node {}", v.version));
            let on = self.on;
            adopt::adopt(
                &self.env.home,
                Path::new(&v.dir),
                &deps,
                &|p| on(MoveEvent::Adopt(p)),
                self.cancel,
            )
            .map_err(|e| match e {
                AdoptError::Cancelled => MoveError::Cancelled,
                e => MoveError::Adopt(e),
            })?;
            self.copied.push(v.version.clone());
        }
        self.out.versions = wanted.iter().map(|v| v.version.clone()).collect();
        if let Some(first) = wanted.first()
            && !had_default
        {
            ops::set_default_node(&self.env.home, &first.version)?;
        }

        // Which folders could not give up all their tools.
        let mut kept: Vec<Option<String>> = Vec::new();
        if has_tools {
            self.check_cancel()?;
            self.step(MoveStep::Tools, "global tools");
            self.tools(inventory, &units, &mut kept)?;
        }
        self.add_path(scan.needs_path)?;

        let have = self.installed()?;
        let mut groups = Vec::new();
        for f in &inventory.found {
            let id = Some(f.group.id.clone());
            if self.all_read(f)
                && !kept.contains(&id)
                && f.group.versions.iter().all(|v| have.contains(&v.version))
            {
                groups.push(f);
            }
        }
        let shared = scan
            .shared_dir
            .as_deref()
            .filter(|_| !kept.contains(&None))
            .map(Path::new);
        self.remove(removal_order(groups, shared), &inventory.found)
    }

    fn fresh(&mut self, inventory: &Inventory) -> Result<(), MoveError> {
        let scan = &inventory.scan;
        let removable = inventory
            .found
            .iter()
            .filter(|f| f.route != Route::Manual && f.unread.is_empty())
            .count()
            + usize::from(scan.shared_dir.is_some());
        self.total = 1 + usize::from(scan.needs_path) + removable;

        self.check_cancel()?;
        let on = self.on;
        let plan = ops::plan_install(self.env, "latest", &mut || {}, &mut |note| {
            on(MoveEvent::Log(note.to_string()))
        })?;
        self.step(MoveStep::Install, &format!("Node {}", plan.version));
        ops::install_planned(self.env, &plan, self.cancel, &mut |p| {
            on(MoveEvent::Install(p))
        })
        .map_err(|e| match e {
            crate::Error::Cancelled => MoveError::Cancelled,
            e => MoveError::Core(e),
        })?;
        ops::set_default_node(&self.env.home, &plan.version)?;
        ops::after_install(self.env, &plan.version, &mut |w| self.log(w))?;
        self.out.versions = vec![plan.version];
        self.add_path(scan.needs_path)?;

        let shared = scan.shared_dir.as_deref().map(Path::new);
        let mut groups: Vec<&Found> = inventory.found.iter().collect();
        groups.retain(|f| self.all_read(f));
        self.remove(removal_order(groups, shared), &inventory.found)
    }

    /// Only what the window showed is removed: with a version it could not show, `f` stays.
    fn all_read(&mut self, f: &Found) -> bool {
        if !f.unread.is_empty() {
            let why = format!(
                "A version in {} could not be read, so nothing of it was removed.",
                f.group.name
            );
            self.leave(f, failed(why), false);
        }
        f.unread.is_empty()
    }

    /// The same change as `apply_setup`.
    fn add_path(&mut self, needed: bool) -> Result<(), MoveError> {
        if !needed {
            return Ok(());
        }
        self.check_cancel()?;
        self.step(MoveStep::Path, "PATH");
        let machine = self.machine;
        let lookup = |name: &str| machine.env(name);
        let setup_env = SetupEnv {
            store: machine.paths(),
            home: &self.env.home,
            shim_source: self.env.shim_source.as_deref(),
            exists: &|p| p.is_file(),
            process_path: "",
            env: &lookup,
        };
        let current = machine.paths().read_user()?.unwrap_or_default();
        setup::apply(&setup_env, &current).map_err(|e| MoveError::Path(e.message))?;
        Ok(())
    }

    /// The folders whose packages are copied, each with the packages in it.
    fn units<'a>(
        &self,
        inventory: &'a Inventory,
    ) -> crate::Result<Vec<(Unit<'a>, Vec<GlobalPackage>)>> {
        let mut units = Vec::new();
        for f in &inventory.found {
            for (version, node_modules) in &f.modules {
                units.push(Unit {
                    group: Some(&f.group.id),
                    version: Some(version.clone()),
                    node_modules: node_modules.clone(),
                });
            }
        }
        if let Some(dir) = &inventory.scan.shared_dir {
            // Into the version made from the install that used the folder.
            let used_by = [InstallSource::NodeInstaller, InstallSource::Scoop]
                .iter()
                .find_map(|s| inventory.found.iter().find(|f| f.group.source == *s))
                .and_then(|f| f.group.versions.first())
                .map(|v| v.version.clone());
            units.push(Unit {
                group: None,
                version: used_by,
                node_modules: Path::new(dir).join("node_modules"),
            });
        }
        Ok(units
            .into_iter()
            .map(|u| {
                let packages = globals::list_packages(&u.node_modules);
                (u, packages)
            })
            .collect())
    }

    fn tool_left(&mut self, group: Option<&str>, name: &str, why: String, retry: bool) {
        self.out.left.push(Left {
            group: group.map(str::to_string),
            name: name.to_string(),
            reason: LeftReason::Tool,
            message: format!("{name} could not be brought along because {why}."),
            step: None,
            retry,
        });
    }

    fn tools(
        &mut self,
        inventory: &Inventory,
        units: &[(Unit<'_>, Vec<GlobalPackage>)],
        kept: &mut Vec<Option<String>>,
    ) -> Result<(), MoveError> {
        let mut touched = Vec::new();
        for (unit, packages) in units {
            let version = match &unit.version {
                Some(v) => Some(v.clone()),
                None => self.default_version()?,
            };
            for package in packages {
                self.check_cancel()?;
                let result = match &version {
                    Some(v) => {
                        let dir = self.version_dir(v)?;
                        touched.push(v.clone());
                        // The shared copy is the one that ran, not the one Node.js came with.
                        let replace = unit.group.is_none() && self.copied.contains(v);
                        let from = &unit.node_modules;
                        bring(from, &package.name, &package.bins, &dir, replace).map_err(|e| {
                            let linked = is_link(&from.join(&package.name));
                            (e.to_string(), !linked)
                        })
                    }
                    None => Err(("rigg has no default Node.js".to_string(), true)),
                };
                match result {
                    Ok(()) => self.out.tools.push(package.name.clone()),
                    Err((why, retry)) => {
                        kept.push(unit.group.map(str::to_string));
                        self.tool_left(unit.group, &package.name, why, retry);
                    }
                }
            }
        }
        for f in &inventory.found {
            if f.group.source == InstallSource::Volta {
                self.volta_tools(f, kept, &mut touched)?;
            }
        }
        touched.sort();
        touched.dedup();
        for version in touched {
            match globals::refresh_bins(&self.env.home, &version, self.env.shim_source.as_deref()) {
                Ok(r) => r.warnings.into_iter().for_each(|w| self.log(w)),
                Err(e) => self.log(format!("could not update the commands of your tools: {e}")),
            }
        }
        self.out.tools.sort();
        self.out.tools.dedup();
        Ok(())
    }

    /// Volta's files depend on how Volta runs them: npm installs the same version again.
    fn volta_tools(
        &mut self,
        f: &Found,
        kept: &mut Vec<Option<String>>,
        touched: &mut Vec<String>,
    ) -> Result<(), MoveError> {
        let have = self.installed()?;
        let active = f
            .group
            .versions
            .iter()
            .find(|v| v.active && have.contains(&v.version))
            .map(|v| v.version.clone());
        let Some(version) = active.or(self.default_version()?) else {
            return Ok(());
        };
        let dir = self.version_dir(&version)?;
        for tool in &f.group.tools {
            self.check_cancel()?;
            if !dir.join("node_modules").join(&tool.name).is_dir() {
                let args = globals::install_args(&tool.name, tool.version.as_deref());
                let on = self.on;
                let ran = self.env.npm.run(
                    &dir,
                    &args,
                    &mut |line| on(MoveEvent::Log(line.to_string())),
                    self.cancel,
                );
                if !matches!(&ran, Ok(r) if r.code == Some(0)) {
                    self.check_cancel()?;
                    kept.push(Some(f.group.id.clone()));
                    let why = "npm could not install it".to_string();
                    self.tool_left(Some(&f.group.id), &tool.name, why, true);
                    continue;
                }
                touched.push(version.clone());
            }
            self.out.tools.push(tool.name.clone());
        }
        Ok(())
    }

    fn leave(&mut self, f: &Found, why: Stop, retry: bool) {
        self.out.left.push(Left {
            group: Some(f.group.id.clone()),
            name: gone(f).to_string(),
            reason: why.reason,
            message: why.message,
            step: Some(LeftStep {
                text: f.group.step.text.clone(),
                command: f.group.step.command.clone(),
                open_apps: f.group.step.open_apps,
            }),
            retry,
        });
    }

    /// Remove, then tidy the environment. Cancelling is ignored from here on.
    fn remove(&mut self, targets: Vec<Target<'_>>, found: &[Found]) -> Result<(), MoveError> {
        self.check_cancel()?;
        let machine = self.machine;
        let expand = |entry: &str| crate::sandbox::expand(entry, &|n| machine.env(n));
        let before: Vec<(String, String)> = machine
            .paths()
            .read_user()?
            .unwrap_or_default()
            .split(';')
            .filter(|e| !e.trim().is_empty())
            .map(|e| (e.to_string(), expand(e)))
            .collect();
        let variables: Vec<(&str, String)> = VARIABLES
            .iter()
            .filter_map(|n| Some((*n, machine.env(n)?)))
            .collect();
        let mut removed: Vec<String> = Vec::new();
        for target in targets {
            // A Node.js that stays still needs its tools. Managers keep theirs by version.
            let in_use = |f: &Found| !f.group.whole_manager && !removed.contains(&f.group.root);
            if matches!(target, Target::Shared(_)) && found.iter().any(in_use) {
                continue;
            }
            let manual = matches!(&target, Target::Group(f) if f.route == Route::Manual);
            if !manual {
                self.step(MoveStep::Remove, target.name());
            }
            match target {
                Target::Shared(dir) => {
                    match self.recycle(dir, Expected::SharedNpm, &names(dir), SHARED_NAME) {
                        Ok(()) => removed.push(dir.to_string_lossy().into_owned()),
                        Err(why) => self.out.left.push(Left {
                            group: None,
                            name: SHARED_NAME.to_string(),
                            reason: why.reason,
                            message: why.message,
                            step: Some(LeftStep {
                                text: format!("Delete the folder {}.", dir.display()),
                                command: None,
                                open_apps: false,
                            }),
                            retry: true,
                        }),
                    }
                }
                Target::Group(f) => {
                    if manual {
                        let why = stop(
                            LeftReason::Manual,
                            format!(
                                "rigg has no safe way to remove {}, so it is still there.",
                                f.group.name
                            ),
                        );
                        self.leave(f, why, false);
                        continue;
                    }
                    match self.route(f) {
                        Ok(link) => {
                            removed.push(f.group.root.clone());
                            removed.extend(link);
                        }
                        Err(why) => {
                            let retry = !matches!(why.reason, LeftReason::Restart);
                            self.leave(f, why, retry);
                        }
                    }
                }
            }
        }
        if !removed.is_empty() {
            self.tidy_environment(&before, &variables, &removed, &expand);
        }
        Ok(())
    }

    fn tidy_environment(
        &mut self,
        before: &[(String, String)],
        variables: &[(&str, String)],
        removed: &[String],
        expand: &dyn Fn(&str) -> String,
    ) {
        let mut problems = Vec::new();
        let store = self.machine.paths();
        let written = store.read_user().and_then(|after| {
            let after = after.unwrap_or_default();
            let path = tidy(before, &after, removed, expand);
            if path != after {
                store.write_user(&path)?;
                // Programs that miss it pick the PATH up when they restart.
                let _ = store.broadcast();
            }
            Ok(())
        });
        problems.extend(written.err().map(|e| e.to_string()));
        for (name, value) in variables {
            if removed.iter().any(|r| norm(value).starts_with(&norm(r)))
                && let Err(e) = self.machine.remove_variable(name)
            {
                problems.push(e.to_string());
            }
        }
        if !problems.is_empty() {
            self.out.left.push(Left {
                group: None,
                name: "PATH".to_string(),
                reason: LeftReason::Failed,
                message: format!(
                    "rigg could not tidy your environment: {}.",
                    problems.join("; ")
                ),
                step: None,
                retry: false,
            });
        }
    }

    /// Put `folder` in the Recycle Bin, if the guard agrees. `entries` are the names that
    /// were in it before anything ran: an uninstaller takes the telling files with it.
    fn recycle(
        &self,
        folder: &Path,
        expected: Expected,
        entries: &[String],
        name: &str,
    ) -> Result<(), Stop> {
        let env = |n: &str| self.machine.env(n).map(PathBuf::from);
        let (Some(user), Some(roaming), Some(local)) =
            (env("USERPROFILE"), env("APPDATA"), env("LOCALAPPDATA"))
        else {
            return Err(failed(format!(
                "rigg cannot tell which folders must stay, so {name} was not removed."
            )));
        };
        let mut protected = vec![user.clone(), roaming, local, user.join("AppData")];
        protected.extend(
            [
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramW6432",
                "ProgramData",
                "SystemRoot",
            ]
            .iter()
            .filter_map(|n| env(n)),
        );
        // Also where they really are, for a path that goes through a link.
        let real_ones: Vec<PathBuf> = protected.iter().map(|p| real(p)).collect();
        protected.extend(real_ones);
        let facts = Facts {
            real: real(folder),
            real_dir: folder.is_dir() && !is_link(folder),
            entries: entries.to_vec(),
        };
        guard::check_folder(folder, expected, &facts, &protected, &self.env.home)
            .map_err(|why| failed(format!("rigg will not remove {}: {why}.", folder.display())))?;
        self.machine.recycle(folder).map_err(|e| match e {
            RecycleError::InUse => stop(
                LeftReason::InUse,
                format!("Something is still using {name}. Close it, then try again."),
            ),
            RecycleError::Failed(why) => {
                failed(format!("{name} could not go to the Recycle Bin: {why}."))
            }
        })
    }

    /// Remove one group by its route. Returns the link that went with it, if any.
    fn route(&mut self, f: &Found) -> Result<Option<String>, Stop> {
        let name = gone(f);
        let root = Path::new(&f.group.root);
        let entries = names(root);
        let mut link_gone = None;
        match &f.route {
            Route::Manual => {}
            Route::Msi { code } => exit(self.machine.run_msi(code), name)?,
            Route::Nvm {
                uninstaller, link, ..
            } => {
                if let Some(exe) = uninstaller {
                    let args = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];
                    exit(self.machine.run_uninstaller(exe, &args), name)?;
                }
                if root.exists() {
                    self.recycle(root, Expected::Nvm, &entries, name)?;
                }
                if let Some(link) = link {
                    if is_link(link)
                        && let Err(e) = self.machine.remove_link(link)
                    {
                        let why = failed(format!("The link {} stayed: {e}.", link.display()));
                        self.leave(f, why, false);
                    }
                    link_gone = Some(link.to_string_lossy().into_owned());
                }
            }
            Route::Volta { code } => {
                if let Some(code) = code {
                    exit(self.machine.run_msi(code), name)?;
                }
                if root.exists() {
                    self.recycle(root, Expected::Volta, &entries, name)?;
                }
            }
            Route::Fnm { program, left } => {
                self.recycle(root, Expected::Fnm, &entries, name)?;
                if let Some((program, args)) = program {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    // Its versions are gone, so this doesn't stop the tidying, and another
                    // scan would not find fnm to try again.
                    if let Err(why) = exit(self.machine.run_manager(program, &args), name) {
                        self.leave(f, why, false);
                    }
                }
                if let Some(dir) = left {
                    let why = stop(
                        LeftReason::Manual,
                        format!(
                            "rigg does not know what installed fnm, so the program in {} stays.",
                            dir.display()
                        ),
                    );
                    self.leave(f, why, false);
                }
                for (file, line, text) in fnm_profiles(self.machine) {
                    self.out.left.push(Left {
                        group: Some(f.group.id.clone()),
                        name: name.to_string(),
                        reason: LeftReason::Profile,
                        message: "Your PowerShell profile still starts fnm, so a new terminal \
                                  will show an error."
                            .to_string(),
                        step: Some(LeftStep {
                            text: format!("Delete line {line} of {}: {text}", file.display()),
                            command: None,
                            open_apps: false,
                        }),
                        retry: false,
                    });
                }
            }
            Route::Scoop { scoop, app } => {
                exit(self.machine.run_manager(scoop, &["uninstall", app]), name)?;
            }
        }
        let still = f
            .group
            .versions
            .iter()
            .find(|v| Path::new(&v.dir).join("node.exe").is_file());
        match still {
            Some(v) => Err(failed(format!(
                "Removing {name} finished, but Node {} is still in {}.",
                v.version, v.dir
            ))),
            None => Ok(link_gone),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{Fake, node, package, write};
    use super::super::{MoveScan, Product, RecycleError, scan};
    use super::*;
    use crate::adopt::AdoptDeps;
    use crate::globals::{FnRunner, NpmRun};
    use crate::{Tool, config, shims};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    const INDEX: &str = r#"[
      {"version":"v24.12.0","date":"2025-12-01","files":["win-x64-zip"],"lts":"Krypton"},
      {"version":"v22.12.0","date":"2025-01-01","files":["win-x64-zip"],"lts":"Jod"}
    ]"#;

    type NpmCalls = Arc<Mutex<Vec<String>>>;

    struct Rig {
        f: Fake,
        env: Env,
        npm: NpmCalls,
        events: Mutex<Vec<MoveEvent>>,
    }

    impl Rig {
        fn new() -> Rig {
            let f = Fake::new();
            let src = f.dir(shims::SHIM_SOURCE_NAME);
            write(&src, "shim");
            let mut env = Env::new(f.home());
            env.dist_url = "http://127.0.0.1:1".into();
            env.arch = "x64".into();
            env.shim_source = Some(src);
            env.adopt_deps = AdoptDeps::new(
                |exe| {
                    let s = std::fs::read_to_string(exe).map_err(|e| e.to_string())?;
                    s.strip_prefix("EXE-")
                        .map(|v| format!("v{v}\n"))
                        .ok_or_else(|| "not a node".into())
                },
                |_| None,
            );
            let npm = NpmCalls::default();
            let calls = npm.clone();
            env.npm = Arc::new(FnRunner(
                move |dir: &Path, args: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                    let package = args.iter().find(|a| a.contains('@')).unwrap().clone();
                    calls.lock().unwrap().push(package.clone());
                    let (name, version) = package.rsplit_once('@').unwrap();
                    if name == "broken" {
                        return Ok(NpmRun {
                            code: Some(1),
                            stdout: String::new(),
                            stderr: vec!["npm error".into()],
                        });
                    }
                    super::super::testkit::package(&dir.join("node_modules"), name, version);
                    Ok(NpmRun {
                        code: Some(0),
                        stdout: String::new(),
                        stderr: Vec::new(),
                    })
                },
            ));
            Rig {
                f,
                env,
                npm,
                events: Mutex::default(),
            }
        }

        fn scan(&self) -> MoveScan {
            scan(&self.f, &self.env.home).unwrap()
        }

        fn run_with(
            &self,
            mode: MoveMode,
            cancel: &CancelToken,
            on: &dyn Fn(&MoveEvent),
        ) -> Result<Moved, MoveError> {
            let id = self.scan().id;
            run(&self.env, &self.f, mode, &id, cancel, &|e| {
                on(&e);
                self.events.lock().unwrap().push(e);
            })
        }

        fn go(&self, mode: MoveMode) -> Moved {
            self.run_with(mode, &CancelToken::new(), &|_| {}).unwrap()
        }

        fn version_dir(&self, v: &str) -> PathBuf {
            self.env.home.join("versions").join("node").join(v)
        }

        fn default(&self) -> Option<String> {
            config::get_default(&self.env.home.join("config.toml"), Tool::Node).unwrap()
        }

        fn steps(&self) -> Vec<(MoveStep, String, bool)> {
            let events = self.events.lock().unwrap();
            let mut out = Vec::new();
            let mut last = 0;
            for e in events.iter() {
                if let MoveEvent::Step {
                    step,
                    name,
                    index,
                    total,
                    can_stop,
                } = e
                {
                    assert_eq!(*index, last + 1);
                    assert!(index <= total);
                    last = *index;
                    out.push((*step, name.clone(), *can_stop));
                }
            }
            out
        }

        fn reasons(moved: &Moved) -> Vec<(&str, LeftReason, bool)> {
            moved
                .left
                .iter()
                .map(|l| (l.name.as_str(), l.reason, l.retry))
                .collect()
        }

        /// Nothing was asked of the machine and the PATH was not written.
        fn untouched(&self) {
            assert_eq!(self.f.calls(), Vec::<String>::new());
            assert!(self.f.store.writes().is_empty());
        }
    }

    /// nvm with 20 (active, with a tool) and 22.
    fn with_nvm(r: &Rig) -> PathBuf {
        let root = r.f.nvm(&["20.1.0", "22.2.0"]);
        let v20 = root.join("v20.1.0");
        package(&v20.join("node_modules"), "typescript", "5.0.0");
        write(&v20.join("typescript.cmd"), "@launcher");
        r.f.set_env("NVM_SYMLINK", &v20.to_string_lossy());
        r.f.store.set_user(r"%NVM_HOME%;%NVM_SYMLINK%;C:\keep");
        root
    }

    // ------------------------------------------------------------------ everything

    #[test]
    fn everything_copies_brings_tools_adds_path_and_removes() {
        let r = Rig::new();
        let root = with_nvm(&r);
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        assert_eq!(moved.versions, ["20.1.0", "22.2.0"], "as copied");
        assert_eq!(moved.tools, ["typescript"]);
        assert_eq!(r.default().as_deref(), Some("20.1.0"), "the active one");
        let v20 = r.version_dir("20.1.0");
        assert!(v20.join("node_modules/typescript/cli.js").is_file());
        assert!(v20.join("typescript.cmd").is_file());
        assert!(r.env.home.join("bin/node.exe").is_file());
        assert!(!root.exists());
        let bin = r.env.home.join("bin").to_string_lossy().into_owned();
        assert_eq!(r.f.store.user().unwrap(), format!(r"{bin};C:\keep"));
        assert_eq!(r.f.calls()[0], format!("recycle {}", root.display()));
        assert!(r.f.calls().contains(&"unset NVM_HOME".to_string()));
        assert!(r.f.calls().contains(&"unset NVM_SYMLINK".to_string()));
        use MoveStep::*;
        let steps = r.steps();
        let kinds: Vec<_> = steps.iter().map(|s| (s.0, s.2)).collect();
        assert_eq!(
            kinds,
            [
                (Copy, true),
                (Copy, true),
                (Tools, true),
                (Path, true),
                (Remove, false)
            ]
        );
        assert_eq!(steps[0].1, "Node 20.1.0");
        assert_eq!(steps[4].1, "nvm");
    }

    #[test]
    fn tools_are_merged_into_a_version_rigg_already_has() {
        let r = Rig::new();
        with_nvm(&r);
        let have = r.version_dir("20.1.0");
        node(&have, "20.1.0");
        package(&have.join("node_modules"), "serve", "1.0.0");
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.versions, ["20.1.0", "22.2.0"]);
        assert!(have.join("node_modules/typescript/cli.js").is_file());
        assert!(have.join("typescript.cmd").is_file());
        assert!(have.join("node_modules/serve").is_dir());
        assert_eq!(r.default().as_deref(), Some("20.1.0"));
        assert!(r.steps().iter().filter(|s| s.0 == MoveStep::Copy).count() == 1);
    }

    #[test]
    fn a_failed_copy_removes_nothing() {
        let r = Rig::new();
        let root = with_nvm(&r);
        // The copied node.exe cannot report its version.
        let id = r.scan().id;
        write(&root.join(r"v22.2.0\node.exe"), "garbage");
        let err = run(
            &r.env,
            &r.f,
            MoveMode::Everything,
            &id,
            &CancelToken::new(),
            &|_| {},
        )
        .unwrap_err();
        assert!(matches!(err, MoveError::Adopt(_)), "{err}");
        assert!(root.join(r"v20.1.0\node.exe").is_file());
        r.untouched();
    }

    #[test]
    fn a_path_that_cannot_be_written_removes_nothing() {
        let r = Rig::new();
        let root = with_nvm(&r);
        r.f.store.fail_write_user();
        let err = r
            .run_with(MoveMode::Everything, &CancelToken::new(), &|_| {})
            .unwrap_err();
        assert!(matches!(err, MoveError::Path(_)), "{err}");
        assert!(root.exists());
        assert!(r.f.calls().is_empty());
    }

    #[test]
    fn a_linked_package_stays_and_so_does_its_folder() {
        let r = Rig::new();
        let root = with_nvm(&r);
        let project = r.f.dir("project");
        package(&project, "mine", "1.0.0");
        let link = root.join(r"v20.1.0\node_modules\mine");
        crate::platform::create_junction(&link, &project.join("mine")).unwrap();
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("mine", LeftReason::Tool, false)]);
        assert!(root.exists());
        assert!(project.join("mine/cli.js").is_file());
        assert!(!r.f.calls().iter().any(|c| c.starts_with("recycle")));
        assert!(r.version_dir("22.2.0").is_dir());
    }

    #[test]
    fn shared_tools_go_to_the_installers_version_and_their_folder_goes_last() {
        let r = Rig::new();
        r.f.installer("24.1.0");
        let shared = r.f.dir(r"user\AppData\Roaming\npm");
        package(&shared.join("node_modules"), "eslint", "9.0.0");
        write(&shared.join("eslint"), "#!/bin/sh");
        write(&shared.join("eslint.cmd"), "@launcher");
        let root = with_nvm(&r);
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        assert_eq!(moved.tools, ["eslint", "typescript"]);
        assert!(r.version_dir("24.1.0").join("eslint.cmd").is_file());
        let calls = r.f.calls();
        let at = |start: &str| calls.iter().position(|c| c.starts_with(start)).unwrap();
        assert!(at(&format!("recycle {}", root.display())) < at("msi "));
        assert!(at("msi ") < at(&format!("recycle {}", shared.display())));
        assert!(!shared.exists());
    }

    #[test]
    fn the_shared_copy_of_a_tool_replaces_the_one_node_came_with_but_never_riggs_own() {
        for already_in_rigg in [false, true] {
            let r = Rig::new();
            let dir = r.f.installer("24.1.0");
            package(&dir.join("node_modules"), "typescript", "5.0.0");
            write(&dir.join("typescript.cmd"), "@old");
            let shared = r.f.dir(r"user\AppData\Roaming\npm");
            package(&shared.join("node_modules"), "typescript", "5.5.0");
            write(&shared.join("typescript"), "#!/bin/sh");
            write(&shared.join("typescript.cmd"), "@new");
            let version = r.version_dir("24.1.0");
            if already_in_rigg {
                node(&version, "24.1.0");
                package(&version.join("node_modules"), "typescript", "4.0.0");
                write(&version.join("typescript.cmd"), "@rigg");
            }
            let moved = r.go(MoveMode::Everything);
            assert_eq!(moved.left, []);
            let read = |p: &str| std::fs::read_to_string(version.join(p)).unwrap();
            let (v, launcher) = match already_in_rigg {
                true => ("4.0.0", "@rigg"),
                false => ("5.5.0", "@new"),
            };
            assert!(read("node_modules/typescript/package.json").contains(v));
            assert_eq!(read("typescript.cmd"), launcher);
        }
    }

    #[test]
    fn volta_tools_are_installed_again_at_the_same_version() {
        let r = Rig::new();
        let root = r.f.dir(r"user\AppData\Local\Volta");
        node(&root.join(r"tools\image\node\20.0.0"), "20.0.0");
        let packages = root.join(r"tools\image\packages");
        package(&packages.join(r"serve\node_modules"), "serve", "14.0.0");
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        assert_eq!(*r.npm.lock().unwrap(), ["serve@14.0.0"]);
        assert_eq!(moved.tools, ["serve"]);
        assert!(!root.exists());
    }

    #[test]
    fn a_volta_tool_npm_cannot_install_keeps_volta() {
        let r = Rig::new();
        let root = r.f.dir(r"user\AppData\Local\Volta");
        node(&root.join(r"tools\image\node\20.0.0"), "20.0.0");
        let packages = root.join(r"tools\image\packages");
        package(&packages.join(r"broken\node_modules"), "broken", "1.0.0");
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("broken", LeftReason::Tool, true)]);
        assert!(root.exists());
    }

    #[test]
    fn a_version_that_cannot_be_read_keeps_the_whole_manager() {
        let r = Rig::new();
        let root = with_nvm(&r);
        write(&root.join(r"vodd\node.exe"), "garbage");
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("nvm", LeftReason::Failed, false)]);
        assert!(root.exists());
    }

    // ------------------------------------------------------------------ fresh

    #[test]
    fn fresh_installs_the_latest_and_removes_everything() {
        let r = Rig::new();
        let root = with_nvm(&r);
        write(&r.env.home.join("cache/index.json"), INDEX);
        node(&r.version_dir("24.12.0"), "24.12.0");
        config::set_default(&r.env.home.join("config.toml"), Tool::Node, "20.0.0").unwrap();
        let moved = r.go(MoveMode::Fresh);
        assert_eq!(moved.versions, ["24.12.0"]);
        assert!(moved.tools.is_empty() && moved.left.is_empty());
        assert_eq!(r.default().as_deref(), Some("24.12.0"));
        assert!(!root.exists());
        assert!(!r.version_dir("20.1.0").exists());
        assert_eq!(r.steps()[0].0, MoveStep::Install);
    }

    #[test]
    fn fresh_keeps_a_manager_with_a_version_the_window_could_not_show() {
        let r = Rig::new();
        let root = with_nvm(&r);
        write(&root.join(r"vodd\node.exe"), "garbage");
        write(&r.env.home.join("cache/index.json"), INDEX);
        node(&r.version_dir("24.12.0"), "24.12.0");
        let moved = r.go(MoveMode::Fresh);
        assert_eq!(Rig::reasons(&moved), [("nvm", LeftReason::Failed, false)]);
        assert!(root.exists());
    }

    #[test]
    fn a_failed_install_removes_nothing() {
        let r = Rig::new();
        let root = with_nvm(&r);
        let err = r
            .run_with(MoveMode::Fresh, &CancelToken::new(), &|_| {})
            .unwrap_err();
        assert!(matches!(err, MoveError::Op(_)), "{err}");
        assert!(root.exists());
        r.untouched();
    }

    // ------------------------------------------------------------------ stale, cancel

    #[test]
    fn another_scan_than_the_one_shown_changes_nothing() {
        let r = Rig::new();
        with_nvm(&r);
        let err = run(
            &r.env,
            &r.f,
            MoveMode::Everything,
            "old",
            &CancelToken::new(),
            &|_| {},
        )
        .unwrap_err();
        assert!(matches!(err, MoveError::Stale), "{err}");
        assert!(!r.env.home.join("versions").exists());
        r.untouched();
    }

    #[test]
    fn cancel_during_a_copy_removes_nothing() {
        let r = Rig::new();
        let root = with_nvm(&r);
        let cancel = CancelToken::new();
        let err = r
            .run_with(MoveMode::Everything, &cancel, &|e| {
                if matches!(e, MoveEvent::Adopt(AdoptProgress::Copy { .. })) {
                    cancel.cancel();
                }
            })
            .unwrap_err();
        assert!(matches!(err, MoveError::Cancelled), "{err}");
        assert!(root.exists());
        r.untouched();
    }

    #[test]
    fn cancel_after_the_first_removal_started_is_ignored() {
        let r = Rig::new();
        let root = with_nvm(&r);
        r.f.installer("24.1.0");
        let cancel = CancelToken::new();
        let moved = r
            .run_with(MoveMode::Everything, &cancel, &|e| {
                if matches!(
                    e,
                    MoveEvent::Step {
                        step: MoveStep::Remove,
                        ..
                    }
                ) {
                    cancel.cancel();
                }
            })
            .unwrap();
        assert_eq!(moved.left, []);
        assert!(!root.exists());
        assert!(r.f.calls().iter().any(|c| c.starts_with("msi ")));
    }

    // ------------------------------------------------------------------ every reason

    #[test]
    fn exit_codes_say_why_the_installer_is_still_there() {
        for (code, reason, retry) in [
            (Some(1602), LeftReason::Declined, true),
            (Some(1223), LeftReason::Declined, true),
            (Some(3010), LeftReason::Restart, false),
            (Some(1641), LeftReason::Restart, false),
            (Some(1618), LeftReason::Failed, true),
            (Some(1603), LeftReason::Failed, true),
            (None, LeftReason::Failed, true),
            // Said it worked, and node.exe is still there.
            (Some(1605), LeftReason::Failed, true),
        ] {
            let r = Rig::new();
            r.f.installer("24.1.0");
            r.f.state.lock().unwrap().exit.insert("msi", code);
            let moved = r.go(MoveMode::Everything);
            assert_eq!(
                Rig::reasons(&moved),
                [("Node.js", reason, retry)],
                "{code:?}"
            );
            let left = &moved.left[0];
            assert!(left.group.is_some() && left.step.is_some());
            assert!(left.message.ends_with('.'), "{}", left.message);
        }
    }

    #[test]
    fn a_retry_after_no_finishes_without_copying_again() {
        let r = Rig::new();
        let dir = r.f.installer("24.1.0");
        r.f.state.lock().unwrap().exit.insert("msi", Some(1602));
        assert_eq!(r.go(MoveMode::Everything).left.len(), 1);
        r.events.lock().unwrap().clear();
        r.f.state.lock().unwrap().exit.insert("msi", Some(0));
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        assert_eq!(moved.versions, ["24.1.0"]);
        assert!(!dir.exists());
        assert!(r.steps().iter().all(|s| s.0 != MoveStep::Copy));
    }

    #[test]
    fn a_busy_folder_and_a_manual_install_do_not_stop_the_others() {
        let r = Rig::new();
        let root = with_nvm(&r);
        let other = r.f.dir(r"tools\node-portable");
        node(&other, "19.0.0");
        r.f.store.set_user(&other.to_string_lossy());
        r.f.installer("24.1.0");
        r.f.state
            .lock()
            .unwrap()
            .recycle_fails
            .insert("nvm".into(), RecycleError::InUse);
        let moved = r.go(MoveMode::Everything);
        assert_eq!(
            Rig::reasons(&moved),
            [
                ("nvm", LeftReason::InUse, true),
                (other.to_string_lossy().as_ref(), LeftReason::Manual, false),
            ]
        );
        assert_eq!(
            moved.left[0].message,
            "Something is still using nvm. Close it, then try again."
        );
        assert!(root.exists() && other.exists());
        assert!(r.f.calls().iter().any(|c| c.starts_with("msi ")));
    }

    #[test]
    fn a_folder_that_fails_the_guard_is_not_touched() {
        let r = Rig::new();
        // `NVM_HOME` is the user's own folder.
        let user = r.f.dir("user");
        node(&user.join("v20.1.0"), "20.1.0");
        write(&user.join("settings.txt"), "x");
        r.f.set_env("NVM_HOME", &user.to_string_lossy());
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("nvm", LeftReason::Failed, true)]);
        assert!(!r.f.calls().iter().any(|c| c.starts_with("recycle")));
        assert!(user.join("settings.txt").is_file());
    }

    #[test]
    fn nvms_own_uninstaller_runs_first_and_the_rest_follows() {
        let r = Rig::new();
        let root = with_nvm(&r);
        write(&root.join("unins000.exe"), "x");
        let exe = root.join("unins000.exe");
        r.f.state.lock().unwrap().products.push(Product {
            code: "nvm_is1".into(),
            name: "NVM for Windows".into(),
            version: "1".into(),
            uninstall: format!("\"{}\"", exe.display()),
            per_user: false,
        });
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        let calls = r.f.calls();
        assert_eq!(
            calls[0],
            format!(
                "uninstaller {} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
                exe.display()
            )
        );
        assert_eq!(calls[1], format!("recycle {}", root.display()));
    }

    #[test]
    fn nvm_2_moves_with_its_versions_and_tools_and_leaves_nothing() {
        let r = Rig::new();
        let root = r.f.nvm2(&["20.1.0", "22.2.0"], "20.1.0");
        let v20 = root.join(r"installs\v20.1.0");
        package(&v20.join("node_modules"), "typescript", "5.0.0");
        write(&v20.join("typescript.cmd"), "@launcher");
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        assert_eq!(moved.versions, ["20.1.0", "22.2.0"]);
        assert_eq!(moved.tools, ["typescript"]);
        assert!(!root.exists());
        let default = config::get_default(&r.f.home().join("config.toml"), Tool::Node).unwrap();
        assert_eq!(default.as_deref(), Some("20.1.0"), "the active one");
        let calls = r.f.calls();
        assert!(calls[0].starts_with("uninstaller "), "{calls:?}");
        assert!(calls.contains(&"unset NVM_HOME".to_string()));
    }

    #[test]
    fn scoop_uninstalls_its_app_and_fnm_goes_through_its_package_manager() {
        let r = Rig::new();
        let scoop = r.f.dir(r"user\scoop");
        let app = scoop.join(r"apps\nodejs\current");
        node(&app, "22.5.0");
        let fnm = r.f.dir(r"user\AppData\Roaming\fnm");
        node(&fnm.join(r"node-versions\v18.0.0\installation"), "18.0.0");
        write(&scoop.join(r"shims\fnm.exe"), "x");
        r.f.store.set_user(&scoop.join("shims").to_string_lossy());
        r.f.state
            .lock()
            .unwrap()
            .removes
            .insert("manager", vec![app.clone()]);
        let profile =
            r.f.dir(r"user\Documents\PowerShell\Microsoft.PowerShell_profile.ps1");
        write(&profile, "# fnm env\nfnm env --use-on-cd | Out-String\n");
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("fnm", LeftReason::Profile, false)]);
        let text = &moved.left[0].step.as_ref().unwrap().text;
        assert!(text.contains("line 2"), "{text}");
        assert!(text.contains(&profile.display().to_string()), "{text}");
        let calls = r.f.calls();
        assert!(
            calls.contains(&"scoop uninstall fnm".to_string()),
            "{calls:?}"
        );
        assert!(calls.contains(&"scoop uninstall nodejs".to_string()));
        assert!(
            std::fs::read_to_string(&profile)
                .unwrap()
                .contains("fnm env")
        );
    }

    #[test]
    fn a_no_to_windows_keeps_the_global_tools_of_the_node_that_stays() {
        for mode in [MoveMode::Everything, MoveMode::Fresh] {
            let r = Rig::new();
            r.f.installer("24.1.0");
            let shared = r.f.dir(r"user\AppData\Roaming\npm");
            package(&shared.join("node_modules"), "eslint", "9.0.0");
            write(&r.env.home.join("cache/index.json"), INDEX);
            node(&r.version_dir("24.12.0"), "24.12.0");
            r.f.state.lock().unwrap().exit.insert("msi", Some(1602));
            let moved = r.go(mode);
            assert_eq!(
                Rig::reasons(&moved),
                [("Node.js", LeftReason::Declined, true)]
            );
            assert!(shared.join("node_modules/eslint").is_dir(), "{mode:?}");
        }
    }

    #[test]
    fn a_failed_uninstall_after_fnms_folder_is_gone_still_tidies_up() {
        let r = Rig::new();
        let fnm = r.f.dir(r"user\AppData\Roaming\fnm");
        node(&fnm.join(r"node-versions\v18.0.0\installation"), "18.0.0");
        r.f.set_env("FNM_DIR", &fnm.to_string_lossy());
        let shims = r.f.dir(r"user\scoop\shims");
        write(&shims.join("fnm.exe"), "x");
        r.f.store.set_user(&shims.to_string_lossy());
        let profile = r.f.dir(r"user\Documents\PowerShell\profile.ps1");
        write(&profile, "fnm env\n");
        r.f.state.lock().unwrap().exit.insert("manager", Some(1));
        let moved = r.go(MoveMode::Everything);
        assert_eq!(
            Rig::reasons(&moved),
            [
                ("fnm", LeftReason::Failed, false),
                ("fnm", LeftReason::Profile, false)
            ]
        );
        assert!(!fnm.exists());
        assert!(r.f.calls().contains(&"unset FNM_DIR".to_string()));
    }

    #[test]
    fn fnm_of_unknown_origin_is_left_for_the_user() {
        let r = Rig::new();
        let fnm = r.f.dir(r"user\AppData\Roaming\fnm");
        node(&fnm.join(r"node-versions\v18.0.0\installation"), "18.0.0");
        let own = r.f.dir(r"tools\fnm-bin");
        write(&own.join("fnm.exe"), "x");
        r.f.store.set_user(&own.to_string_lossy());
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("fnm", LeftReason::Manual, false)]);
        assert!(!fnm.exists() && own.exists());
    }

    #[test]
    fn path_entries_an_uninstaller_dropped_come_back() {
        let r = Rig::new();
        let dir = r.f.installer("24.1.0");
        let keep = r.f.dir(r"tools\keep");
        std::fs::create_dir_all(&keep).unwrap();
        let bin = r.env.home.join("bin");
        r.f.store.set_user(&format!(
            "{};{};{}",
            bin.display(),
            keep.display(),
            dir.display()
        ));
        r.go(MoveMode::Everything);
        assert_eq!(
            r.f.store.user().unwrap(),
            format!("{};{}", bin.display(), keep.display())
        );
    }

    #[test]
    fn a_global_tools_entry_the_installer_dropped_is_put_back() {
        let r = Rig::new();
        r.f.installer("24.1.0");
        let bin = r.env.home.join("bin").to_string_lossy().into_owned();
        let keep = r.f.dir(r"tools\keep");
        std::fs::create_dir_all(&keep).unwrap();
        let keep = keep.to_string_lossy().into_owned();
        r.f.store.set_user(&format!("{bin};{keep}"));
        r.f.state.lock().unwrap().path_after = Some(bin.clone());
        let moved = r.go(MoveMode::Everything);
        assert_eq!(moved.left, []);
        assert_eq!(r.f.store.user().unwrap(), format!("{bin};{keep}"));
        assert_eq!(r.f.store.broadcasts(), 1);
    }

    #[test]
    fn a_path_that_cannot_be_put_back_is_said() {
        let r = Rig::new();
        r.f.installer("24.1.0");
        let bin = r.env.home.join("bin").to_string_lossy().into_owned();
        let keep = r.f.dir(r"tools\keep");
        std::fs::create_dir_all(&keep).unwrap();
        r.f.store
            .set_user(&format!("{bin};{}", keep.to_string_lossy()));
        r.f.state.lock().unwrap().path_after = Some(bin);
        r.f.store.fail_write_user();
        let moved = r.go(MoveMode::Everything);
        assert_eq!(Rig::reasons(&moved), [("PATH", LeftReason::Failed, false)]);
    }

    proptest::proptest! {
        #[test]
        fn tidying_only_drops_removed_folders_and_keeps_the_rest_in_order(
            before in "[a-c;\\\\]{0,24}", after in "[a-c;\\\\]{0,24}"
        ) {
            let pairs: Vec<(String, String)> = before
                .split(';')
                .filter(|e| !e.trim().is_empty())
                .map(|e| (e.to_string(), e.to_string()))
                .collect();
            let path = tidy(&pairs, &after, &[r"a\".to_string()], &|e| e.to_string());
            for e in path.split(';').filter(|e| !e.is_empty()) {
                proptest::prop_assert!(!norm(e).starts_with(r"a\"), "{e}");
                proptest::prop_assert!(
                    after.split(';').any(|a| a == e) || pairs.iter().any(|(b, _)| b == e),
                    "{e}"
                );
            }
        }
    }

    #[test]
    fn json_names_follow_the_contract() {
        let left = Left {
            group: None,
            name: "x".into(),
            reason: LeftReason::InUse,
            message: "m".into(),
            step: Some(LeftStep {
                text: "t".into(),
                command: None,
                open_apps: true,
            }),
            retry: true,
        };
        let v = serde_json::to_value(left).unwrap();
        assert_eq!(v["reason"], "in-use");
        assert_eq!(v["step"]["openApps"], true);
        assert!(v["group"].is_null());
    }
}
