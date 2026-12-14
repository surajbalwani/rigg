//! The provider abstraction: one implementation per managed tool.
//! No implementations exist yet; they arrive with milestone M1.

use crate::{Resolved, Result, Tool};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A version available from the upstream distribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteVersion {
    pub version: String,
    /// LTS codename (e.g. "Jod") if this is an LTS release.
    pub lts: Option<String>,
}

/// A version installed under the rigg versions directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledVersion {
    pub version: String,
    pub path: PathBuf,
}

/// How a tool's selected version takes effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activation {
    /// rigg places shim executables (copies of `rigg-shim`) named after
    /// each binary in the shims directory, which is on PATH.
    Shim { binaries: Vec<String> },
    /// The tool has its own native version selector (e.g. `global.json` for
    /// .NET); rigg only installs versions and leaves selection to the tool.
    NativeSelector,
}

pub trait Provider: Send + Sync {
    /// The tool this provider manages.
    fn tool(&self) -> Tool;

    /// List versions available upstream, newest first. Hits the network
    /// (implementations should use the cache directory).
    fn list_remote(&self) -> Result<Vec<RemoteVersion>>;

    /// List versions already installed locally.
    fn list_installed(&self) -> Result<Vec<InstalledVersion>>;

    /// Download, verify and unpack `version` (an exact version) into the
    /// versions directory. Must not require admin rights.
    fn install(&self, version: &str) -> Result<InstalledVersion>;

    /// Remove an installed version.
    fn uninstall(&self, version: &str) -> Result<()>;

    /// Detect the version requested by project files at or above `dir`.
    /// The default implementation uses [`crate::resolve::resolve`].
    fn detect_project_version(&self, dir: &Path) -> Result<Option<Resolved>> {
        crate::resolve::resolve(self.tool(), dir)
    }

    /// How this tool is activated: shims or a native selector.
    fn activation(&self) -> Activation;
}
