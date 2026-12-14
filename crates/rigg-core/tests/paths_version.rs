//! A version string may come from a project file or the command line, so it must never be
//! able to leave `versions\<tool>` when it becomes a path component.

use proptest::prelude::*;
use rigg_core::{Error, Tool, paths};
use std::path::{Path, PathBuf};

const ESCAPES: &[&str] = &[
    "..",
    ".",
    "...",
    "../x",
    "..\\x",
    "..\\..\\x",
    "../../x",
    "x/..",
    "a/b",
    "a\\b",
    "C:\\x",
    "C:x",
    "c:/x",
    "\\\\server\\share\\x",
    "//server/share/x",
    "\\x",
    "/x",
    "1.2.3\\..\\..",
    "1.2.3:stream",
    "",
    " ",
    " 1.2.3",
    "1.2.3 ",
    "1.2.3\n",
    "1.2.3\0",
    "1.2.",
    ".hidden",
    "-rf",
    "lts/*",
    ">=20",
    "\u{ff0e}\u{ff0e}",
    // Windows device names are not folders
    "nul",
    "CON",
    "com1",
    "Lpt9",
    "aux.5",
];

#[test]
fn escaping_names_are_rejected() {
    let home = Path::new("H");
    for bad in ESCAPES {
        assert!(!paths::is_safe_version_name(bad), "{bad:?} must be unsafe");
        let err = paths::version_dir_in(home, Tool::Node, bad).unwrap_err();
        assert!(matches!(err, Error::InvalidVersion(_)), "{bad:?}: {err}");
    }
}

#[test]
fn the_error_names_the_offending_value() {
    let err = paths::version_dir_in(Path::new("H"), Tool::Node, "..\\..\\x").unwrap_err();
    let msg = err.to_string();
    // quoted (escaped) so odd characters in the value are visible
    assert!(
        msg.contains(&format!("{:?}", "..\\..\\x")) && msg.contains("not a valid version"),
        "{msg}"
    );
}

#[test]
fn concrete_versions_are_accepted() {
    let home = Path::new("H");
    for good in [
        "22.12.0",
        "24.24.0",
        "0.0.1",
        "22.0.0-rc.1",
        "1.0.0+build.5",
        "22",
        "v22.1.0",
    ] {
        assert!(paths::is_safe_version_name(good), "{good:?}");
        assert_eq!(
            paths::version_dir_in(home, Tool::Node, good).unwrap(),
            home.join("versions").join("node").join(good)
        );
    }
}

#[test]
fn npm_maps_to_the_node_folder_and_checks_the_name_too() {
    let home = Path::new("H");
    assert_eq!(
        paths::version_dir_in(home, Tool::Npm, "22.1.0").unwrap(),
        home.join("versions").join("node").join("22.1.0")
    );
    assert!(paths::version_dir_in(home, Tool::Npx, "..").is_err());
}

#[test]
fn tool_exe_and_launch_command_refuse_an_escaping_version() {
    // These read the rigg home; the error comes before any file is looked at.
    assert!(paths::tool_exe(Tool::Node, "..\\..\\x").is_err());
    assert!(paths::launch_command(Tool::Node, "C:\\x").is_err());
    assert!(paths::tool_bin_dir(Tool::Node, "../x").is_err());
    assert!(paths::version_dir(Tool::Node, "..").is_err());
}

fn assert_under(home: &Path, tool: Tool, p: &Path) {
    let base: PathBuf = home.join("versions").join(tool.version_tool().id());
    assert!(
        p.starts_with(&base),
        "{} escaped {}",
        p.display(),
        base.display()
    );
    // exactly one component below the tool folder, and it is a normal one
    let rel = p.strip_prefix(&base).unwrap();
    let comps: Vec<_> = rel.components().collect();
    assert_eq!(comps.len(), 1, "{}", p.display());
    assert!(
        matches!(comps[0], std::path::Component::Normal(_)),
        "{}",
        p.display()
    );
}

proptest! {
    #[test]
    fn any_string_stays_under_the_versions_folder(s in any::<String>()) {
        let home = Path::new("H");
        if let Ok(p) = paths::version_dir_in(home, Tool::Node, &s) {
            assert_under(home, Tool::Node, &p);
        }
    }

    #[test]
    fn path_like_strings_stay_under_the_versions_folder(
        s in "[a-zA-Z0-9.:/\\\\ *+-]{0,24}"
    ) {
        let home = Path::new("H");
        for tool in [Tool::Node, Tool::Npm, Tool::Bun] {
            if let Ok(p) = paths::version_dir_in(home, tool, &s) {
                assert_under(home, tool, &p);
            }
        }
    }

    #[test]
    fn real_versions_are_always_accepted(
        a in 0u32..1000, b in 0u32..1000, c in 0u32..1000
    ) {
        let v = format!("{a}.{b}.{c}");
        prop_assert!(paths::is_safe_version_name(&v));
    }
}
