//! Moving existing installs into rigg (`docs/api/move.md`).
//!
//! [`scan`] finds the installs, [`run`] moves or removes them. Everything that touches the PC
//! sits behind [`Machine`], so no test runs an uninstaller, a package manager or the Recycle Bin.

pub mod guard;
mod real;
pub mod roots;
mod run;
mod scan;
#[cfg(test)]
pub(crate) mod testkit;

pub use real::this_machine;
pub use run::{Left, LeftReason, LeftStep, MoveError, MoveEvent, MoveMode, MoveStep, Moved, run};
pub use scan::scan;

use crate::detect::toolchains::{InstallSource, ToolchainId};
use crate::setup::PathStore;
use serde::Serialize;
use std::path::Path;

/// A program in Windows' list of installed apps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    /// The registry key: the product code for an MSI.
    pub code: String,
    pub name: String,
    pub version: String,
    /// The command Windows itself would run.
    pub uninstall: String,
    /// Installed for this user only: removing it needs no permission.
    pub per_user: bool,
}

/// Where the Node.js installer says it put its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallRecord {
    pub dir: String,
    pub version: String,
}

/// Why a folder did not reach the Recycle Bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecycleError {
    InUse,
    Failed(String),
}

/// Everything about this PC that moving installs reads or changes.
///
/// The `run_*` methods return the exit code; `None` means it is still running after the
/// timeout (an uninstaller is never killed).
pub trait Machine: Send + Sync {
    fn env(&self, name: &str) -> Option<String>;
    /// The user and machine PATH.
    fn paths(&self) -> &dyn PathStore;
    fn products(&self) -> crate::Result<Vec<Product>>;
    /// What the Node.js installer recorded.
    fn records(&self) -> crate::Result<Vec<InstallRecord>>;
    /// What nvm-windows 2 recorded.
    fn nvm_settings(&self) -> roots::NvmSettings {
        roots::NvmSettings::default()
    }
    fn run_msi(&self, product_code: &str) -> crate::Result<Option<i32>>;
    fn run_uninstaller(&self, exe: &Path, args: &[&str]) -> crate::Result<Option<i32>>;
    /// Run a package manager command (`scoop uninstall nodejs`).
    fn run_manager(&self, program: &Path, args: &[&str]) -> crate::Result<Option<i32>>;
    /// Put a folder in the Recycle Bin. Only ever called after [`guard::check_folder`].
    fn recycle(&self, folder: &Path) -> Result<(), RecycleError>;
    /// Remove a folder link itself, never its target.
    fn remove_link(&self, link: &Path) -> crate::Result<()>;
    /// Delete a variable of the user's environment.
    fn remove_variable(&self, name: &str) -> crate::Result<()>;
    /// What `node --version` says, without the `v`.
    fn node_version(&self, exe: &Path) -> Option<String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveScan {
    /// Changes when anything else here changes, except `rigg`.
    pub id: String,
    pub groups: Vec<MoveGroup>,
    pub shared_tools: Vec<Tool>,
    pub shared_dir: Option<String>,
    pub needs_path: bool,
    pub asks_permission: bool,
    pub rigg: RiggHas,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RiggHas {
    pub versions: Vec<String>,
    pub tools: Vec<String>,
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveGroup {
    pub id: String,
    pub toolchain: ToolchainId,
    pub source: InstallSource,
    pub name: String,
    pub root: String,
    pub versions: Vec<FoundVersion>,
    pub tools: Vec<Tool>,
    pub whole_manager: bool,
    pub removal: Removal,
    pub step: ManualStep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundVersion {
    pub version: String,
    pub dir: String,
    /// What `node` runs in a new terminal.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tool {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Removal {
    Auto,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualStep {
    pub text: String,
    pub command: Option<String>,
    pub open_apps: bool,
}
