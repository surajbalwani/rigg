//! "Isolation" in docs/api/sandbox.md: the allowlist, the sandbox variables and the PATH.
#![cfg(windows)]

use proptest::prelude::*;
use rigg_core::sandbox::{Machine, Sandbox, expand};
use std::collections::BTreeMap;
use std::ffi::OsString;

fn vars(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    list.iter().map(|(k, v)| (k.into(), v.into())).collect()
}

fn as_map(env: Vec<(String, OsString)>) -> BTreeMap<String, String> {
    let n = env.len();
    let map: BTreeMap<String, String> = env
        .into_iter()
        .map(|(k, v)| (k.to_uppercase(), v.to_string_lossy().into_owned()))
        .collect();
    assert_eq!(map.len(), n, "a name appears twice");
    map
}

const REAL: &str = r"C:\Users\realperson";

fn parent() -> Vec<(OsString, OsString)> {
    vars(&[
        ("SystemRoot", r"C:\Windows"),
        ("windir", r"C:\Windows"),
        ("SystemDrive", "C:"),
        ("ComSpec", r"C:\Windows\System32\cmd.exe"),
        ("PATHEXT", ".EXE;.CMD"),
        ("OS", "Windows_NT"),
        ("NUMBER_OF_PROCESSORS", "8"),
        ("PROCESSOR_ARCHITECTURE", "AMD64"),
        ("computername", "PC"),
        ("USERNAME", "me"),
        ("WebView2_Something", "1"),
        ("TAURI_ENV_DEBUG", "true"),
        ("RUST_LOG", "info"),
        ("Path", r"C:\Users\realperson\AppData\Roaming\npm"),
        ("USERPROFILE", REAL),
        ("HOME", REAL),
        ("HOMEPATH", r"\Users\realperson"),
        ("APPDATA", r"C:\Users\realperson\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\realperson\AppData\Local"),
        ("TEMP", r"C:\Users\realperson\AppData\Local\Temp"),
        ("TMP", r"C:\Users\realperson\AppData\Local\Temp"),
        ("ProgramFiles", r"C:\Program Files"),
        ("ProgramData", r"C:\ProgramData"),
        ("ProgramW6432", r"C:\Program Files"),
        ("RIGG_HOME", r"C:\Users\realperson\rigg"),
        ("NVM_HOME", r"C:\Users\realperson\nvm"),
        ("npm_config_prefix", r"C:\Users\realperson\npm"),
        ("RUSTUP_HOME", r"C:\Users\realperson\.rustup"),
        ("CARGO_HOME", r"C:\Users\realperson\.cargo"),
        ("PSModulePath", r"C:\Users\realperson\Modules"),
    ])
}

#[test]
fn only_the_allowlist_survives_and_no_real_user_folder() {
    let t = tempfile::tempdir().unwrap();
    let sb = Sandbox::new(t.path().join("dev"));
    let env = as_map(sb.environment(&Machine::default(), parent()));
    for kept in [
        "SYSTEMROOT",
        "WINDIR",
        "SYSTEMDRIVE",
        "COMSPEC",
        "PATHEXT",
        "OS",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "COMPUTERNAME",
        "USERNAME",
        "WEBVIEW2_SOMETHING",
        "TAURI_ENV_DEBUG",
        "RUST_LOG",
    ] {
        assert!(env.contains_key(kept), "{kept} is allowed");
    }
    for gone in [
        "HOMEPATH",
        "PROGRAMDATA",
        "PROGRAMW6432",
        "NVM_HOME",
        "NPM_CONFIG_PREFIX",
        "RUSTUP_HOME",
        "CARGO_HOME",
        "PSMODULEPATH",
        "NPM_CONFIG_OFFLINE",
    ] {
        assert!(!env.contains_key(gone), "{gone} must not survive");
    }
    for (k, v) in &env {
        assert!(!v.to_lowercase().contains("realperson"), "{k}={v}");
    }
    let root = sb.root().display().to_string();
    for (k, v) in [
        ("RIGG_HOME", "home"),
        ("USERPROFILE", "user"),
        ("HOME", "user"),
        ("APPDATA", r"user\AppData\Roaming"),
        ("LOCALAPPDATA", r"user\AppData\Local"),
        ("PROGRAMFILES", "Program Files"),
        ("PROGRAMFILES(X86)", "Program Files (x86)"),
    ] {
        assert_eq!(env[k], format!(r"{root}\{v}"), "{k}");
    }
    let temp = sb.dev_dir().join("temp").display().to_string();
    assert_eq!(env["TEMP"], temp);
    assert_eq!(env["TMP"], temp);
    assert_eq!(
        env["NPM_CONFIG_CACHE"],
        sb.cache_dir().join("npm").display().to_string()
    );
    assert_eq!(env["PATH"], r"C:\Windows\System32;C:\Windows");
}

#[test]
fn path_is_machine_then_user_then_windows_expanded_and_extras_cannot_override() {
    let t = tempfile::tempdir().unwrap();
    let sb = Sandbox::new(t.path().join("dev"));
    let mut m = Machine {
        machine_path: r"C:\m\one;;%NVM_SYMLINK%".into(),
        user_path: r"%NVM_HOME%;%appdata%\npm".into(),
        ..Machine::default()
    };
    m.env.insert("NVM_HOME".into(), r"C:\n\home".into());
    m.env.insert("NVM_SYMLINK".into(), r"C:\n\link".into());
    m.env.insert("RIGG_HOME".into(), r"C:\evil".into());
    m.failures.offline = true;
    let env = as_map(sb.environment(&m, vars(&[("SystemRoot", r"C:\Windows")])));
    assert_eq!(
        env["PATH"],
        format!(
            r"C:\m\one;C:\n\link;C:\n\home;{}\user\AppData\Roaming\npm;C:\Windows\System32;C:\Windows",
            sb.root().display()
        )
    );
    assert_eq!(env["NVM_HOME"], r"C:\n\home");
    assert!(env["RIGG_HOME"].ends_with(r"sandbox\home"));
    assert_eq!(env["NPM_CONFIG_OFFLINE"], "true");
}

#[test]
fn a_webview_folder_override_points_away_from_the_real_one() {
    let t = tempfile::tempdir().unwrap();
    let sb = Sandbox::new(t.path().join("dev"));
    let env = as_map(sb.environment(
        &Machine::default(),
        vars(&[("WEBVIEW2_USER_DATA_FOLDER", r"C:\Users\realperson\wv")]),
    ));
    assert_eq!(
        env["WEBVIEW2_USER_DATA_FOLDER"],
        sb.webview_dir().display().to_string()
    );
    assert!(!sb.webview_dir().starts_with(sb.root()));
}

#[test]
fn expand_works_like_windows() {
    let look = |n: &str| (n.eq_ignore_ascii_case("a")).then(|| "1".to_string());
    for (from, to) in [
        ("%A%", "1"),
        (r"x\%a%\y", r"x\1\y"),
        ("%B%", "%B%"),
        ("%B%A%", "%B1"),
        ("100%", "100%"),
        ("%%", "%%"),
        ("", ""),
    ] {
        assert_eq!(expand(from, &look), to, "{from}");
    }
}

proptest! {
    #[test]
    fn expand_never_panics_and_keeps_text_without_variables(s in "\\PC{0,60}") {
        let _ = expand(&s, &|_| Some("v".into()));
        prop_assert_eq!(expand(&s, &|_| None), s);
    }
}
