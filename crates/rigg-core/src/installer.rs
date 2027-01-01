//! What the installer and uninstaller do to PATH and to rigg's data (`docs/api/installer.md`).

use crate::setup::{self, SetupEnv, SetupError};
use crate::{Error, Tool, globals, ops, paths, platform, shims};
use std::path::{Path, PathBuf};

/// What to do with the user PATH.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathChoice {
    Add,
    Remove,
    Keep,
}

/// What uninstalling takes away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Leaving {
    /// Node.js versions in rigg, newest first.
    pub versions: Vec<String>,
    pub global_tools: bool,
    pub on_path: bool,
    /// Another `node.exe` is on PATH and takes over.
    pub other_node: bool,
}

impl Leaving {
    /// One item per line, plain ASCII; empty when there is nothing to warn about.
    pub fn text(&self) -> String {
        const SHOWN: usize = 4;
        let mut lines = Vec::new();
        if !self.versions.is_empty() {
            let mut names = self.versions.clone();
            if names.len() > SHOWN {
                let more = format!("{} more", names.len() - SHOWN);
                names.truncate(SHOWN);
                names.push(more);
            }
            let last = names.pop().unwrap_or_default();
            lines.push(if names.is_empty() {
                format!("Node {last}")
            } else {
                format!("Node {} and {last}", names.join(", "))
            });
            if self.global_tools {
                let whose = if self.versions.len() == 1 {
                    "Its"
                } else {
                    "Their"
                };
                lines.push(format!("{whose} global tools"));
            }
        }
        if self.on_path {
            lines.push("rigg's entry in your PATH".into());
        }
        if !self.versions.is_empty() && !self.other_node {
            lines.push(String::new());
            lines.push("You won't have Node.js until you install it again.".into());
        }
        lines.join("\n")
    }
}

/// After the files are copied to `from`: bring `<home>\bin` up to date, then PATH. Returns
/// warnings.
pub fn prepare(
    env: &SetupEnv<'_>,
    from: &Path,
    path: PathChoice,
) -> Result<Vec<String>, SetupError> {
    let bin = env.shims_dir();
    let shim = shims::shim_source_in(from)?;
    let rigg = from.join(shims::shim_file_name("rigg"));
    if !rigg.is_file() {
        return Err(Error::Install(format!("{} was not found", rigg.display())).into());
    }
    let same = platform::path_entries_equal(&from.to_string_lossy(), &bin.to_string_lossy());
    if !same {
        shims::install_named(&rigg, &bin, "rigg")?;
        shims::install_named(&shim, &bin, "rigg-shim")?;
    }

    let mut warnings = Vec::new();
    if shims::wanted(env.home) {
        shims::install(&shim, &bin)?;
        match globals::sync_shims(env.home, Some(&shim)) {
            Ok(refresh) => warnings = refresh.warnings,
            Err(e) => warnings.push(format!(
                "could not update the commands of your global tools: {e}"
            )),
        }
    }

    let current = setup::read_user(env)?;
    match path {
        PathChoice::Add => {
            setup::apply(env, &current)?;
        }
        PathChoice::Remove => {
            setup::undo(env, &current)?;
        }
        PathChoice::Keep => {}
    }
    Ok(warnings)
}

pub fn on_path(env: &SetupEnv<'_>) -> Result<bool, SetupError> {
    let bin = env.shims_dir();
    Ok(platform::path_contains(
        &setup::read_user(env)?,
        &bin.to_string_lossy(),
    ))
}

pub fn leaving(env: &SetupEnv<'_>) -> Result<Leaving, SetupError> {
    let mut versions = paths::installed_versions_in(env.home, Tool::Node)?;
    versions.sort_by_key(|v| std::cmp::Reverse(semver::Version::parse(v).ok()));
    let global_tools = versions
        .iter()
        .any(|v| has_global_tools(&env.home.join("versions").join("node").join(v)));
    let bin = env.shims_dir();
    let without = platform::remove_path_entry(&setup::read_user(env)?, &bin.to_string_lossy());
    Ok(Leaving {
        versions,
        global_tools,
        on_path: on_path(env)?,
        other_node: !setup::shadows_for(env, &without).is_empty(),
    })
}

/// Anything in the version's global folder besides what comes with Node.js.
fn has_global_tools(version_dir: &Path) -> bool {
    std::fs::read_dir(version_dir.join("node_modules"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            !name.starts_with('.') && name != "npm" && name != "corepack"
        })
}

/// Take rigg off PATH, then delete what it made in its home. Returns what could not be deleted.
pub fn remove(env: &SetupEnv<'_>) -> Result<Vec<PathBuf>, SetupError> {
    let current = setup::read_user(env)?;
    setup::undo(env, &current)?;

    let mut left = Vec::new();
    for name in ["bin", "versions", "cache", "dev", "config.toml"] {
        let item = env.home.join(name);
        let gone = match std::fs::symlink_metadata(&item) {
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            Ok(meta) if meta.is_file() => std::fs::remove_file(&item).is_ok(),
            Ok(_) => ops::remove_version_dir(&item).is_ok(),
        };
        if !gone {
            left.push(item);
        }
    }
    // Only when nothing else is in it.
    let _ = std::fs::remove_dir(env.home);
    Ok(left)
}

/// [`prepare`] on the real machine, from the folder of the running exe.
pub fn real_prepare(path: PathChoice) -> Result<Vec<String>, SetupError> {
    let exe = std::env::current_exe().map_err(|source| Error::Io {
        path: PathBuf::from("current_exe"),
        source,
    })?;
    let from = exe.parent().unwrap_or(Path::new("."));
    setup::with_real_env(|env| prepare(env, from, path))?
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::setup::MemoryPathStore;
    use std::fs;

    const OTHER: &str = r"C:\Tools";

    struct Pc {
        dir: tempfile::TempDir,
        store: MemoryPathStore,
        nodes: Vec<PathBuf>,
    }

    impl Pc {
        /// The install folder holds this version's `rigg.exe` and `rigg-shim.exe`.
        fn new(user_path: &str) -> Pc {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("app")).unwrap();
            fs::create_dir_all(dir.path().join("home")).unwrap();
            fs::write(dir.path().join(r"app\rigg.exe"), b"rigg v1").unwrap();
            fs::write(dir.path().join(r"app\rigg-shim.exe"), b"shim v1").unwrap();
            Pc {
                dir,
                store: MemoryPathStore::new(Some(user_path), Some(r"C:\Windows")),
                nodes: Vec::new(),
            }
        }
        fn app(&self) -> PathBuf {
            self.dir.path().join("app")
        }
        fn home(&self) -> PathBuf {
            self.dir.path().join("home")
        }
        fn bin(&self) -> PathBuf {
            self.home().join("bin")
        }
        fn path_with_rigg(&self) -> String {
            format!("{};{OTHER}", self.bin().display())
        }
        fn node(&self, version: &str) -> PathBuf {
            let v = self.home().join(r"versions\node").join(version);
            fs::create_dir_all(v.join(r"node_modules\npm")).unwrap();
            fs::write(v.join("node.exe"), b"fake").unwrap();
            v
        }
        fn with<R>(&self, f: impl FnOnce(&SetupEnv<'_>) -> R) -> R {
            let (home, src) = (self.home(), self.app().join("rigg-shim.exe"));
            f(&SetupEnv {
                store: &self.store,
                home: &home,
                shim_source: Some(&src),
                exists: &|p| self.nodes.iter().any(|n| n == p),
                process_path: "",
                env: &|_| None,
            })
        }
        fn prepare(&self, path: PathChoice) -> Result<Vec<String>, SetupError> {
            self.with(|env| prepare(env, &self.app(), path))
        }
        fn in_bin(&self, file: &str) -> Option<String> {
            fs::read_to_string(self.bin().join(file)).ok()
        }
    }

    #[test]
    fn prepare_puts_the_command_on_path_without_taking_over_node() {
        let pc = Pc::new(OTHER);
        assert_eq!(pc.prepare(PathChoice::Add).unwrap(), Vec::<String>::new());
        assert_eq!(pc.in_bin("rigg.exe").as_deref(), Some("rigg v1"));
        assert_eq!(pc.in_bin("rigg-shim.exe").as_deref(), Some("shim v1"));
        assert_eq!(pc.in_bin("node.exe"), None);
        assert_eq!(pc.store.user(), Some(pc.path_with_rigg()));
        assert!(pc.with(on_path).unwrap());
    }

    #[test]
    fn keep_and_remove_do_what_they_say_to_path() {
        let pc = Pc::new(OTHER);
        pc.prepare(PathChoice::Keep).unwrap();
        assert!(pc.store.writes().is_empty());
        assert!(!pc.with(on_path).unwrap());
        assert!(pc.in_bin("rigg.exe").is_some());

        pc.store.set_user(&pc.path_with_rigg());
        pc.prepare(PathChoice::Remove).unwrap();
        assert_eq!(pc.store.user().as_deref(), Some(OTHER));
    }

    #[test]
    fn an_update_refreshes_every_command() {
        let pc = Pc::new(OTHER);
        pc.node("22.1.0");
        pc.prepare(PathChoice::Keep).unwrap();
        assert_eq!(pc.in_bin("node.exe").as_deref(), Some("shim v1"));

        fs::write(pc.app().join("rigg.exe"), b"rigg version 2").unwrap();
        fs::write(pc.app().join("rigg-shim.exe"), b"shim version 2").unwrap();
        pc.prepare(PathChoice::Keep).unwrap();
        assert_eq!(pc.in_bin("rigg.exe").as_deref(), Some("rigg version 2"));
        for file in ["rigg-shim.exe", "node.exe", "npm.exe", "npx.exe"] {
            assert_eq!(pc.in_bin(file).as_deref(), Some("shim version 2"), "{file}");
        }
    }

    #[test]
    fn prepare_without_its_files_fails_and_leaves_path_alone() {
        for missing in ["rigg.exe", "rigg-shim.exe"] {
            let pc = Pc::new(OTHER);
            fs::remove_file(pc.app().join(missing)).unwrap();
            let e = pc.prepare(PathChoice::Add).unwrap_err();
            assert!(e.message.contains(missing), "{}", e.message);
            assert!(pc.store.writes().is_empty());
        }
    }

    #[test]
    fn preview_lists_what_goes() {
        let mut pc = Pc::new(OTHER);
        assert_eq!(pc.with(leaving).unwrap().text(), "");

        pc.store.set_user(&pc.path_with_rigg());
        pc.node("9.0.0");
        let newest = pc.node("22.1.0");
        let text = pc.with(leaving).unwrap().text();
        assert_eq!(
            text,
            "Node 22.1.0 and 9.0.0\nrigg's entry in your PATH\n\n\
             You won't have Node.js until you install it again."
        );

        fs::create_dir_all(newest.join(r"node_modules\@vue\cli")).unwrap();
        pc.nodes.push(Path::new(OTHER).join("node.exe"));
        let text = pc.with(leaving).unwrap().text();
        assert_eq!(
            text,
            "Node 22.1.0 and 9.0.0\nTheir global tools\nrigg's entry in your PATH"
        );
    }

    #[test]
    fn a_long_list_of_versions_is_cut() {
        let versions = ["7.0.0", "6.0.0", "5.0.0", "4.0.0", "3.0.0", "2.0.0"];
        let leaving = |n: usize| Leaving {
            versions: versions[..n].iter().map(|v| (*v).into()).collect(),
            global_tools: true,
            on_path: false,
            other_node: true,
        };
        assert_eq!(leaving(1).text(), "Node 7.0.0\nIts global tools");
        assert!(
            leaving(4)
                .text()
                .starts_with("Node 7.0.0, 6.0.0, 5.0.0 and 4.0.0\n")
        );
        assert!(
            leaving(6)
                .text()
                .starts_with("Node 7.0.0, 6.0.0, 5.0.0, 4.0.0 and 2 more\n")
        );
    }

    #[test]
    fn remove_deletes_what_rigg_made_and_nothing_else() {
        let pc = Pc::new("");
        pc.node("22.1.0");
        pc.prepare(PathChoice::Add).unwrap();
        fs::create_dir_all(pc.home().join("cache")).unwrap();
        fs::write(pc.home().join("config.toml"), "").unwrap();
        fs::write(pc.home().join("mine.txt"), "keep").unwrap();

        assert_eq!(pc.with(remove).unwrap(), Vec::<PathBuf>::new());
        assert_eq!(pc.store.user().as_deref(), Some(""));
        let left: Vec<_> = fs::read_dir(pc.home())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["mine.txt"]);

        fs::remove_file(pc.home().join("mine.txt")).unwrap();
        assert_eq!(pc.with(remove).unwrap(), Vec::<PathBuf>::new());
        assert!(!pc.home().exists());
        assert_eq!(pc.with(remove).unwrap(), Vec::<PathBuf>::new());
    }

    #[test]
    fn remove_never_follows_a_junction() {
        let pc = Pc::new(OTHER);
        let outside = pc.dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("precious.txt"), "x").unwrap();
        let inside = pc.node("22.1.0");
        for link in [
            pc.home().join(r"versions\node\20.0.0"),
            inside.join(r"node_modules\linked"),
            pc.home().join("cache"),
        ] {
            crate::platform::create_junction(&link, &outside).unwrap();
        }
        assert_eq!(pc.with(remove).unwrap(), Vec::<PathBuf>::new());
        assert!(outside.join("precious.txt").is_file());
        assert!(!pc.home().exists());
    }

    #[test]
    fn a_file_in_use_is_reported_and_the_rest_still_goes() {
        use std::os::windows::fs::OpenOptionsExt;
        let pc = Pc::new("");
        let node = pc.node("22.1.0").join("node.exe");
        pc.prepare(PathChoice::Add).unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&node)
            .unwrap();
        assert_eq!(pc.with(remove).unwrap(), [pc.home().join("versions")]);
        assert!(!pc.bin().exists());
        drop(held);
        assert!(pc.with(remove).unwrap().is_empty());
    }

    #[test]
    fn when_path_cannot_be_changed_nothing_is_deleted() {
        let pc = Pc::new("");
        pc.node("22.1.0");
        pc.prepare(PathChoice::Add).unwrap();
        pc.store.fail_write_user();
        assert!(pc.with(remove).is_err());
        assert!(pc.bin().join("node.exe").is_file());
        assert!(pc.home().join(r"versions\node\22.1.0\node.exe").is_file());
    }
}
