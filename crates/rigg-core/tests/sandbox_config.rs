//! "Turning it on" in docs/api/sandbox.md.

use proptest::prelude::*;
use rigg_core::config::developer_enabled;
use std::fs;

fn with(text: &str) -> rigg_core::Result<bool> {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("config.toml");
    fs::write(&file, text).unwrap();
    developer_enabled(&file)
}

#[test]
fn missing_false_and_true() {
    let t = tempfile::tempdir().unwrap();
    assert!(!developer_enabled(&t.path().join("config.toml")).unwrap());
    assert!(!with("").unwrap());
    assert!(!with("[defaults]\nnode = \"22\"\n").unwrap());
    assert!(!with("[developer]\n").unwrap());
    assert!(!with("[developer]\nenabled = false\n").unwrap());
    assert!(with("[developer]\nenabled = true\n").unwrap());
}

#[test]
fn a_wrong_type_is_an_error() {
    for bad in [
        "[developer]\nenabled = \"true\"\n",
        "[developer]\nenabled = 1\n",
        "developer = true\n",
    ] {
        let e = with(bad).unwrap_err();
        assert!(e.to_string().contains("developer"), "{bad}: {e}");
    }
}

#[test]
fn an_unreadable_config_is_an_error() {
    assert!(with("[developer\n").is_err());
    let t = tempfile::tempdir().unwrap();
    // A folder where the file should be cannot be read.
    let file = t.path().join("config.toml");
    fs::create_dir(&file).unwrap();
    assert!(developer_enabled(&file).is_err());
}

proptest! {
    #[test]
    fn any_text_is_read_without_panicking(s in "\\PC{0,80}") {
        let _ = with(&s);
    }
}
