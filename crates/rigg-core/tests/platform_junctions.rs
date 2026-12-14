//! Junction behaviour through the public `rigg_core::platform` API.
//!
//! Everything happens inside temp directories. A test never removes a junction's target and
//! always removes junctions with `remove_junction` before the temp dir is dropped.

#![cfg(windows)]

use rigg_core::platform::{create_junction, read_junction_target, remove_junction};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p.to_path_buf(),
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        strip_verbatim(&std::path::absolute(p).unwrap())
            .to_string_lossy()
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// Sorted names of the entries directly inside `dir`.
fn entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn dir_with_file(root: &Path, name: &str, content: &str) -> PathBuf {
    let d = root.join(name);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("who.txt"), content).unwrap();
    d
}

#[test]
fn create_read_repoint_remove_cycle() {
    let t = TempDir::new().unwrap();
    let a = dir_with_file(t.path(), "a", "a");
    let b = dir_with_file(t.path(), "b", "b");
    let link = t.path().join("link");

    create_junction(&link, &a).unwrap();
    assert!(link.is_dir());
    assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "a");
    assert!(same_dir(&read_junction_target(&link).unwrap(), &a));

    create_junction(&link, &b).unwrap();
    assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "b");
    assert!(same_dir(&read_junction_target(&link).unwrap(), &b));

    // Re-pointing to the same target is fine too.
    create_junction(&link, &b).unwrap();
    assert!(same_dir(&read_junction_target(&link).unwrap(), &b));

    remove_junction(&link).unwrap();
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(fs::read_to_string(a.join("who.txt")).unwrap(), "a");
    assert_eq!(fs::read_to_string(b.join("who.txt")).unwrap(), "b");
}

#[test]
fn writes_through_a_junction_land_in_the_target() {
    let t = TempDir::new().unwrap();
    let a = dir_with_file(t.path(), "a", "a");
    let link = t.path().join("link");
    create_junction(&link, &a).unwrap();
    fs::write(link.join("new.txt"), "via link").unwrap();
    assert_eq!(fs::read_to_string(a.join("new.txt")).unwrap(), "via link");
    remove_junction(&link).unwrap();
    assert!(
        a.join("new.txt").exists(),
        "target content survives link removal"
    );
}

#[test]
fn removing_a_junction_never_deletes_the_targets_contents() {
    let t = TempDir::new().unwrap();
    let target = t.path().join("target");
    fs::create_dir_all(target.join("sub").join("deeper")).unwrap();
    fs::write(target.join("sub").join("deeper").join("f.txt"), "keep").unwrap();
    fs::write(target.join("top.txt"), "keep").unwrap();
    let link = t.path().join("link");
    create_junction(&link, &target).unwrap();
    remove_junction(&link).unwrap();
    assert_eq!(fs::read_to_string(target.join("top.txt")).unwrap(), "keep");
    assert_eq!(
        fs::read_to_string(target.join("sub").join("deeper").join("f.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn refuses_to_touch_regular_directories_and_files() {
    let t = TempDir::new().unwrap();
    let real = dir_with_file(t.path(), "real", "x");
    let file = t.path().join("plain.txt");
    fs::write(&file, "plain").unwrap();

    for path in [&real, &file] {
        assert!(read_junction_target(path).is_err(), "{path:?}");
        assert!(remove_junction(path).is_err(), "{path:?}");
        assert!(create_junction(path, t.path()).is_err(), "{path:?}");
    }
    assert_eq!(fs::read_to_string(real.join("who.txt")).unwrap(), "x");
    assert_eq!(fs::read_to_string(&file).unwrap(), "plain");
    assert!(real.is_dir() && file.is_file());
}

#[test]
fn refuses_an_empty_regular_directory_too() {
    let t = TempDir::new().unwrap();
    let empty = t.path().join("empty");
    fs::create_dir(&empty).unwrap();
    assert!(create_junction(&empty, t.path()).is_err());
    assert!(remove_junction(&empty).is_err());
    assert!(
        empty.is_dir(),
        "an empty real directory must not be replaced"
    );
    assert!(read_junction_target(&empty).is_err());
}

#[test]
fn junction_to_a_missing_target_can_be_created_read_repointed_and_removed() {
    let t = TempDir::new().unwrap();
    let missing = t.path().join("not-there");
    let good = dir_with_file(t.path(), "good", "g");
    let link = t.path().join("link");

    create_junction(&link, &missing).unwrap();
    assert!(same_dir(&read_junction_target(&link).unwrap(), &missing));
    assert!(!link.exists(), "a dangling junction does not resolve");
    assert!(
        fs::symlink_metadata(&link).is_ok(),
        "but the link itself exists"
    );

    // Re-point away from the dangling target.
    create_junction(&link, &good).unwrap();
    assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "g");

    // And back to a dangling one, then remove.
    create_junction(&link, &missing).unwrap();
    remove_junction(&link).unwrap();
    assert!(fs::symlink_metadata(&link).is_err());
    assert!(good.join("who.txt").exists());
}

#[test]
fn missing_parent_directory_is_an_error_and_creates_nothing() {
    let t = TempDir::new().unwrap();
    let link = t.path().join("no").join("such").join("parent").join("link");
    assert!(create_junction(&link, t.path()).is_err());
    assert!(!t.path().join("no").exists());
}

#[test]
fn unicode_and_space_paths() {
    let t = TempDir::new().unwrap();
    let target = dir_with_file(
        t.path(),
        "J\u{e9}r\u{f4}me \u{65e5}\u{672c}\u{8a9e} \u{1f600}",
        "u",
    );
    let link = t.path().join("Link With \u{dc}mlaut");
    create_junction(&link, &target).unwrap();
    assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "u");
    assert!(same_dir(&read_junction_target(&link).unwrap(), &target));
    remove_junction(&link).unwrap();
}

#[test]
fn target_spellings_are_normalized() {
    let t = TempDir::new().unwrap();
    let target = dir_with_file(t.path(), "target", "t");
    let abs = std::path::absolute(&target).unwrap();
    let link = t.path().join("link");

    // Trailing separator, forward slashes, upper case and `\\?\` prefix all work.
    let spellings: Vec<PathBuf> = vec![
        PathBuf::from(format!(r"{}\", abs.display())),
        PathBuf::from(abs.to_string_lossy().replace('\\', "/")),
        PathBuf::from(abs.to_string_lossy().to_uppercase()),
        PathBuf::from(format!(r"\\?\{}", abs.display())),
        abs.join(".").join("..").join("target"),
    ];
    for s in spellings {
        create_junction(&link, &s).unwrap();
        assert_eq!(
            fs::read_to_string(link.join("who.txt")).unwrap(),
            "t",
            "{s:?}"
        );
        let got = read_junction_target(&link).unwrap();
        assert!(
            !got.to_string_lossy().starts_with(r"\\?\"),
            "the stored target has no verbatim prefix: {got:?}"
        );
        assert!(same_dir(&got, &target), "{s:?} -> {got:?}");
    }
    remove_junction(&link).unwrap();
}

#[test]
fn relative_targets_are_made_absolute() {
    let t = TempDir::new().unwrap();
    let link = t.path().join("link");
    let rel = Path::new("rigg-test-relative-target-that-does-not-exist");
    create_junction(&link, rel).unwrap();
    let got = read_junction_target(&link).unwrap();
    assert!(got.is_absolute(), "{got:?}");
    assert!(same_dir(&got, &std::path::absolute(rel).unwrap()));
    remove_junction(&link).unwrap();
}

#[test]
fn long_but_valid_target_round_trips_and_oversized_target_is_rejected_cleanly() {
    let t = TempDir::new().unwrap();
    let link = t.path().join("link");

    // ~3000 characters fits the 16 KiB reparse buffer.
    let ok = PathBuf::from(format!(r"C:\{}", r"segment\".repeat(380)));
    assert!(ok.as_os_str().len() > 2900);
    create_junction(&link, &ok).unwrap();
    assert_eq!(
        strip_verbatim(&read_junction_target(&link).unwrap())
            .to_string_lossy()
            .to_lowercase(),
        ok.to_string_lossy().to_lowercase()
    );
    remove_junction(&link).unwrap();

    // Far too long: an error, and no half-created directory.
    let too_long = PathBuf::from(format!(r"C:\{}", r"segment\".repeat(1200)));
    assert!(create_junction(&link, &too_long).is_err());
    assert!(fs::symlink_metadata(&link).is_err());
}

#[test]
fn a_failed_repoint_leaves_the_old_junction_intact() {
    // Re-pointing is atomic (temp junction + swap): when the new target is invalid the old
    // junction keeps working, and no temp entries are left next to it.
    let t = TempDir::new().unwrap();
    let a = dir_with_file(t.path(), "a", "a");
    let link = t.path().join("link");
    create_junction(&link, &a).unwrap();
    let too_long = PathBuf::from(format!(r"C:\{}", r"segment\".repeat(1200)));
    assert!(create_junction(&link, &too_long).is_err());
    assert!(a.join("who.txt").exists(), "old target untouched");
    assert!(same_dir(&read_junction_target(&link).unwrap(), &a));
    assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "a");
    assert_eq!(entries(t.path()), ["a", "link"]);
    remove_junction(&link).unwrap();
}

#[test]
fn repointing_swaps_without_leaving_temp_entries() {
    let t = TempDir::new().unwrap();
    let a = dir_with_file(t.path(), "a", "a");
    let b = dir_with_file(t.path(), "b", "b");
    let link = t.path().join("link");
    create_junction(&link, &a).unwrap();
    assert_eq!(entries(t.path()), ["a", "b", "link"]);
    create_junction(&link, &b).unwrap();
    assert_eq!(fs::read_to_string(link.join("who.txt")).unwrap(), "b");
    assert_eq!(entries(t.path()), ["a", "b", "link"]);
    assert!(a.join("who.txt").exists(), "old target untouched");
    remove_junction(&link).unwrap();
}

#[test]
fn a_failed_first_create_leaves_nothing_behind() {
    let t = TempDir::new().unwrap();
    let link = t.path().join("link");
    let too_long = PathBuf::from(format!(r"C:\{}", r"segment\".repeat(1200)));
    assert!(create_junction(&link, &too_long).is_err());
    assert!(entries(t.path()).is_empty());
}

#[test]
fn a_regular_directory_is_refused_and_no_temp_entry_is_left() {
    let t = TempDir::new().unwrap();
    let real = dir_with_file(t.path(), "real", "x");
    assert!(create_junction(&real, t.path()).is_err());
    assert_eq!(entries(t.path()), ["real"]);
    assert!(real.join("who.txt").exists());
}

#[test]
fn chained_junctions_remove_only_the_outer_link() {
    let t = TempDir::new().unwrap();
    let real = dir_with_file(t.path(), "real", "r");
    let inner = t.path().join("inner");
    let outer = t.path().join("outer");
    create_junction(&inner, &real).unwrap();
    create_junction(&outer, &inner).unwrap();
    assert_eq!(fs::read_to_string(outer.join("who.txt")).unwrap(), "r");
    assert!(same_dir(&read_junction_target(&outer).unwrap(), &inner));
    remove_junction(&outer).unwrap();
    assert!(fs::symlink_metadata(&inner).is_ok(), "inner link survives");
    assert_eq!(fs::read_to_string(inner.join("who.txt")).unwrap(), "r");
    remove_junction(&inner).unwrap();
    assert!(real.join("who.txt").exists());
}

#[test]
fn removing_twice_fails_the_second_time() {
    let t = TempDir::new().unwrap();
    let a = dir_with_file(t.path(), "a", "a");
    let link = t.path().join("link");
    create_junction(&link, &a).unwrap();
    remove_junction(&link).unwrap();
    assert!(remove_junction(&link).is_err());
    assert!(read_junction_target(&link).is_err());
}

#[test]
fn junction_to_a_file_target_is_stored_but_does_not_resolve() {
    // Windows does not validate the target of a mount point.
    let t = TempDir::new().unwrap();
    let file = t.path().join("a-file.txt");
    fs::write(&file, "x").unwrap();
    let link = t.path().join("link");
    create_junction(&link, &file).unwrap();
    assert!(same_dir(&read_junction_target(&link).unwrap(), &file));
    remove_junction(&link).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "x");
}
