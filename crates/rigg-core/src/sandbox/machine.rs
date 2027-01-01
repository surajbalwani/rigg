//! `machine.json`: the pretend registry.

use super::Failures;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) const FILE: &str = "machine.json";

/// A program in the pretend list of installed apps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PretendProduct {
    pub code: String,
    pub name: String,
    pub version: String,
    pub uninstall: String,
}

/// Where the pretend Node.js installer says it put its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PretendRecord {
    pub dir: String,
    pub version: String,
}

/// Everything a real machine keeps in the registry. No field has a default: a file that
/// lacks one is damaged, not an empty machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Machine {
    /// The user PATH as stored (unexpanded).
    pub user_path: String,
    /// The machine PATH as stored (unexpanded).
    pub machine_path: String,
    /// Extra environment variables (`NVM_HOME`, `NVM_SYMLINK`).
    pub env: BTreeMap<String, String>,
    pub products: Vec<PretendProduct>,
    pub records: Vec<PretendRecord>,
    pub failures: Failures,
}

fn io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn damaged(path: &Path, why: impl std::fmt::Display) -> Error {
    Error::Config {
        path: path.to_path_buf(),
        message: why.to_string(),
    }
}

pub(super) fn read(root: &Path) -> Result<Machine> {
    let path = root.join(FILE);
    let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
    serde_json::from_slice(&bytes).map_err(|e| damaged(&path, e))
}

/// Write through a temporary file, so a reader never sees half of it.
pub(super) fn write(root: &Path, machine: &Machine) -> Result<()> {
    let path = root.join(FILE);
    let text = serde_json::to_string_pretty(machine).map_err(|e| damaged(&path, e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| io(&tmp, e))?;
    std::fs::rename(&tmp, &path).map_err(|e| io(&path, e))
}
