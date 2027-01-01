//! Where nvm-windows 2 keeps its versions (`docs/api/move.md`, "Finding installs").

use rigg_core::detect::toolchains::InstallSource;
use rigg_core::movein::roots::{Folders, NvmSettings, find};
use std::path::{Path, PathBuf};

/// The versions found in `root`, on a real folder tree in a temporary folder.
fn found(root: &Path, install_root: Option<PathBuf>) -> Vec<String> {
    let nvm = NvmSettings {
        install_root,
        active: None,
    };
    let folders = Folders {
        env: &|name| (name == "NVM_HOME").then(|| root.to_string_lossy().into_owned()),
        list: &|dir| {
            let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
            entries.map(|e| e.path()).filter(|p| p.is_dir()).collect()
        },
        is_file: &|path| path.is_file(),
        nvm: &nvm,
    };
    let (at, versions) = find(InstallSource::NvmWindows, &folders).unwrap();
    assert_eq!(at, root);
    let mut versions: Vec<String> = versions.into_iter().filter_map(|v| v.version).collect();
    versions.sort();
    versions
}

fn file(path: PathBuf) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "x").unwrap();
}

#[test]
fn versions_come_from_installs_and_from_the_folder_in_its_settings_each_once() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("nvm");
    let other = temp.path().join("other");
    file(root.join("proxy.exe"));
    file(root.join(r"installs\v22.2.0\node.exe"));
    file(other.join(r"v18.0.0\node.exe"));
    assert_eq!(found(&root, None), ["22.2.0"]);
    assert_eq!(found(&root, Some(other)), ["18.0.0", "22.2.0"]);
    // The same folder, written differently.
    let same = PathBuf::from(format!(r"{}\INSTALLS\", root.display()));
    assert_eq!(found(&root, Some(same)), ["22.2.0"]);
}
