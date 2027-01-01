//! Installing the shim executables (`node.exe`, `npm.exe`, `npx.exe`) into the shims dir.
//!
//! Each shim is a byte-for-byte copy of `rigg-shim.exe`. A copy is considered up to date when
//! its size and modification time equal the source's (`fs::copy` preserves the mtime).

use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Tools that get a shim in M1.
pub const SHIM_TOOLS: [&str; 3] = ["node", "npm", "npx"];

/// File name of the shim binary next to `rigg.exe`.
pub const SHIM_SOURCE_NAME: &str = if cfg!(windows) {
    "rigg-shim.exe"
} else {
    "rigg-shim"
};

/// What to do when that binary is missing.
pub const MISSING_SOURCE_HINT: &str =
    "Reinstall rigg. (Running it from source? Build rigg-shim as well.)";

/// `node.exe` etc.
pub fn shim_file_name(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    }
}

/// Path of the shim binary in `exe_dir` (the directory of the running executable).
pub fn shim_source_in(exe_dir: &Path) -> Result<PathBuf> {
    let src = exe_dir.join(SHIM_SOURCE_NAME);
    if !src.is_file() {
        return Err(Error::MissingShim(format!(
            "{SHIM_SOURCE_NAME} was not found next to rigg ({}). {MISSING_SOURCE_HINT}",
            exe_dir.display()
        )));
    }
    Ok(src)
}

/// Path of `rigg-shim.exe` next to the running executable (the CLI or the app).
pub fn shim_source() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|source| Error::Io {
        path: PathBuf::from("current_exe"),
        source,
    })?;
    shim_source_in(exe.parent().unwrap_or(Path::new(".")))
}

/// What installing a shim did (or would do).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShimAction {
    Created,
    Updated,
    UpToDate,
}

/// Size and modification time of a file.
pub type FileStamp = (u64, SystemTime);

/// Decide what to do for one shim given the source and the existing copy (pure).
pub fn decide(source: FileStamp, existing: Option<FileStamp>) -> ShimAction {
    match existing {
        None => ShimAction::Created,
        Some(e) if e == source => ShimAction::UpToDate,
        Some(_) => ShimAction::Updated,
    }
}

fn stamp(path: &Path) -> Option<FileStamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The state of every shim in `dir` relative to `source`, without changing anything.
pub fn plan(source: &Path, dir: &Path) -> Result<Vec<(String, ShimAction)>> {
    let src = stamp(source).ok_or_else(|| {
        Error::Install(format!(
            "{SHIM_SOURCE_NAME} not found at {}",
            source.display()
        ))
    })?;
    Ok(SHIM_TOOLS
        .iter()
        .map(|t| {
            let name = shim_file_name(t);
            let action = decide(src, stamp(&dir.join(&name)));
            (name, action)
        })
        .collect())
}

/// Create `dir` and bring every shim up to date. A shim that is currently running (and so
/// cannot be overwritten) is renamed aside first; the leftover `.old` file is cleaned up on
/// a later run.
pub fn install(source: &Path, dir: &Path) -> Result<Vec<(String, ShimAction)>> {
    let actions = plan(source, dir)?;
    std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    for (name, action) in &actions {
        place(source, &dir.join(name), *action)?;
    }
    Ok(actions)
}

/// Copy `source` to `dest` unless `action` says it is up to date; leftovers of earlier
/// replacements are cleaned up first.
fn place(source: &Path, dest: &Path, action: ShimAction) -> Result<()> {
    // Clean leftovers from earlier replacements (ignore failures: may still be running).
    let _ = std::fs::remove_file(dest.with_extension("old"));
    if action == ShimAction::UpToDate {
        return Ok(());
    }
    if dest.exists() && std::fs::remove_file(dest).is_err() {
        let old: PathBuf = dest.with_extension("old");
        std::fs::rename(dest, &old).map_err(|e| io(dest, e))?;
    }
    std::fs::copy(source, dest).map_err(|e| io(dest, e))?;
    Ok(())
}

/// Are `node`, `npm` and `npx` wanted in `<home>\bin`? Only while rigg has a Node.js version:
/// that folder comes first on PATH, so a file there beats every other Node.js.
pub fn wanted(home: &Path) -> bool {
    crate::paths::installed_versions_in(home, crate::Tool::Node)
        // Unreadable: keep what is there rather than take `node` away.
        .map_or(true, |v| !v.is_empty())
}

/// Remove `node`, `npm` and `npx` from `dir`; returns the names that were there. One that is
/// running is renamed aside, as in [`install`].
pub fn remove_all(dir: &Path) -> Result<Vec<String>> {
    let mut removed = Vec::new();
    for tool in SHIM_TOOLS {
        let name = shim_file_name(tool);
        let file = dir.join(&name);
        let _ = std::fs::remove_file(file.with_extension("old"));
        if !file.is_file() {
            continue;
        }
        if std::fs::remove_file(&file).is_err() {
            std::fs::rename(&file, file.with_extension("old")).map_err(|e| io(&file, e))?;
        }
        removed.push(name);
    }
    Ok(removed)
}

/// Bring the single shim `<name>.exe` in `dir` up to date (a bin shim of an npm global).
pub fn install_named(source: &Path, dir: &Path, name: &str) -> Result<ShimAction> {
    let src = stamp(source).ok_or_else(|| {
        Error::Install(format!(
            "{SHIM_SOURCE_NAME} not found at {}",
            source.display()
        ))
    })?;
    let dest = dir.join(shim_file_name(name));
    let action = decide(src, stamp(&dest));
    std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    place(source, &dest, action)?;
    Ok(action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn decision_table() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        let src = (10, t);
        assert_eq!(decide(src, None), ShimAction::Created);
        assert_eq!(decide(src, Some((10, t))), ShimAction::UpToDate);
        assert_eq!(decide(src, Some((11, t))), ShimAction::Updated);
        assert_eq!(
            decide(src, Some((10, t + Duration::from_secs(1)))),
            ShimAction::Updated
        );
    }

    #[test]
    fn install_creates_then_is_idempotent_then_updates() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join(SHIM_SOURCE_NAME);
        std::fs::write(&src, b"v1 shim").unwrap();
        let dir = t.path().join("bin");

        let first = install(&src, &dir).unwrap();
        assert_eq!(first.len(), 3);
        assert!(first.iter().all(|(_, a)| *a == ShimAction::Created));
        for tool in SHIM_TOOLS {
            assert_eq!(
                std::fs::read(dir.join(shim_file_name(tool))).unwrap(),
                b"v1 shim"
            );
        }

        let second = install(&src, &dir).unwrap();
        assert!(second.iter().all(|(_, a)| *a == ShimAction::UpToDate));

        std::fs::write(&src, b"version two").unwrap();
        let third = plan(&src, &dir).unwrap();
        assert!(third.iter().all(|(_, a)| *a == ShimAction::Updated));
        let fourth = install(&src, &dir).unwrap();
        assert!(fourth.iter().all(|(_, a)| *a == ShimAction::Updated));
        assert_eq!(
            std::fs::read(dir.join(shim_file_name("npx"))).unwrap(),
            b"version two"
        );
    }

    #[test]
    fn shim_source_in_finds_the_binary_or_explains_where_it_looked() {
        let t = tempfile::tempdir().unwrap();
        let err = shim_source_in(t.path()).unwrap_err();
        assert!(matches!(err, Error::MissingShim(_)), "{err}");
        let msg = err.to_string();
        assert!(msg.contains(SHIM_SOURCE_NAME), "{msg}");
        assert!(msg.contains(&t.path().display().to_string()), "{msg}");
        assert!(msg.contains("Reinstall rigg"), "{msg}");
        let src = t.path().join(SHIM_SOURCE_NAME);
        std::fs::write(&src, b"x").unwrap();
        assert_eq!(shim_source_in(t.path()).unwrap(), src);
    }

    #[test]
    fn install_named_makes_one_shim_under_any_name() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join(SHIM_SOURCE_NAME);
        std::fs::write(&src, b"v1 shim").unwrap();
        let dir = t.path().join("bin");
        assert_eq!(
            install_named(&src, &dir, "tsc").unwrap(),
            ShimAction::Created
        );
        assert_eq!(
            std::fs::read(dir.join(shim_file_name("tsc"))).unwrap(),
            b"v1 shim"
        );
        assert!(!dir.join(shim_file_name("node")).exists());
        assert_eq!(
            install_named(&src, &dir, "tsc").unwrap(),
            ShimAction::UpToDate
        );
        std::fs::write(&src, b"newer shim").unwrap();
        assert_eq!(
            install_named(&src, &dir, "tsc").unwrap(),
            ShimAction::Updated
        );
        assert_eq!(
            std::fs::read(dir.join(shim_file_name("tsc"))).unwrap(),
            b"newer shim"
        );
        let err = install_named(&t.path().join("nope"), &dir, "ng").unwrap_err();
        assert!(err.to_string().contains("nope"), "{err}");
    }

    #[test]
    fn missing_source_is_a_clear_error() {
        let t = tempfile::tempdir().unwrap();
        let err = plan(&t.path().join("nope"), t.path()).unwrap_err();
        assert!(err.to_string().contains(SHIM_SOURCE_NAME), "{err}");
    }

    #[test]
    fn plan_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join(SHIM_SOURCE_NAME);
        std::fs::write(&src, b"x").unwrap();
        let dir = t.path().join("bin");
        plan(&src, &dir).unwrap();
        assert!(!dir.exists());
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use proptest::prelude::*;

    fn setup(content: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join(SHIM_SOURCE_NAME);
        std::fs::write(&src, content).unwrap();
        let dir = t.path().join("bin");
        (t, src, dir)
    }

    fn actions(v: &[(String, ShimAction)]) -> Vec<ShimAction> {
        v.iter().map(|(_, a)| *a).collect()
    }

    #[test]
    fn names_and_constants() {
        assert_eq!(SHIM_TOOLS, ["node", "npm", "npx"]);
        if cfg!(windows) {
            assert_eq!(SHIM_SOURCE_NAME, "rigg-shim.exe");
            assert_eq!(shim_file_name("node"), "node.exe");
            assert_eq!(shim_file_name("\u{65e5}\u{672c}"), "\u{65e5}\u{672c}.exe");
        } else {
            assert_eq!(SHIM_SOURCE_NAME, "rigg-shim");
            assert_eq!(shim_file_name("node"), "node");
        }
    }

    #[test]
    fn plan_reports_names_in_shim_tools_order() {
        let (_t, src, dir) = setup(b"x");
        let plan = plan(&src, &dir).unwrap();
        let names: Vec<&str> = plan.iter().map(|(n, _)| n.as_str()).collect();
        let want: Vec<String> = SHIM_TOOLS.iter().map(|t| shim_file_name(t)).collect();
        assert_eq!(names, want);
    }

    #[test]
    fn plan_mixes_actions_per_shim() {
        let (_t, src, dir) = setup(b"shim bytes");
        install(&src, &dir).unwrap();
        // node: untouched; npm: removed; npx: contents changed.
        std::fs::remove_file(dir.join(shim_file_name("npm"))).unwrap();
        std::fs::write(dir.join(shim_file_name("npx")), b"tampered!!!").unwrap();
        let p = plan(&src, &dir).unwrap();
        assert_eq!(
            actions(&p),
            [
                ShimAction::UpToDate,
                ShimAction::Created,
                ShimAction::Updated
            ]
        );
        let done = install(&src, &dir).unwrap();
        assert_eq!(actions(&done), actions(&p));
        assert!(
            install(&src, &dir)
                .unwrap()
                .iter()
                .all(|(_, a)| *a == ShimAction::UpToDate)
        );
    }

    #[test]
    fn same_size_but_different_mtime_counts_as_updated() {
        let (_t, src, dir) = setup(b"1234");
        install(&src, &dir).unwrap();
        let node = dir.join(shim_file_name("node"));
        let f = std::fs::OpenOptions::new().write(true).open(&node).unwrap();
        f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(86_400))
            .unwrap();
        drop(f);
        let p = plan(&src, &dir).unwrap();
        assert_eq!(
            actions(&p),
            [
                ShimAction::Updated,
                ShimAction::UpToDate,
                ShimAction::UpToDate
            ]
        );
        install(&src, &dir).unwrap();
        assert!(
            plan(&src, &dir)
                .unwrap()
                .iter()
                .all(|(_, a)| *a == ShimAction::UpToDate)
        );
    }

    #[test]
    fn missing_source_creates_nothing() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("bin");
        let err = install(&t.path().join(SHIM_SOURCE_NAME), &dir).unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err:?}");
        assert!(err.to_string().contains("not found"), "{err}");
        assert!(!dir.exists());
    }

    #[test]
    fn source_that_is_a_directory_fails_with_an_io_error() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join(SHIM_SOURCE_NAME);
        std::fs::create_dir(&src).unwrap();
        let dir = t.path().join("bin");
        match install(&src, &dir) {
            Err(Error::Io { path, .. }) => assert_eq!(path, dir.join(shim_file_name("node"))),
            other => panic!("expected Io error, got {other:?}"),
        }
    }

    #[test]
    fn shims_dir_that_is_a_file_fails_with_an_io_error() {
        let (t, src, _) = setup(b"x");
        let dir = t.path().join("not-a-dir");
        std::fs::write(&dir, "i am a file").unwrap();
        match install(&src, &dir) {
            Err(Error::Io { path, .. }) => assert_eq!(path, dir),
            other => panic!("expected Io error, got {other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&dir).unwrap(), "i am a file");
    }

    #[test]
    fn unicode_and_nested_destination_directories() {
        let (t, src, _) = setup(b"shim");
        let dir = t
            .path()
            .join("Jos\u{e9} \u{dc}ser")
            .join("\u{65e5}\u{672c} shims");
        install(&src, &dir).unwrap();
        for tool in SHIM_TOOLS {
            assert_eq!(
                std::fs::read(dir.join(shim_file_name(tool))).unwrap(),
                b"shim"
            );
        }
    }

    #[test]
    fn empty_source_file_is_installed_as_is() {
        let (_t, src, dir) = setup(b"");
        let done = install(&src, &dir).unwrap();
        assert!(done.iter().all(|(_, a)| *a == ShimAction::Created));
        assert_eq!(
            std::fs::metadata(dir.join(shim_file_name("node")))
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn stale_old_files_are_cleaned_up_even_when_everything_is_current() {
        let (_t, src, dir) = setup(b"shim");
        install(&src, &dir).unwrap();
        let stale = dir.join(shim_file_name("node")).with_extension("old");
        std::fs::write(&stale, "leftover").unwrap();
        let done = install(&src, &dir).unwrap();
        assert!(done.iter().all(|(_, a)| *a == ShimAction::UpToDate));
        assert!(!stale.exists());
    }

    /// A running executable cannot be deleted but can be renamed: the installer must move it
    /// aside and still put the new shim in place.
    #[cfg(windows)]
    #[test]
    fn a_running_shim_is_renamed_aside_and_replaced() {
        let (_t, src, dir) = setup(b"new shim");
        std::fs::create_dir_all(&dir).unwrap();
        let node = dir.join(shim_file_name("node"));
        let ping = Path::new(&std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("PING.EXE");
        std::fs::copy(&ping, &node).unwrap();
        let mut child = std::process::Command::new(&node)
            .args(["-n", "30", "127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("ping copy should start");

        let result = install(&src, &dir);
        let old = node.with_extension("old");
        let (replaced, old_exists) = (
            std::fs::read(&node)
                .map(|b| b == b"new shim")
                .unwrap_or(false),
            old.exists(),
        );
        child.kill().unwrap();
        child.wait().unwrap();

        let done = result.unwrap();
        assert_eq!(done[0].1, ShimAction::Updated);
        assert!(replaced, "node shim must hold the new bytes");
        assert!(old_exists, "the running image was moved to node.old");

        // Once the process is gone the next run removes the leftover.
        install(&src, &dir).unwrap();
        assert!(!old.exists());
    }

    /// If the shim can neither be deleted nor renamed, the error names the shim and nothing
    /// is half-written.
    #[cfg(windows)]
    #[test]
    fn a_locked_shim_that_cannot_be_renamed_is_an_error() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_t, src, dir) = setup(b"new shim");
        std::fs::create_dir_all(&dir).unwrap();
        let node = dir.join(shim_file_name("node"));
        std::fs::write(&node, b"old").unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&node)
            .unwrap();
        let err = install(&src, &dir).unwrap_err();
        drop(lock);
        match err {
            Error::Io { path, .. } => assert_eq!(path, node),
            other => panic!("expected Io error, got {other:?}"),
        }
        assert_eq!(std::fs::read(&node).unwrap(), b"old");
        assert!(!node.with_extension("old").exists());
    }

    proptest! {
        #[test]
        fn decide_is_total_and_consistent(
            size in any::<u64>(),
            secs in 0u64..4_000_000_000,
            other_size in any::<u64>(),
            other_secs in 0u64..4_000_000_000,
            exists in any::<bool>(),
        ) {
            let at = |s| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
            let src = (size, at(secs));
            let existing = exists.then_some((other_size, at(other_secs)));
            let got = decide(src, existing);
            match existing {
                None => prop_assert_eq!(got, ShimAction::Created),
                Some(e) if e == src => prop_assert_eq!(got, ShimAction::UpToDate),
                Some(_) => prop_assert_eq!(got, ShimAction::Updated),
            }
            prop_assert_eq!(decide(src, Some(src)), ShimAction::UpToDate);
        }
    }
}
