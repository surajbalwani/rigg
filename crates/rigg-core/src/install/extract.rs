//! Zip extraction with a stripped top-level folder, zip-slip protection and atomic publish.

use super::CancelToken;
use crate::{Error, Result};
use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// A path component Windows treats specially: a reserved device name (`CON`, `NUL`,
/// `COM1`..`COM9`, `LPT1`..`LPT9`, ...), with or without an extension and in any case, or a
/// name ending in a dot or a space (which Windows silently strips).
fn is_windows_reserved(component: &str) -> bool {
    if component.ends_with('.') || component.ends_with(' ') {
        return true;
    }
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        s => {
            s.len() == 4
                && (s.starts_with("COM") || s.starts_with("LPT"))
                && matches!(s.as_bytes()[3], b'1'..=b'9')
        }
    }
}

/// Turn an archive entry name into a safe relative path, or `None` if it could escape the
/// extraction root (absolute path, drive letter, `..`) or names something Windows treats
/// specially (reserved device names, trailing dots or spaces). Empty components are dropped.
pub fn safe_relative(name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') || name.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for comp in Path::new(&name).components() {
        match comp {
            Component::Normal(c) => {
                if is_windows_reserved(&c.to_string_lossy()) {
                    return None;
                }
                out.push(c)
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Extract `zip_path` into `dest`, removing the single top-level directory named `top`
/// from every entry. Any unsafe entry aborts the extraction.
pub fn extract_stripped(zip_path: &Path, dest: &Path, top: &str) -> Result<()> {
    extract_stripped_with(zip_path, dest, top, &CancelToken::new(), &mut |_, _| {})
}

/// [`extract_stripped`] that checks `cancel` before every entry (stopping with
/// [`Error::Cancelled`]) and calls `progress(entries_done, entries_total)` after each one.
pub fn extract_stripped_with(
    zip_path: &Path,
    dest: &Path,
    top: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let bad = |m: String| Error::Install(format!("{}: {m}", zip_path.display()));
    let file = File::open(zip_path).map_err(io_err(zip_path))?;
    let mut zip = ZipArchive::new(file).map_err(|e| bad(format!("not a valid zip: {e}")))?;
    fs::create_dir_all(dest).map_err(io_err(dest))?;
    let mut extracted = 0usize;

    let total = zip.len() as u64;
    for i in 0..zip.len() {
        cancel.check()?;
        progress(i as u64, total);
        let mut entry = zip
            .by_index(i)
            .map_err(|e| bad(format!("bad entry {i}: {e}")))?;
        let name = entry
            .name()
            .map_err(|e| bad(format!("bad name for entry {i}: {e}")))?
            .into_owned();
        let rel =
            safe_relative(&name).ok_or_else(|| bad(format!("unsafe path in archive: {name}")))?;
        let mut comps = rel.components();
        match comps.next() {
            None => continue,
            Some(Component::Normal(c)) if c == top => {}
            Some(_) => return Err(bad(format!("unexpected entry outside {top}/: {name}"))),
        }
        let rel: PathBuf = comps.collect();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dest.join(&rel);
        extracted += 1;
        if entry.is_dir() || name.ends_with('/') {
            fs::create_dir_all(&target).map_err(io_err(&target))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        let out = File::create(&target).map_err(io_err(&target))?;
        let mut w = BufWriter::with_capacity(128 * 1024, out);
        io::copy(&mut entry, &mut w).map_err(io_err(&target))?;
    }
    progress(total, total);
    if extracted == 0 {
        return Err(bad(format!("the archive contains no files under {top}/")));
    }
    Ok(())
}

/// Extract into a temp directory beside `final_dir`, then rename it into place so a
/// half-extracted version never has the final name.
pub fn extract_atomic(zip_path: &Path, final_dir: &Path, top: &str) -> Result<()> {
    extract_atomic_with(
        zip_path,
        final_dir,
        top,
        &CancelToken::new(),
        &mut |_, _| {},
    )
}

/// [`extract_atomic`] with cancellation and progress (see [`extract_stripped_with`]). A
/// cancelled extraction removes its temporary directory; `final_dir` is never created.
pub fn extract_atomic_with(
    zip_path: &Path,
    final_dir: &Path,
    top: &str,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let parent = final_dir
        .parent()
        .ok_or_else(|| Error::Install("version directory has no parent".into()))?;
    fs::create_dir_all(parent).map_err(io_err(parent))?;
    let leaf = final_dir.file_name().unwrap_or_default().to_string_lossy();
    let tmp = parent.join(format!(".tmp-{leaf}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    if let Err(e) = extract_stripped_with(zip_path, &tmp, top, cancel, progress) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    rename_patiently(&tmp, final_dir).map_err(|e| {
        let _ = fs::remove_dir_all(&tmp);
        io_err(final_dir)(e)
    })
}

/// Rename a folder whose files were just written. Antivirus scanners sometimes hold new files
/// briefly on Windows, which makes the rename fail, so it is tried a few times.
pub(crate) fn rename_patiently(from: &Path, to: &Path) -> io::Result<()> {
    // Unit tests retry without the real-world pause.
    const BACKOFF_MS: u64 = if cfg!(test) { 1 } else { 200 };
    let mut result = fs::rename(from, to);
    for attempt in 1..5 {
        if result.is_ok() {
            break;
        }
        #[cfg(test)]
        BEFORE_RETRY.with_borrow_mut(|f| f());
        std::thread::sleep(std::time::Duration::from_millis(BACKOFF_MS * attempt));
        result = fs::rename(from, to);
    }
    result
}

#[cfg(test)]
thread_local! {
    static BEFORE_RETRY: std::cell::RefCell<Box<dyn FnMut()>> =
        std::cell::RefCell::new(Box::new(|| {}));
}

/// Run `f` on this thread before each retry of [`rename_patiently`], so a test can let go of a
/// file at exactly that moment. Only Windows refuses to rename a folder with an open file in it.
#[cfg(all(test, windows))]
pub(crate) fn before_retry(f: impl FnMut() + 'static) {
    BEFORE_RETRY.set(Box::new(f));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in entries {
            if name.ends_with('/') {
                z.add_directory(*name, SimpleFileOptions::default())
                    .unwrap();
            } else {
                z.start_file(*name, SimpleFileOptions::default()).unwrap();
                z.write_all(data).unwrap();
            }
        }
        z.finish().unwrap();
    }

    #[test]
    fn safe_relative_rules() {
        assert_eq!(safe_relative("a/b.txt"), Some(PathBuf::from("a/b.txt")));
        assert_eq!(safe_relative("a\\b.txt"), Some(PathBuf::from("a/b.txt")));
        assert!(safe_relative("../evil").is_none());
        assert!(safe_relative("a/../../evil").is_none());
        assert!(safe_relative("/abs").is_none());
        assert!(safe_relative("C:/windows").is_none());
        assert!(safe_relative("C:\\windows\\x").is_none());
        assert!(safe_relative("..\\evil").is_none());
    }

    #[test]
    fn strips_top_level_and_publishes_atomically() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(
            &zp,
            &[
                ("node-v1-win-x64/", b""),
                ("node-v1-win-x64/node.exe", b"EXE"),
                ("node-v1-win-x64/node_modules/npm/package.json", b"{}"),
            ],
        );
        let fin = t.path().join("versions").join("node").join("1.0.0");
        extract_atomic(&zp, &fin, "node-v1-win-x64").unwrap();
        assert_eq!(fs::read(fin.join("node.exe")).unwrap(), b"EXE");
        assert!(fin.join("node_modules/npm/package.json").is_file());
        let leftovers: Vec<_> = fs::read_dir(fin.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec!["1.0.0"]);
    }

    #[test]
    fn rejects_zip_slip_and_leaves_nothing() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("evil.zip");
        make_zip(
            &zp,
            &[("top/ok.txt", b"ok"), ("top/../../evil.txt", b"pwned")],
        );
        let fin = t.path().join("versions").join("node").join("9.9.9");
        let err = extract_atomic(&zp, &fin, "top").unwrap_err();
        assert!(err.to_string().contains("unsafe path"), "{err}");
        assert!(!fin.exists());
        assert!(!t.path().join("versions").join("evil.txt").exists());
        assert!(!t.path().join("evil.txt").exists());
        // The temp dir is cleaned up too.
        assert_eq!(
            fs::read_dir(t.path().join("versions/node"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn rejects_entries_outside_top_folder() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("x.zip");
        make_zip(&zp, &[("other/file", b"x")]);
        let fin = t.path().join("v").join("1");
        assert!(extract_atomic(&zp, &fin, "top").is_err());
        assert!(!fin.exists());
    }

    // ---------------------------------------------------------------- more coverage

    /// Every file and directory below `root`, relative, sorted, `/`-separated.
    fn tree(root: &Path) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(rel);
                if p.is_dir() {
                    walk(&p, root, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    /// Extract `entries` (top folder `top`) into `<tmp>/versions/node/1.0.0`.
    fn extract_entries(entries: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf, Result<()>) {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, entries);
        let fin = t.path().join("versions").join("node").join("1.0.0");
        let r = extract_atomic(&zp, &fin, "top");
        (t, fin, r)
    }

    #[test]
    fn safe_relative_accepts_ordinary_names() {
        for (input, want) in [
            ("a.txt", "a.txt"),
            ("top/a.txt", "top/a.txt"),
            ("top\\a.txt", "top/a.txt"),
            ("top/./a.txt", "top/a.txt"),
            ("./top/a.txt", "top/a.txt"),
            ("top//a.txt", "top/a.txt"),
            ("top/a b/c d.txt", "top/a b/c d.txt"),
            (
                "top/h\u{e9}llo/\u{65e5}\u{672c}.txt",
                "top/h\u{e9}llo/\u{65e5}\u{672c}.txt",
            ),
            ("top/.hidden", "top/.hidden"),
            ("top/a..b/..c", "top/a..b/..c"),
            ("dir/", "dir"),
            ("", ""),
            (".", ""),
        ] {
            assert_eq!(
                safe_relative(input),
                Some(PathBuf::from(want)),
                "input {input:?}"
            );
        }
    }

    #[test]
    fn safe_relative_rejects_every_escape_variant() {
        for bad in [
            "..",
            "../evil.txt",
            "..\\evil.txt",
            "top/..",
            "top/../evil.txt",
            "top/../../evil.txt",
            "top\\..\\..\\evil.txt",
            "top/a/../../..",
            "/abs/evil.txt",
            "\\abs\\evil.txt",
            "\\..\\evil",
            "C:/evil.txt",
            "C:\\evil.txt",
            "c:evil.txt",
            "Z:\\",
            "\\\\server\\share\\evil.txt",
            "//server/share/evil.txt",
            "\\\\?\\C:\\evil.txt",
            "//?/C:/evil.txt",
            "top/C:/evil.txt",
            "top/file.txt:stream",
            "top/a:b",
        ] {
            assert_eq!(safe_relative(bad), None, "{bad:?} must be refused");
        }
    }

    #[test]
    fn every_zip_slip_variant_aborts_extraction_and_writes_nothing() {
        for bad in [
            "top/../evil.txt",
            "top/../../evil.txt",
            "../evil.txt",
            "..\\evil.txt",
            "top\\..\\..\\evil.txt",
            "/abs/evil.txt",
            "\\abs\\evil.txt",
            "C:/evil.txt",
            "C:\\evil.txt",
            "\\\\server\\share\\evil.txt",
            "//server/share/evil.txt",
            "top/file.txt:stream",
        ] {
            let (t, fin, r) = extract_entries(&[("top/ok.txt", b"ok"), (bad, b"pwned")]);
            let err = r.unwrap_err();
            assert!(matches!(err, Error::Install(_)), "{bad}: {err}");
            assert!(err.to_string().contains("unsafe path"), "{bad}: {err}");
            assert!(!fin.exists(), "{bad}: final dir must not exist");
            assert_eq!(
                tree(t.path()),
                vec!["a.zip", "versions", "versions/node"],
                "{bad}: nothing may be left behind"
            );
        }
    }

    #[test]
    fn an_unsafe_entry_first_in_the_archive_also_writes_nothing() {
        let (t, fin, r) = extract_entries(&[("../evil.txt", b"x"), ("top/ok.txt", b"ok")]);
        assert!(r.is_err());
        assert!(!fin.exists());
        assert!(!t.path().join("evil.txt").exists());
        assert!(!t.path().join("versions").join("evil.txt").exists());
    }

    #[test]
    fn slash_and_backslash_names_extract_to_the_same_layout() {
        let (_t, fin, r) = extract_entries(&[
            ("top\\sub\\a.txt", b"A"),
            ("top/sub/b.txt", b"B"),
            ("top/./c.txt", b"C"),
            ("top//d.txt", b"D"),
        ]);
        r.unwrap();
        assert_eq!(
            tree(&fin),
            vec!["c.txt", "d.txt", "sub", "sub/a.txt", "sub/b.txt"]
        );
        assert_eq!(fs::read(fin.join("sub").join("a.txt")).unwrap(), b"A");
    }

    #[test]
    fn unicode_and_spaces_in_names_survive() {
        let (_t, fin, r) = extract_entries(&[
            ("top/h\u{e9}llo w\u{f6}rld/\u{65e5}\u{672c}.txt", b"u"),
            ("top/with space.txt", b"s"),
        ]);
        r.unwrap();
        assert_eq!(
            fs::read(
                fin.join("h\u{e9}llo w\u{f6}rld")
                    .join("\u{65e5}\u{672c}.txt")
            )
            .unwrap(),
            b"u"
        );
        assert_eq!(fs::read(fin.join("with space.txt")).unwrap(), b"s");
    }

    #[test]
    fn an_empty_zip_is_an_install_error() {
        let (t, fin, r) = extract_entries(&[]);
        let err = r.unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
        assert!(!fin.exists());
        assert_eq!(
            fs::read_dir(t.path().join("versions/node"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn a_zip_with_only_the_top_folder_entry_is_an_install_error() {
        let (_t, fin, r) = extract_entries(&[("top/", b"")]);
        assert!(matches!(r.unwrap_err(), Error::Install(_)));
        assert!(!fin.exists());
    }

    #[test]
    fn missing_top_folder_is_refused() {
        // Files at the archive root, a differently named folder, a name that merely starts
        // with the top folder's name, and a different case.
        for name in [
            "node.exe",
            "other/node.exe",
            "topx/node.exe",
            "Top/node.exe",
        ] {
            let (t, fin, r) = extract_entries(&[(name, b"x")]);
            let err = r.unwrap_err();
            assert!(
                err.to_string().contains("unexpected entry outside top/"),
                "{name}: {err}"
            );
            assert!(!fin.exists(), "{name}");
            assert_eq!(
                tree(t.path()),
                vec!["a.zip", "versions", "versions/node"],
                "{name}"
            );
        }
    }

    #[test]
    fn a_stray_entry_outside_the_top_folder_after_valid_ones_discards_everything() {
        let (_t, fin, r) = extract_entries(&[("top/ok.txt", b"ok"), ("README", b"x")]);
        assert!(r.is_err());
        assert!(!fin.exists());
    }

    #[test]
    fn an_entry_named_exactly_like_the_top_folder_is_ignored() {
        let (_t, fin, r) =
            extract_entries(&[("top", b"a file called top"), ("top/real.txt", b"r")]);
        r.unwrap();
        assert_eq!(tree(&fin), vec!["real.txt"]);
    }

    #[test]
    fn duplicate_paths_keep_the_last_entry() {
        // The zip writer refuses identical names, so use spellings that normalize alike.
        let (_t, fin, r) = extract_entries(&[
            ("top/a.txt", b"first"),
            ("top\\a.txt", b"second"),
            ("top/./a.txt", b"third and longest"),
            ("top/b.txt", b"b"),
            ("top//b.txt", b"B"),
        ]);
        r.unwrap();
        assert_eq!(fs::read(fin.join("a.txt")).unwrap(), b"third and longest");
        assert_eq!(fs::read(fin.join("b.txt")).unwrap(), b"B");
        assert_eq!(tree(&fin), vec!["a.txt", "b.txt"]);
    }

    #[test]
    fn a_shorter_duplicate_truncates_the_earlier_longer_file() {
        let (_t, fin, r) =
            extract_entries(&[("top/a.txt", b"long long long"), ("top\\a.txt", b"x")]);
        r.unwrap();
        assert_eq!(fs::read(fin.join("a.txt")).unwrap(), b"x");
    }

    #[test]
    fn a_file_that_is_also_a_directory_fails_and_cleans_up() {
        for entries in [
            vec![("top/a", &b"file"[..]), ("top/a/b.txt", &b"x"[..])],
            vec![("top/a/", &b""[..]), ("top/a", &b"file"[..])],
        ] {
            let (t, fin, r) = extract_entries(&entries);
            let err = r.unwrap_err();
            assert!(matches!(err, Error::Io { .. }), "{err}");
            assert!(!fin.exists());
            assert_eq!(tree(t.path()), vec!["a.zip", "versions", "versions/node"]);
        }
    }

    #[test]
    fn directory_entries_create_empty_directories() {
        let (_t, fin, r) = extract_entries(&[("top/empty/", b""), ("top/a/b/c/", b"")]);
        r.unwrap();
        assert_eq!(tree(&fin), vec!["a", "a/b", "a/b/c", "empty"]);
    }

    #[test]
    fn deep_paths_without_directory_entries_are_created() {
        let (_t, fin, r) = extract_entries(&[("top/a/b/c/d/e/f.txt", b"deep")]);
        r.unwrap();
        assert_eq!(fs::read(fin.join("a/b/c/d/e/f.txt")).unwrap(), b"deep");
    }

    #[test]
    fn large_and_empty_files_round_trip() {
        let big: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
        let (_t, fin, r) = extract_entries(&[("top/big.bin", &big), ("top/empty.txt", b"")]);
        r.unwrap();
        assert_eq!(fs::read(fin.join("big.bin")).unwrap(), big);
        assert_eq!(fs::read(fin.join("empty.txt")).unwrap().len(), 0);
    }

    #[test]
    fn garbage_empty_and_missing_archives_are_clean_errors() {
        let t = tempfile::tempdir().unwrap();
        let fin = t.path().join("v").join("1");
        for (name, body) in [
            ("garbage.zip", &b"this is not a zip file at all"[..]),
            ("empty.zip", &b""[..]),
            ("pk.zip", &b"PK\x03\x04"[..]),
        ] {
            let zp = t.path().join(name);
            fs::write(&zp, body).unwrap();
            let err = extract_atomic(&zp, &fin, "top").unwrap_err();
            assert!(matches!(err, Error::Install(_)), "{name}: {err}");
            assert!(err.to_string().contains("not a valid zip"), "{name}: {err}");
            assert!(!fin.exists());
        }
        let err = extract_atomic(&t.path().join("missing.zip"), &fin, "top").unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
        assert!(!fin.exists());
    }

    #[test]
    fn a_truncated_archive_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, &[("top/a.txt", &[7u8; 5000]), ("top/b.txt", b"b")]);
        let bytes = fs::read(&zp).unwrap();
        let fin = t.path().join("v").join("1");
        for cut in [bytes.len() / 2, bytes.len() - 5, 10] {
            fs::write(&zp, &bytes[..cut]).unwrap();
            assert!(extract_atomic(&zp, &fin, "top").is_err(), "cut at {cut}");
            assert!(!fin.exists());
        }
    }

    #[test]
    fn corrupted_entry_data_is_detected_and_cleaned_up() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        // Incompressible bytes so the stored/deflated body is easy to find and damage.
        let payload: Vec<u8> = (0..4000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
            .collect();
        make_zip(&zp, &[("top/a.bin", &payload)]);
        let mut bytes = fs::read(&zp).unwrap();
        let mid = 30 + "top/a.bin".len() + 1000; // inside the entry body
        bytes[mid] ^= 0xff;
        fs::write(&zp, &bytes).unwrap();
        let fin = t.path().join("v").join("1");
        let err = extract_atomic(&zp, &fin, "top").unwrap_err();
        assert!(matches!(err, Error::Io { .. } | Error::Install(_)), "{err}");
        assert!(!fin.exists());
        assert_eq!(tree(&t.path().join("v")), Vec::<String>::new());
    }

    #[test]
    fn publishing_over_an_existing_version_fails_without_touching_it() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, &[("top/new.txt", b"new")]);
        let fin = t.path().join("versions").join("node").join("1.0.0");
        fs::create_dir_all(&fin).unwrap();
        fs::write(fin.join("old.txt"), b"old").unwrap();

        let err = extract_atomic(&zp, &fin, "top").unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
        assert_eq!(fs::read(fin.join("old.txt")).unwrap(), b"old");
        assert!(!fin.join("new.txt").exists());
        // The temp directory is gone too.
        assert_eq!(names_in(fin.parent().unwrap()), vec!["1.0.0"]);
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn a_stale_temp_dir_from_a_crashed_run_is_replaced() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, &[("top/node.exe", b"EXE")]);
        let parent = t.path().join("versions").join("node");
        let stale = parent.join(format!(".tmp-1.0.0-{}", std::process::id()));
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("junk"), b"junk").unwrap();

        let fin = parent.join("1.0.0");
        extract_atomic(&zp, &fin, "top").unwrap();
        assert_eq!(tree(&fin), vec!["node.exe"]);
        assert_eq!(names_in(&parent), vec!["1.0.0"]);
    }

    #[test]
    fn a_version_dir_without_a_parent_is_an_install_error() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, &[("top/x", b"x")]);
        let err = extract_atomic(&zp, Path::new(""), "top").unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
        assert!(err.to_string().contains("no parent"), "{err}");
    }

    #[test]
    fn an_uncreatable_parent_is_an_io_error() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, &[("top/x", b"x")]);
        let blocker = t.path().join("blocker");
        fs::write(&blocker, b"i am a file").unwrap();
        let err = extract_atomic(&zp, &blocker.join("node").join("1"), "top").unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn extract_stripped_creates_the_destination_and_reports_the_archive_in_errors() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("named.zip");
        make_zip(&zp, &[("wrong/x", b"x")]);
        let dest = t.path().join("out");
        let err = extract_stripped(&zp, &dest, "top").unwrap_err();
        assert!(err.to_string().contains("named.zip"), "{err}");
        // Unlike extract_atomic, extract_stripped leaves the (empty) destination it created.
        assert!(dest.is_dir());
    }

    #[test]
    fn extract_stripped_merges_into_an_existing_directory() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        make_zip(&zp, &[("top/new.txt", b"new")]);
        let dest = t.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("keep.txt"), b"keep").unwrap();
        extract_stripped(&zp, &dest, "top").unwrap();
        assert_eq!(tree(&dest), vec!["keep.txt", "new.txt"]);
    }

    #[test]
    fn windows_device_names_are_refused() {
        for bad in [
            "top/CON",
            "top/nul.txt",
            "top/COM1",
            "top/sub/AUX.log",
            "top/Prn",
            "top/lpt9.tar.gz",
            "CON/x",
            "top/CON /x",
            r"top\com5\x",
            "top/CONIN$",
        ] {
            assert_eq!(safe_relative(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn trailing_dots_and_spaces_are_refused() {
        for bad in ["top/a.", "top/a ", "top/dir./x", "top/dir /x", "top/..."] {
            assert_eq!(safe_relative(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn names_that_merely_resemble_device_names_are_fine() {
        for ok in [
            "top/console.js",
            "top/com10",
            "top/COM0",
            "top/lpt",
            "top/nul_x",
            "top/auxiliary/a.txt",
            "top/.con",
            "top/a.con",
        ] {
            assert!(safe_relative(ok).is_some(), "{ok:?}");
        }
    }

    #[test]
    fn an_archive_with_a_device_name_fails_and_leaves_nothing() {
        let (t, fin, r) = extract_entries(&[("top/ok.txt", b"ok"), ("top/NUL.txt", b"x")]);
        let err = r.unwrap_err().to_string();
        assert!(err.contains("unsafe path"), "{err}");
        assert!(!fin.exists());
        assert_eq!(
            fs::read_dir(t.path().join("versions/node"))
                .unwrap()
                .count(),
            0
        );
    }
}
