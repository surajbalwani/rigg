//! OS-specific functionality. Everything platform dependent lives behind this
//! module so macOS and Linux can be added later.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod unsupported {
    use crate::movein::{InstallRecord, Product};
    use crate::{Error, Result};
    use std::path::Path;

    pub fn add_dir_to_user_path(_dir: &Path) -> Result<bool> {
        Err(Error::Unimplemented(
            "add_dir_to_user_path on this platform",
        ))
    }

    pub fn read_user_path() -> Result<Option<String>> {
        Err(Error::Unimplemented("read_user_path on this platform"))
    }

    pub fn write_user_path(_value: &str) -> Result<()> {
        Err(Error::Unimplemented("write_user_path on this platform"))
    }

    pub fn read_machine_path() -> Result<Option<String>> {
        Err(Error::Unimplemented("read_machine_path on this platform"))
    }

    pub fn create_junction(_link: &Path, _target: &Path) -> Result<()> {
        Err(Error::Unimplemented("create_junction on this platform"))
    }

    pub fn remove_junction(_link: &Path) -> Result<()> {
        Err(Error::Unimplemented("remove_junction on this platform"))
    }

    pub fn read_junction_target(_link: &Path) -> Result<std::path::PathBuf> {
        Err(Error::Unimplemented(
            "read_junction_target on this platform",
        ))
    }

    pub fn broadcast_env_change() -> Result<()> {
        Err(Error::Unimplemented(
            "broadcast_env_change on this platform",
        ))
    }

    /// No list of installed programs to read here, so nothing can be offered for removal.
    pub fn installed_products() -> Result<Vec<Product>> {
        Ok(Vec::new())
    }

    pub fn node_installer_records() -> Result<Vec<InstallRecord>> {
        Ok(Vec::new())
    }

    pub fn nvm_settings() -> crate::movein::roots::NvmSettings {
        Default::default()
    }

    pub fn uninstall_msi(_product_code: &str) -> Result<Option<i32>> {
        Err(Error::Unimplemented("uninstall_msi on this platform"))
    }

    pub fn run_uninstaller(_exe: &Path, _args: &[&str]) -> Result<Option<i32>> {
        Err(Error::Unimplemented("run_uninstaller on this platform"))
    }

    pub fn run_program(_program: &Path, _args: &[&str]) -> Result<Option<i32>> {
        Err(Error::Unimplemented("run_program on this platform"))
    }

    pub fn recycle(_folder: &Path) -> Result<()> {
        Err(Error::Unimplemented("recycle on this platform"))
    }

    pub fn remove_user_variable(_name: &str) -> Result<()> {
        Err(Error::Unimplemented(
            "remove_user_variable on this platform",
        ))
    }

    pub fn open_apps_settings() -> Result<()> {
        Err(Error::Unimplemented("open_apps_settings on this platform"))
    }

    pub fn open_web_page(_url: &'static str) -> Result<()> {
        Err(Error::Unimplemented("open_web_page on this platform"))
    }

    /// Free bytes on the volume holding `dir`: not implemented here yet, so unknown
    /// (`None`), which callers treat as "don't block on disk space".
    pub fn free_space(_dir: &Path) -> Option<u64> {
        None
    }

    /// The closest thing to a Windows reparse point here is a symbolic link. Pass
    /// `symlink_metadata`, so the link itself is seen and never followed.
    pub fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
        meta.file_type().is_symlink()
    }

    /// Not available here: callers fall back to killing the child itself.
    pub struct KillOnCloseJob;

    impl KillOnCloseJob {
        pub fn new() -> Option<KillOnCloseJob> {
            None
        }

        pub fn assign(&self, _child: &std::process::Child) {}
    }
}
#[cfg(not(windows))]
pub use unsupported::*;

/// Normalize one PATH entry for comparison: trimmed, unquoted, `/` as `\`, no trailing
/// separators, lowercase.
fn norm_path_entry(entry: &str) -> String {
    entry
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// True when two PATH entries name the same directory (case-insensitive, ignoring a
/// trailing slash and surrounding quotes).
pub fn path_entries_equal(a: &str, b: &str) -> bool {
    norm_path_entry(a) == norm_path_entry(b)
}

/// True when the `;`-separated `path` contains `dir`.
pub fn path_contains(path: &str, dir: &str) -> bool {
    let want = norm_path_entry(dir);
    !want.is_empty() && path.split(';').any(|e| norm_path_entry(e) == want)
}

/// Put `dir` first in the `;`-separated `path`, removing any other occurrence of it
/// (case-insensitive, trailing-slash-insensitive) and dropping empty entries.
///
/// When `dir` is already the first entry and appears only once, the input is returned
/// unchanged (byte for byte), so repeated runs never rewrite the user's PATH.
pub fn prepend_path_entry(path: &str, dir: &str) -> String {
    // An empty / separator-only dir would become an empty (current directory) PATH entry.
    if dir.trim().trim_end_matches(['\\', '/']).trim().is_empty() {
        return path.to_string();
    }
    let want = norm_path_entry(dir);
    let first_is_dir = path
        .split(';')
        .find(|e| !e.trim().is_empty())
        .is_some_and(|e| norm_path_entry(e) == want);
    let count = path
        .split(';')
        .filter(|e| norm_path_entry(e) == want)
        .count();
    if first_is_dir && count == 1 {
        return path.to_string();
    }
    let mut out = vec![dir.trim_end_matches(['\\', '/']).to_string()];
    out.extend(
        path.split(';')
            .filter(|e| !e.trim().is_empty() && norm_path_entry(e) != want)
            .map(str::to_string),
    );
    out.join(";")
}

/// Remove every entry equal to `dir` from the `;`-separated `path` (same normalization as
/// [`path_entries_equal`]). Other entries keep their spelling and order. When nothing matches
/// (or `dir` is blank) the input is returned unchanged, byte for byte; otherwise empty
/// entries are dropped too.
pub fn remove_path_entry(path: &str, dir: &str) -> String {
    let want = norm_path_entry(dir);
    if want.is_empty() || !path_contains(path, dir) {
        return path.to_string();
    }
    path.split(';')
        .filter(|e| !e.trim().is_empty() && norm_path_entry(e) != want)
        .collect::<Vec<_>>()
        .join(";")
}

/// Every OS must offer what adopt uses: Linux and macOS once failed to compile without these.
#[cfg(test)]
mod every_os_tests {
    use super::*;

    #[test]
    fn free_space_never_claims_an_empty_volume_for_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        // `None` means unknown, which adopt treats as "don't block on space".
        assert_ne!(free_space(dir.path()), Some(0));
    }

    #[test]
    fn a_plain_file_or_folder_is_not_a_reparse_point() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(!is_reparse_point(
            &std::fs::symlink_metadata(&file).unwrap()
        ));
        assert!(!is_reparse_point(
            &std::fs::symlink_metadata(dir.path()).unwrap()
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_counts_as_a_reparse_point() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert!(is_reparse_point(&std::fs::symlink_metadata(&link).unwrap()));
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn prepends_to_empty_and_existing() {
        assert_eq!(prepend_path_entry("", r"C:\r\shims"), r"C:\r\shims");
        assert_eq!(
            prepend_path_entry(r"C:\a;C:\b", r"C:\r\shims"),
            r"C:\r\shims;C:\a;C:\b"
        );
    }

    #[test]
    fn dedupes_case_insensitively_and_ignores_trailing_slash() {
        assert_eq!(
            prepend_path_entry(r"C:\a;c:\R\SHIMS\;C:\b", r"C:\r\shims"),
            r"C:\r\shims;C:\a;C:\b"
        );
        // Quoted and forward-slash variants count as the same directory.
        assert_eq!(
            prepend_path_entry(r#"C:\a;"C:/r/shims""#, r"C:\r\shims"),
            r"C:\r\shims;C:\a"
        );
    }

    #[test]
    fn already_first_is_left_untouched() {
        let p = r"C:\r\SHIMS\;;C:\a;";
        assert_eq!(prepend_path_entry(p, r"C:\r\shims"), p);
    }

    #[test]
    fn duplicate_first_is_collapsed_and_empties_dropped() {
        assert_eq!(
            prepend_path_entry(r"C:\r\shims;;C:\a;C:\r\shims;", r"C:\r\shims"),
            r"C:\r\shims;C:\a"
        );
    }

    #[test]
    fn moves_to_front_when_elsewhere() {
        assert_eq!(
            prepend_path_entry(r"C:\a;C:\r\shims", r"C:\r\shims"),
            r"C:\r\shims;C:\a"
        );
    }

    #[test]
    fn trailing_slash_on_dir_is_trimmed() {
        assert_eq!(
            prepend_path_entry(r"C:\a", r"C:\r\shims\"),
            r"C:\r\shims;C:\a"
        );
        assert_eq!(
            prepend_path_entry(r"C:\a", r"C:\r\shims/"),
            r"C:\r\shims;C:\a"
        );
        assert_eq!(
            prepend_path_entry(r"C:\a", r"C:\r\shims\\\"),
            r"C:\r\shims;C:\a"
        );
    }

    #[test]
    fn contains_matches_loosely() {
        assert!(path_contains(r"C:\a;C:\R\Shims\", r"c:\r\shims"));
        assert!(!path_contains(r"C:\a;C:\rr", r"C:\r"));
        assert!(!path_contains("", ""));
    }

    #[test]
    fn empty_path_and_separator_only_paths() {
        for p in ["", ";", ";;;", " ; ;\t;"] {
            assert_eq!(prepend_path_entry(p, r"C:\x"), r"C:\x", "{p:?}");
            assert!(!path_contains(p, r"C:\x"), "{p:?}");
        }
        assert!(!path_contains(";;;", ""), "an empty dir is never contained");
        assert!(!path_contains(";;;", r#""""#), "quotes only is empty too");
    }

    #[test]
    fn quoted_entries_with_spaces_are_matched() {
        let p = r#""C:\Program Files\x";C:\b"#;
        assert!(path_contains(p, r"C:\Program Files\x"));
        assert!(path_contains(p, r#""C:\program files\X\""#));
        // Already first (quoted): untouched, byte for byte.
        assert_eq!(prepend_path_entry(p, r"C:\Program Files\x"), p);
    }

    #[test]
    fn forward_slashes_mixed_case_and_whitespace() {
        assert!(path_entries_equal("C:/Users/Me/Bin", r"c:\users\me\BIN\"));
        assert!(path_entries_equal(r"  C:\x  ", r"C:\X"));
        assert!(!path_entries_equal(r"C:\x", r"C:\y"));
        assert!(!path_entries_equal(r"C:\x", r"D:\x"));
        assert!(path_entries_equal("", ""));
        assert!(path_entries_equal(r#""""#, ""));
    }

    #[test]
    fn unc_and_extended_length_prefixes_are_compared_literally() {
        // `\\?\C:\x` and `C:\x` name the same directory for Windows, but the comparison is
        // purely textual: they stay distinct entries (nothing is silently merged or dropped).
        assert!(!path_entries_equal(r"\\?\C:\x", r"C:\x"));
        assert!(path_entries_equal(r"\\?\C:\X\", r"\\?\c:\x"));
        assert!(path_entries_equal(
            r"\\Server\Share\Bin\",
            r"//server/share/bin"
        ));
        assert_eq!(
            prepend_path_entry(r"C:\a;\\srv\sh\bin", r"\\SRV\SH\bin\"),
            r"\\SRV\SH\bin;C:\a"
        );
        assert!(path_contains(r"\\?\C:\x;C:\a", r"\\?\C:\x"));
    }

    #[test]
    fn unicode_directories() {
        let dir = r"C:\Users\José Ünïcode\日本語\bin";
        let p = format!(r"C:\a;{};C:\b", dir.to_uppercase());
        assert!(path_contains(&p, dir));
        assert_eq!(
            prepend_path_entry(&p, dir),
            format!(r"{dir};C:\a;C:\b"),
            "the existing (upper case) spelling is replaced by the requested one"
        );
        // Re-running keeps it stable.
        let once = prepend_path_entry(&p, dir);
        assert_eq!(prepend_path_entry(&once, dir), once);
    }

    #[test]
    fn very_long_paths_and_many_entries() {
        let long = format!(r"C:\{}", "segment\\".repeat(200));
        let others: Vec<String> = (0..500).map(|i| format!(r"C:\dir{i}")).collect();
        let path = others.join(";");
        let out = prepend_path_entry(&path, &long);
        assert!(out.starts_with(long.trim_end_matches('\\')));
        assert_eq!(out.split(';').count(), 501);
        assert!(path_contains(&out, &long));
        assert_eq!(prepend_path_entry(&out, &long), out);
    }

    #[test]
    fn other_entries_keep_their_original_spelling_and_order() {
        let p = r#"  "C:/Mixed/Case" ;C:\r\shims; D:\z\"#;
        let out = prepend_path_entry(p, r"C:\r\shims");
        assert_eq!(out, r#"C:\r\shims;  "C:/Mixed/Case" ; D:\z\"#);
    }

    #[test]
    fn dir_that_is_a_prefix_of_another_entry_is_not_a_duplicate() {
        assert_eq!(
            prepend_path_entry(r"C:\r\shims2;C:\r", r"C:\r\shims"),
            r"C:\r\shims;C:\r\shims2;C:\r"
        );
    }

    #[test]
    fn empty_dir_does_not_add_an_empty_entry() {
        // Repro: prepend_path_entry(r"C:\a", "") == ";C:\a" (and `"\\"` gives the same).
        let out = prepend_path_entry(r"C:\a", "");
        assert_eq!(out, r"C:\a");
        for blank in [" ", "\t", "\\", "/", " \\ ", ""] {
            assert_eq!(
                prepend_path_entry(r"C:\a;;C:\b", blank),
                r"C:\a;;C:\b",
                "{blank:?}"
            );
            assert_eq!(prepend_path_entry("", blank), "");
        }
    }

    #[test]
    fn remove_drops_every_equal_entry_and_keeps_the_rest() {
        assert_eq!(
            remove_path_entry(r"C:\r\shims;C:\a;c:\R\SHIMS\;C:\b", r"C:\r\shims"),
            r"C:\a;C:\b"
        );
        assert_eq!(remove_path_entry(r"C:\r\shims", r"C:\r\shims"), "");
        assert_eq!(
            remove_path_entry(r#"  "C:/Mixed/Case" ;C:\r\shims; D:\z\"#, r"C:\r\shims"),
            r#"  "C:/Mixed/Case" ; D:\z\"#
        );
    }

    #[test]
    fn remove_is_a_no_op_when_absent_or_blank() {
        let p = r"C:\a;;C:\b;";
        assert_eq!(remove_path_entry(p, r"C:\r\shims"), p);
        for blank in ["", " ", "\\", r#""""#] {
            assert_eq!(remove_path_entry(p, blank), p, "{blank:?}");
        }
        assert_eq!(remove_path_entry("", r"C:\x"), "");
        // A prefix of another entry is not a match.
        assert_eq!(
            remove_path_entry(r"C:\r\shims2;C:\r", r"C:\r\shims"),
            r"C:\r\shims2;C:\r"
        );
    }

    // --- property tests -------------------------------------------------------------------

    /// A plausible directory: optional drive, `\` or `/` separated segments, optional trailing
    /// separators, optionally quoted. No `;`, no empty or space-padded segments.
    fn dir_strategy() -> impl Strategy<Value = String> {
        let seg = "[A-Za-z0-9_.\u{e9}\u{416}\u{65e5}-]{1,8}";
        (
            prop::option::of("[A-Za-z]:"),
            prop::collection::vec(seg, 1..5),
            prop::bool::ANY, // use `/` instead of `\`
            0usize..3,       // trailing separators
            prop::bool::ANY, // quoted
        )
            .prop_map(|(drive, segs, fwd, trail, quoted)| {
                let sep = if fwd { "/" } else { "\\" };
                let mut s = String::new();
                if let Some(d) = drive {
                    s.push_str(&d);
                    s.push_str(sep);
                }
                s.push_str(&segs.join(sep));
                s.push_str(&sep.repeat(trail));
                if quoted && trail == 0 {
                    s = format!("\"{s}\"");
                }
                s
            })
    }

    /// A PATH string: entries drawn from dirs, empties and whitespace.
    fn path_strategy() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop_oneof![
                4 => dir_strategy(),
                1 => Just(String::new()),
                1 => Just("  ".to_string()),
            ],
            0..8,
        )
        .prop_map(|v| v.join(";"))
    }

    fn count_of(path: &str, dir: &str) -> usize {
        path.split(';')
            .filter(|e| path_entries_equal(e, dir))
            .count()
    }

    proptest! {
        #[test]
        fn remove_after_prepend_leaves_no_copy_and_keeps_others(path in path_strategy(), dir in dir_strategy()) {
            let with = prepend_path_entry(&path, &dir);
            let out = remove_path_entry(&with, &dir);
            prop_assert_eq!(count_of(&out, &dir), 0);
            let others = |p: &str| -> Vec<String> {
                p.split(';')
                    .filter(|e| !e.trim().is_empty() && !path_entries_equal(e, &dir))
                    .map(str::to_string)
                    .collect()
            };
            prop_assert_eq!(others(&out), others(&path));
        }

        #[test]
        fn remove_is_idempotent_and_never_adds_entries(path in path_strategy(), dir in dir_strategy()) {
            let once = remove_path_entry(&path, &dir);
            prop_assert_eq!(remove_path_entry(&once, &dir), once.clone());
            let n = |p: &str| p.split(';').filter(|e| !e.trim().is_empty()).count();
            prop_assert!(n(&once) <= n(&path));
            prop_assert!(once.split(';').all(|e| e.is_empty() || path.contains(e)));
        }

        #[test]
        fn remove_leaves_no_empty_entries_when_it_rewrites(path in path_strategy(), dir in dir_strategy()) {
            let out = remove_path_entry(&path, &dir);
            if out != path {
                prop_assert!(out.split(';').all(|e| !e.trim().is_empty()) || out.is_empty());
            }
        }

        #[test]
        fn prepend_is_idempotent(path in path_strategy(), dir in dir_strategy()) {
            let once = prepend_path_entry(&path, &dir);
            let twice = prepend_path_entry(&once, &dir);
            prop_assert_eq!(&once, &twice);
        }

        #[test]
        fn prepend_leaves_exactly_one_copy_first(path in path_strategy(), dir in dir_strategy()) {
            let out = prepend_path_entry(&path, &dir);
            prop_assert_eq!(count_of(&out, &dir), 1);
            let first = out.split(';').find(|e| !e.trim().is_empty()).unwrap();
            prop_assert!(path_entries_equal(first, &dir));
            prop_assert!(path_contains(&out, &dir));
        }

        #[test]
        fn prepend_preserves_other_entries_in_order(path in path_strategy(), dir in dir_strategy()) {
            let out = prepend_path_entry(&path, &dir);
            let others = |p: &str| -> Vec<String> {
                p.split(';')
                    .filter(|e| !e.trim().is_empty() && !path_entries_equal(e, &dir))
                    .map(str::to_string)
                    .collect()
            };
            prop_assert_eq!(others(&out), others(&path));
        }

        #[test]
        fn prepend_never_changes_a_path_that_already_starts_with_dir(
            rest in path_strategy(),
            dir in dir_strategy(),
        ) {
            // Build a path whose first entry is `dir` and that never mentions it again.
            let rest: String = rest
                .split(';')
                .filter(|e| !path_entries_equal(e, &dir))
                .collect::<Vec<_>>()
                .join(";");
            let path = format!("{dir};{rest}");
            prop_assert_eq!(prepend_path_entry(&path, &dir), path);
        }

        #[test]
        fn prepend_drops_empty_entries_only_when_it_rewrites(path in path_strategy(), dir in dir_strategy()) {
            let out = prepend_path_entry(&path, &dir);
            if out != path {
                prop_assert!(out.split(';').all(|e| !e.trim().is_empty()));
            }
        }

        #[test]
        fn dir_case_does_not_matter(path in path_strategy(), dir in dir_strategy()) {
            let upper = dir.to_uppercase();
            prop_assert_eq!(count_of(&prepend_path_entry(&path, &upper), &dir), 1);
            prop_assert!(path_entries_equal(&dir, &upper));
        }

        #[test]
        fn equality_is_reflexive_and_symmetric(a in dir_strategy(), b in dir_strategy()) {
            prop_assert!(path_entries_equal(&a, &a));
            prop_assert_eq!(path_entries_equal(&a, &b), path_entries_equal(&b, &a));
        }

        #[test]
        fn helpers_never_panic_on_arbitrary_input(path in any::<String>(), dir in any::<String>()) {
            let _ = path_contains(&path, &dir);
            let _ = path_entries_equal(&path, &dir);
            let _ = prepend_path_entry(&path, &dir);
        }
    }
}
