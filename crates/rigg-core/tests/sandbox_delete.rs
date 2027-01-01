//! "Deleting" in docs/api/sandbox.md.
#![cfg(windows)]

use proptest::prelude::*;
use rigg_core::platform;
use rigg_core::sandbox::{MARKER, check_target, guarded_delete};
use std::fs;
use std::path::{Path, PathBuf};

struct Rig {
    t: tempfile::TempDir,
    root: PathBuf,
}

/// `<temp>\sandbox` with the marker, and a canary next to it.
fn rig() -> Rig {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("sandbox");
    fs::create_dir_all(root.join("home")).unwrap();
    fs::write(root.join(MARKER), "").unwrap();
    fs::write(t.path().join("canary.txt"), "keep").unwrap();
    Rig { t, root }
}

impl Rig {
    fn canary(&self) -> bool {
        self.t.path().join("canary.txt").is_file()
    }
}

#[test]
fn deletes_a_file_a_folder_and_the_root_itself() {
    let r = rig();
    let dir = r.root.join("home").join("a");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("f"), "x").unwrap();
    let ro = dir.join("ro");
    fs::write(&ro, "x").unwrap();
    let mut perm = fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&ro, perm).unwrap();
    guarded_delete(&r.root, &dir).unwrap();
    assert!(!dir.exists());
    guarded_delete(&r.root, &r.root.join("gone").join("deeper")).unwrap();
    guarded_delete(&r.root, &r.root).unwrap();
    assert!(!r.root.exists());
    assert!(r.canary());
}

#[test]
fn refuses_without_the_marker() {
    let r = rig();
    fs::remove_file(r.root.join(MARKER)).unwrap();
    let e = guarded_delete(&r.root, &r.root.join("home")).unwrap_err();
    assert!(e.to_string().contains(MARKER), "{e}");
    assert!(r.root.join("home").is_dir());
    // A folder named like the marker is not a marker.
    fs::create_dir(r.root.join(MARKER)).unwrap();
    assert!(guarded_delete(&r.root, &r.root.join("home")).is_err());
}

#[test]
fn refuses_a_relative_root_or_target() {
    let r = rig();
    assert!(guarded_delete(Path::new("sandbox"), Path::new("sandbox")).is_err());
    assert!(guarded_delete(&r.root, Path::new("home")).is_err());
    assert!(guarded_delete(&r.root, Path::new("")).is_err());
}

#[test]
fn refuses_targets_outside_after_resolving_dots() {
    let r = rig();
    let sibling = r.t.path().join("sandbox-other");
    fs::create_dir(&sibling).unwrap();
    for target in [
        r.t.path().to_path_buf(),
        r.t.path().join("canary.txt"),
        sibling.clone(),
        r.root.join(".."),
        r.root.join("..").join("canary.txt"),
        r.root.join("home").join("..").join("..").join("canary.txt"),
        PathBuf::from(format!(r"{}\..\canary.txt", r.root.display())),
        PathBuf::from(format!(r"{}\.. \canary.txt", r.root.display())),
        PathBuf::from(format!(r"{}\home\...\x", r.root.display())),
    ] {
        assert!(guarded_delete(&r.root, &target).is_err(), "{target:?}");
    }
    assert!(r.canary() && sibling.is_dir() && r.root.join("home").is_dir());
}

#[test]
fn accepts_other_spellings_of_a_path_inside() {
    let r = rig();
    let upper = PathBuf::from(r.root.to_string_lossy().to_uppercase()).join("home");
    let verbatim = PathBuf::from(format!(r"\\?\{}\home", r.root.display()));
    for t in [upper, verbatim, r.root.join("x").join("..").join("home")] {
        assert!(check_target(&r.root, &t).is_ok(), "{t:?}");
    }
}

#[cfg(windows)]
#[test]
fn a_junction_is_removed_itself_and_never_followed() {
    let r = rig();
    let outside = r.t.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "x").unwrap();
    let link = r.root.join("home").join("link");
    platform::create_junction(&link, &outside).unwrap();

    // Going through the link leads out: refused.
    let e = guarded_delete(&r.root, &link.join("keep.txt")).unwrap_err();
    assert!(e.to_string().contains("outside"), "{e}");
    assert!(outside.join("keep.txt").is_file());

    // Deleting the link, or a folder holding it, leaves the target alone.
    guarded_delete(&r.root, &link).unwrap();
    assert!(fs::symlink_metadata(&link).is_err());
    platform::create_junction(&link, &outside).unwrap();
    guarded_delete(&r.root, &r.root).unwrap();
    assert!(!r.root.exists());
    assert!(outside.join("keep.txt").is_file());
}

#[cfg(windows)]
#[test]
fn a_root_that_is_a_link_is_refused() {
    let r = rig();
    let link = r.t.path().join("linked-sandbox");
    platform::create_junction(&link, &r.root).unwrap();
    assert!(guarded_delete(&link, &link.join("home")).is_err());
    assert!(r.root.join("home").is_dir());
}

fn part() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("..".to_string()),
        Just(".".to_string()),
        Just("".to_string()),
        Just("sandbox".to_string()),
        Just("canary.txt".to_string()),
        "[a-z]{1,4}",
        Just(".. ".to_string()),
        Just("...".to_string()),
        Just("C:".to_string()),
    ]
}

proptest! {
    #[test]
    fn no_target_outside_the_root_is_ever_accepted(
        parts in prop::collection::vec(part(), 0..10),
        slash in any::<bool>(),
    ) {
        let root = PathBuf::from(r"C:\rigg\dev\sandbox");
        let sep = if slash { "/" } else { "\\" };
        let target = format!("{}{sep}{}", root.display(), parts.join(sep));
        // An independent model: walk from the root, one name at a time.
        let mut walk = vec!["C:", "rigg", "dev", "sandbox"];
        for p in &parts {
            match p.as_str() {
                "" | "." => {}
                ".." => { walk.pop(); }
                name => walk.push(name),
            }
        }
        let inside = walk.starts_with(&["C:", "rigg", "dev", "sandbox"]);
        if let Ok(accepted) = check_target(&root, Path::new(&target)) {
            prop_assert!(inside, "{target}");
            prop_assert!(accepted.starts_with(&root), "{accepted:?}");
        }
    }

    #[test]
    fn arbitrary_absolute_paths_are_only_accepted_under_the_root(s in "\\PC{0,40}") {
        let root = PathBuf::from(r"C:\rigg\dev\sandbox");
        for t in [s.clone(), format!(r"C:\{s}"), format!(r"C:\rigg\dev\{s}"), format!(r"\\?\C:\{s}")] {
            if let Ok(accepted) = check_target(&root, Path::new(&t)) {
                let lower = accepted.to_string_lossy().to_lowercase();
                prop_assert!(lower == r"c:\rigg\dev\sandbox" || lower.starts_with("c:\\rigg\\dev\\sandbox\\"), "{t} -> {lower}");
                prop_assert!(!lower.contains(r"\..\") && !lower.ends_with(r"\.."));
            }
        }
    }
}
