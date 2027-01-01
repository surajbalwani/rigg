//! Where each Node.js manager keeps its versions (`docs/api/move.md`, "Finding installs").
//!
//! Pure: the environment and the folder listing are passed in, so the Toolchains scan and the
//! move inventory find the same versions. Nothing falls back to a hardcoded folder: with no
//! variable to go by, nothing is looked at.

use crate::adopt::parse_node_version;
use crate::detect::toolchains::InstallSource;
use std::path::{Path, PathBuf};

/// The managers whose versions sit in folders of their own.
pub const MANAGERS: [InstallSource; 3] = [
    InstallSource::NvmWindows,
    InstallSource::Fnm,
    InstallSource::Volta,
];

type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// What nvm-windows 2 keeps in the registry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NvmSettings {
    /// The folder it installs versions into.
    pub install_root: Option<PathBuf>,
    /// The version its `node` starts.
    pub active: Option<String>,
}

/// The machine's folders, as far as finding versions needs them.
pub struct Folders<'a> {
    pub env: Lookup<'a>,
    /// Immediate subfolders; empty for a missing one.
    pub list: &'a dyn Fn(&Path) -> Vec<PathBuf>,
    pub is_file: &'a dyn Fn(&Path) -> bool,
    pub nvm: &'a NvmSettings,
}

impl Folders<'_> {
    pub fn var(&self, name: &str) -> Option<PathBuf> {
        (self.env)(name)
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
    }
}

/// One version folder of a manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionDir {
    /// From the folder name; `None` when the name does not say.
    pub version: Option<String>,
    /// The folder that holds `node.exe`.
    pub dir: PathBuf,
}

/// The version a folder name states (`v22.1.0` or `22.1.0`).
pub fn version_from_name(name: &str) -> Option<String> {
    let bare = name.strip_prefix('v').unwrap_or(name);
    parse_node_version(&format!("v{bare}")).filter(|v| v == bare)
}

/// The folders `source` may live in: the one its variable names, else the usual ones.
fn candidates(source: InstallSource, f: &Folders<'_>) -> Vec<PathBuf> {
    let under = |var: &str, name: &str| f.var(var).map(|d| d.join(name));
    let (own, usual): (&str, Vec<Option<PathBuf>>) = match source {
        InstallSource::NvmWindows => (
            "NVM_HOME",
            vec![
                under("APPDATA", "nvm"),
                under("LOCALAPPDATA", "nvm"),
                under("LOCALAPPDATA", r"Author Software\nvm"),
            ],
        ),
        InstallSource::Fnm => (
            "FNM_DIR",
            vec![
                under("APPDATA", "fnm"),
                under("LOCALAPPDATA", "fnm"),
                under("USERPROFILE", ".fnm"),
            ],
        ),
        InstallSource::Volta => ("VOLTA_HOME", vec![under("LOCALAPPDATA", "Volta")]),
        _ => return Vec::new(),
    };
    match f.var(own) {
        Some(dir) => vec![dir],
        None => usual.into_iter().flatten().collect(),
    }
}

/// Is the nvm-windows in `root` version 2? Its `node` is a copy of this program.
pub fn is_nvm_2(root: &Path, is_file: &dyn Fn(&Path) -> bool) -> bool {
    is_file(&root.join("proxy.exe"))
}

/// The folders nvm-windows keeps its version folders in.
fn nvm_parents(root: &Path, f: &Folders<'_>) -> Vec<PathBuf> {
    if !is_nvm_2(root, f.is_file) {
        return vec![root.to_path_buf()];
    }
    let plain = |p: &Path| {
        let names = p.components().map(|c| c.as_os_str().to_ascii_lowercase());
        names.collect::<Vec<_>>()
    };
    let usual = root.join("installs");
    let other = f.nvm.install_root.clone();
    let other = other.filter(|dir| dir.is_absolute() && plain(dir) != plain(&usual));
    [Some(usual), other].into_iter().flatten().collect()
}

/// The version folders of `source` under `root`.
pub fn version_dirs(source: InstallSource, root: &Path, f: &Folders<'_>) -> Vec<VersionDir> {
    let (parents, inner, needs_v) = match source {
        InstallSource::NvmWindows => (nvm_parents(root, f), None, true),
        InstallSource::Fnm => (vec![root.join("node-versions")], Some("installation"), true),
        InstallSource::Volta => {
            let image = root.join("tools").join("image");
            (vec![image.join("node")], None, false)
        }
        _ => return Vec::new(),
    };
    parents
        .iter()
        .flat_map(|parent| (f.list)(parent))
        .filter_map(|folder| {
            let name = folder.file_name()?.to_string_lossy().into_owned();
            if needs_v && !name.starts_with(['v', 'V']) {
                return None;
            }
            let dir = match inner {
                Some(inner) => folder.join(inner),
                None => folder,
            };
            (f.is_file)(&dir.join("node.exe")).then(|| VersionDir {
                version: version_from_name(&name.to_ascii_lowercase()),
                dir,
            })
        })
        .collect()
}

/// The folder of `source` that holds versions, with them. A manager with none is not there.
pub fn find(source: InstallSource, f: &Folders<'_>) -> Option<(PathBuf, Vec<VersionDir>)> {
    candidates(source, f).into_iter().find_map(|root| {
        let versions = version_dirs(source, &root, f);
        (!versions.is_empty()).then_some((root, versions))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn a_version_is_only_read_from_a_name_that_states_exactly_it(
            name in prop_oneof![".*", "v?[0-9]{1,3}(\\.[0-9]{1,3}){0,3}(-[a-z]+)?"],
        ) {
            if let Some(v) = version_from_name(&name) {
                prop_assert!(name == v || name == format!("v{v}"), "{name} {v}");
                prop_assert_eq!(v.split('.').count(), 3);
            }
        }

        #[test]
        fn every_plain_version_name_is_read(a in 0u32..1000, b in 0u32..1000, c in 0u32..1000) {
            let v = format!("{a}.{b}.{c}");
            prop_assert_eq!(version_from_name(&format!("v{v}")), Some(v.clone()));
            prop_assert_eq!(version_from_name(&v), Some(v));
        }
    }
}
