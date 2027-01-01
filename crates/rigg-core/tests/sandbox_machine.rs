//! `machine.json` and opening the sandbox folder (docs/api/sandbox.md).
#![cfg(windows)]

use proptest::prelude::*;
use rigg_core::sandbox::{Failures, MARKER, Machine, PretendProduct, PretendRecord, Sandbox};
use std::collections::BTreeMap;
use std::fs;

fn open() -> (tempfile::TempDir, Sandbox) {
    let t = tempfile::tempdir().unwrap();
    let sb = Sandbox::open(t.path().join("dev")).unwrap();
    (t, sb)
}

#[test]
fn a_new_sandbox_has_the_layout_and_an_empty_machine() {
    let (_t, sb) = open();
    let root = sb.root().to_path_buf();
    assert!(root.join(MARKER).is_file());
    for d in [
        "home",
        r"user\AppData\Roaming",
        r"user\AppData\Local",
        "Program Files",
        "tmp",
    ] {
        assert!(root.join(d).is_dir(), "{d}");
    }
    assert!(sb.cache_dir().is_dir());
    assert_eq!(sb.load().unwrap(), Machine::default());
}

#[test]
fn opening_again_keeps_what_is_there() {
    let (_t, sb) = open();
    sb.update(|m| m.user_path = "x".into()).unwrap();
    let again = Sandbox::open(sb.dev_dir().to_path_buf()).unwrap();
    assert_eq!(again.load().unwrap().user_path, "x");
}

#[test]
fn a_folder_with_other_things_in_it_and_no_marker_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("dev").join("sandbox");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("mine.txt"), "x").unwrap();
    let e = Sandbox::open(t.path().join("dev")).unwrap_err();
    assert!(e.to_string().contains(MARKER), "{e}");
    assert!(!root.join(MARKER).exists());
    // An empty one is fine.
    fs::remove_file(root.join("mine.txt")).unwrap();
    Sandbox::open(t.path().join("dev")).unwrap();
}

#[test]
fn a_relative_or_blocked_location_is_refused() {
    assert!(Sandbox::open("dev".into()).is_err());
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("dev"), "a file").unwrap();
    assert!(Sandbox::open(t.path().join("dev")).is_err());
    fs::create_dir(t.path().join("dev2")).unwrap();
    fs::write(t.path().join("dev2").join("sandbox"), "a file").unwrap();
    assert!(Sandbox::open(t.path().join("dev2")).is_err());
}

#[cfg(windows)]
#[test]
fn a_sandbox_folder_that_is_a_link_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let elsewhere = t.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::create_dir(t.path().join("dev")).unwrap();
    rigg_core::platform::create_junction(&t.path().join("dev").join("sandbox"), &elsewhere)
        .unwrap();
    assert!(Sandbox::open(t.path().join("dev")).is_err());
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn an_unreadable_machine_is_an_error_and_not_an_empty_one() {
    let (_t, sb) = open();
    let file = sb.root().join("machine.json");
    for bad in ["", "{", "{}", "[]", "null"] {
        fs::write(&file, bad).unwrap();
        let e = sb.load().unwrap_err();
        assert!(e.to_string().contains("machine.json"), "{e}");
        assert!(sb.update(|_| {}).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), bad, "left as it was");
        assert!(Sandbox::open(sb.dev_dir().to_path_buf()).is_err(), "{bad}");
    }
    fs::remove_file(&file).unwrap();
    assert!(sb.load().is_err());
    assert!(Sandbox::open(sb.dev_dir().to_path_buf()).is_err());
}

#[test]
fn writing_is_atomic() {
    let (_t, sb) = open();
    let file = sb.root().join("machine.json");
    sb.update(|m| m.user_path = "one".into()).unwrap();
    let before = fs::read_to_string(&file).unwrap();
    // The temporary file cannot be written: the old content stays whole.
    let tmp = sb.root().join("machine.json.tmp");
    fs::create_dir(&tmp).unwrap();
    assert!(sb.update(|m| m.user_path = "two".into()).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    fs::remove_dir(&tmp).unwrap();
    sb.update(|m| m.user_path = "two".into()).unwrap();
    assert!(!tmp.exists(), "no temporary file is left");
    assert_eq!(sb.load().unwrap().user_path, "two");
}

prop_compose! {
    fn machine()(
        user_path in "\\PC{0,30}",
        machine_path in "\\PC{0,30}",
        env in prop::collection::btree_map("[A-Z_]{1,8}", "\\PC{0,10}", 0..3),
        product in "\\PC{0,10}",
        dir in "\\PC{0,10}",
        copy in any::<bool>(),
        permission in any::<bool>(),
        offline in any::<bool>(),
    ) -> Machine {
        let env: BTreeMap<String, String> = env;
        Machine {
            user_path,
            machine_path,
            env,
            products: vec![PretendProduct { code: product.clone(), name: product.clone(), version: product.clone(), uninstall: product }],
            records: vec![PretendRecord { dir: dir.clone(), version: dir }],
            failures: Failures { copy, permission, offline },
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn a_machine_round_trips(m in machine()) {
        let (_t, sb) = open();
        let want = m.clone();
        sb.update(|old| *old = m).unwrap();
        prop_assert_eq!(sb.load().unwrap(), want);
    }

    #[test]
    fn reading_arbitrary_bytes_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let (_t, sb) = open();
        fs::write(sb.root().join("machine.json"), bytes).unwrap();
        let _ = sb.load();
    }
}
