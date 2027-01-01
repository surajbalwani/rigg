//! The one function that deletes sandbox files (`docs/api/sandbox.md`, "Deleting").

use super::MARKER;
use crate::{Error, Result, platform};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Files that are removed last when the whole sandbox goes, so a delete that stops halfway
/// leaves a folder that still opens and can be reset again.
const LAST: [&str; 2] = [super::machine::FILE, MARKER];

fn refused(target: &Path, why: &str) -> Error {
    Error::Detect(format!("will not delete {}: {why}", target.display()))
}

fn io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// `path` without a `\\?\` prefix.
fn plain(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// An absolute path with `.` and `..` resolved as text. `None` for anything that Windows
/// could read differently from how it looks.
fn resolve_dots(path: &Path) -> Option<PathBuf> {
    let path = plain(path);
    if !path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    let mut names = 0usize;
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => out.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                names = names.checked_sub(1)?;
                out.pop();
            }
            Component::Normal(name) => {
                let name = name.to_str()?;
                // Windows drops trailing dots and spaces (so `.. ` can mean `..`), and a
                // colon names a stream or a drive.
                if name.ends_with(['.', ' ']) || name.contains([':', '\0']) {
                    return None;
                }
                names += 1;
                out.push(name);
            }
        }
    }
    Some(out)
}

fn folded(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// The target with `.` and `..` resolved, when it is `root` or inside it. Text only: links
/// are checked by [`guarded_delete`].
pub fn check_target(root: &Path, target: &Path) -> Result<PathBuf> {
    let root =
        resolve_dots(root).ok_or_else(|| refused(target, "the sandbox path is not plain"))?;
    let resolved =
        resolve_dots(target).ok_or_else(|| refused(target, "it is not a plain absolute path"))?;
    if !folded(&resolved).starts_with(&folded(&root)) {
        return Err(refused(target, "it is outside the sandbox"));
    }
    Ok(resolved)
}

/// Where `path` really is, following links: its nearest existing part is canonicalized.
fn real_location(path: &Path) -> Result<PathBuf> {
    let existing = path
        .ancestors()
        .find(|p| fs::symlink_metadata(p).is_ok())
        .ok_or_else(|| refused(path, "nothing of it exists"))?;
    let real = fs::canonicalize(existing).map_err(|e| io(existing, e))?;
    Ok(plain(&real))
}

/// Delete `target`, which must be `root` or inside it. Refuses, deleting nothing, unless the
/// sandbox `root` is absolute and holds the marker file, and neither `..` nor a link leads
/// the target out. Junctions and symlinks are removed themselves and never followed.
pub fn guarded_delete(root: &Path, target: &Path) -> Result<()> {
    if !root.is_absolute() {
        return Err(refused(target, "the sandbox path is not absolute"));
    }
    let root_meta = fs::symlink_metadata(root).map_err(|e| io(root, e))?;
    if !root_meta.is_dir() || platform::is_reparse_point(&root_meta) {
        return Err(refused(target, "the sandbox is not a real folder"));
    }
    if !fs::symlink_metadata(root.join(MARKER)).is_ok_and(|m| m.is_file()) {
        return Err(refused(
            target,
            &format!("{} has no {MARKER} marker", root.display()),
        ));
    }
    let resolved = check_target(root, target)?;
    let is_root = folded(&resolved) == folded(&check_target(root, root)?);
    if !is_root {
        let parent = resolved
            .parent()
            .ok_or_else(|| refused(target, "it has no parent"))?;
        if !folded(&real_location(parent)?).starts_with(&folded(&real_location(root)?)) {
            return Err(refused(target, "a link leads it outside the sandbox"));
        }
    }
    if fs::symlink_metadata(&resolved).is_err() {
        return Ok(());
    }
    if is_root {
        for entry in fs::read_dir(&resolved).map_err(|e| io(&resolved, e))? {
            let entry = entry.map_err(|e| io(&resolved, e))?;
            if !LAST.iter().any(|l| entry.file_name() == *l) {
                remove(&entry.path())?;
            }
        }
        for name in LAST {
            let file = resolved.join(name);
            if fs::symlink_metadata(&file).is_ok() {
                remove(&file)?;
            }
        }
        return retry(&resolved, || fs::remove_dir(&resolved));
    }
    remove(&resolved)
}

/// A program that just ran (`node -v` from a scan) can hold its file for a moment.
fn retry(path: &Path, mut f: impl FnMut() -> std::io::Result<()>) -> Result<()> {
    let mut tries = 0;
    loop {
        match f() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(io(path, e)),
        }
    }
}

/// Remove one entry and, for a real folder only, what is in it.
fn remove(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|e| io(path, e))?;
    if platform::is_reparse_point(&meta) {
        // The link itself: a folder link goes with `remove_dir`, a file link with `remove_file`.
        return retry(path, || {
            fs::remove_dir(path).or_else(|_| fs::remove_file(path))
        });
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| io(path, e))? {
            remove(&entry.map_err(|e| io(path, e))?.path())?;
        }
        return retry(path, || fs::remove_dir(path));
    }
    let mut permissions = meta.permissions();
    if permissions.readonly() {
        // Windows refuses to delete a read-only file.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions).map_err(|e| io(path, e))?;
    }
    retry(path, || fs::remove_file(path))
}
