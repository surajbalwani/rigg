//! PATH / PATHEXT lookup, pure apart from the injected `exists` closure.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

#[cfg(windows)]
pub const PATH_SEP: char = ';';
#[cfg(not(windows))]
pub const PATH_SEP: char = ':';

/// Comparison key for a PATH directory: case, `/` vs `\`, trailing separators and a
/// `\\?\` extended-length prefix do not make two spellings different directories.
fn dir_key(dir: &str) -> String {
    let n = super::source::norm(dir);
    n.trim_end_matches('\\').to_string()
}

/// Find every match of `bin` along `path_var`, in PATH order.
///
/// In each directory only the first extension from `pathext` that exists counts
/// (that is what the shell would run); matches in later directories are the
/// "shadowed" ones. Directories are deduplicated case-insensitively.
pub fn find_all(
    bin: &str,
    path_var: &str,
    pathext: &str,
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let exts: Vec<&str> = pathext
        .split(';')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .collect();
    let mut seen_dirs = HashSet::new();
    let mut seen_files = HashSet::new();
    let mut out = Vec::new();
    for dir in path_var.split(PATH_SEP) {
        let dir = dir.trim().trim_matches('"');
        if dir.is_empty() || !seen_dirs.insert(dir_key(dir)) {
            continue;
        }
        for ext in &exts {
            let candidate = Path::new(dir).join(format!("{bin}{}", ext.to_lowercase()));
            if exists(&candidate) {
                if seen_files.insert(super::source::norm(&candidate.to_string_lossy())) {
                    out.push(candidate);
                }
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exists_in(files: &[PathBuf]) -> impl Fn(&Path) -> bool + '_ {
        move |p| {
            files.iter().any(|f| {
                f.to_string_lossy()
                    .eq_ignore_ascii_case(&p.to_string_lossy())
            })
        }
    }

    fn join(items: &[&str]) -> String {
        items.join(&PATH_SEP.to_string())
    }

    #[test]
    fn cmd_found_when_only_cmd_exists() {
        let files = vec![Path::new("C:\\npm").join("ng.CMD")];
        let r = find_all("ng", "C:\\npm", DEFAULT_PATHEXT, &exists_in(&files));
        assert_eq!(r, vec![Path::new("C:\\npm").join("ng.cmd")]);
    }

    #[test]
    fn nothing_found() {
        let r = find_all("ng", &join(&["C:\\a", "C:\\b"]), DEFAULT_PATHEXT, &|_| {
            false
        });
        assert!(r.is_empty());
    }

    #[test]
    fn exe_beats_cmd_within_a_dir_and_later_dirs_are_shadowed() {
        let files = vec![
            Path::new("C:\\a").join("node.exe"),
            Path::new("C:\\a").join("node.cmd"),
            Path::new("C:\\b").join("node.cmd"),
        ];
        let p = join(&["C:\\a", "C:\\b"]);
        let r = find_all("node", &p, DEFAULT_PATHEXT, &exists_in(&files));
        assert_eq!(
            r,
            vec![
                Path::new("C:\\a").join("node.exe"),
                Path::new("C:\\b").join("node.cmd")
            ]
        );
    }

    #[test]
    fn case_insensitive_dedupe_and_empty_entries() {
        let files = vec![Path::new("C:\\Tools").join("x.exe")];
        let p = join(&["C:\\Tools", "", "c:\\tools", "\"C:\\TOOLS\""]);
        let r = find_all("x", &p, DEFAULT_PATHEXT, &exists_in(&files));
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn custom_pathext_order() {
        let files = vec![
            Path::new("C:\\a").join("t.cmd"),
            Path::new("C:\\a").join("t.exe"),
        ];
        let r = find_all("t", "C:\\a", ".CMD;.EXE", &exists_in(&files));
        assert_eq!(r, vec![Path::new("C:\\a").join("t.cmd")]);
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use proptest::prelude::*;
    use std::collections::HashSet as Set;

    fn set_exists(files: &[&str]) -> impl Fn(&Path) -> bool + use<> {
        let set: Set<String> = files.iter().map(|f| f.to_lowercase()).collect();
        move |p| set.contains(&p.to_string_lossy().to_lowercase())
    }

    #[test]
    fn path_separator_and_default_pathext() {
        assert_eq!(PATH_SEP, if cfg!(windows) { ';' } else { ':' });
        assert_eq!(DEFAULT_PATHEXT, ".COM;.EXE;.BAT;.CMD");
    }

    #[test]
    fn empty_path_and_separator_only_paths_find_nothing() {
        let all = |_: &Path| true;
        let sep4 = PATH_SEP.to_string().repeat(4);
        for p in ["", ";", ";;;", sep4.as_str(), "  ", "\"\"", " \"\" "] {
            assert!(find_all("x", p, DEFAULT_PATHEXT, &all).is_empty(), "{p:?}");
        }
    }

    #[test]
    fn empty_or_blank_pathext_finds_nothing() {
        let all = |_: &Path| true;
        for ext in ["", " ", ";", " ; ;", "\t"] {
            assert!(find_all("x", "C:\\a", ext, &all).is_empty(), "{ext:?}");
        }
    }

    #[test]
    fn pathext_entries_are_trimmed_and_lowercased() {
        let exists = set_exists(&[r"C:\a\t.exe"]);
        let r = find_all("t", r"C:\a", " .EXE ;; .Cmd", &exists);
        assert_eq!(r, vec![PathBuf::from(r"C:\a").join("t.exe")]);
    }

    #[test]
    fn bin_case_is_preserved_extension_is_lowercased() {
        let r = find_all("Node", r"C:\a", ".EXE", &|_| true);
        assert_eq!(r, vec![PathBuf::from(r"C:\a").join("Node.exe")]);
    }

    #[test]
    fn entries_are_trimmed_unquoted_and_empty_ones_skipped() {
        let exists = set_exists(&[r"C:\Program Files\x\t.exe"]);
        let p = join(&["", "  ", "\"C:\\Program Files\\x\"", ""]);
        let r = find_all("t", &p, DEFAULT_PATHEXT, &exists);
        assert_eq!(r, vec![PathBuf::from(r"C:\Program Files\x").join("t.exe")]);
        let p = join(&["  C:\\Program Files\\x  "]);
        assert_eq!(find_all("t", &p, DEFAULT_PATHEXT, &exists).len(), 1);
    }

    #[test]
    fn same_directory_spelled_with_and_without_trailing_slash_is_reported_once() {
        let exists = set_exists(&[r"C:\a\t.exe"]);
        let p = join(&[r"C:\a", r"C:\a\", r"C:\A\"]);
        assert_eq!(find_all("t", &p, DEFAULT_PATHEXT, &exists).len(), 1);
    }

    #[test]
    fn forward_slash_spelling_of_the_same_directory_is_not_a_shadow() {
        let exists = |p: &Path| {
            let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
            s == r"c:\a\t.exe"
        };
        let p = join(&[r"C:\a", "C:/a"]);
        assert_eq!(find_all("t", &p, DEFAULT_PATHEXT, &exists).len(), 1);
    }

    #[test]
    fn every_spelling_of_one_directory_is_reported_once() {
        let exists = |p: &Path| {
            let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
            s.trim_start_matches(r"\\?\") == r"c:\a\t.exe"
        };
        let p = join(&[r"C:\a", "C:/a/", r"c:\A\\", r"\\?\C:\a", r#""\\?\c:/A/""#]);
        let r = find_all("t", &p, DEFAULT_PATHEXT, &exists);
        assert_eq!(r.len(), 1);
        assert_eq!(
            r[0],
            Path::new(r"C:\a").join("t.exe"),
            "first spelling wins"
        );
    }

    #[test]
    fn different_directories_stay_different() {
        let exists = set_exists(&[r"C:\a\t.exe", r"C:\a b\t.exe", r"C:\ab\t.exe"]);
        let p = join(&[r"C:\a", r"C:\a b", r"C:\ab"]);
        assert_eq!(find_all("t", &p, DEFAULT_PATHEXT, &exists).len(), 3);
    }

    #[test]
    fn unc_extended_and_relative_directories_pass_through() {
        let exists = set_exists(&[
            r"\\srv\share\bin\t.exe",
            r"\\?\C:\x\t.exe",
            r"rel\bin\t.exe",
        ]);
        let p = join(&[r"\\srv\share\bin", r"\\?\C:\x", r"rel\bin"]);
        let r = find_all("t", &p, DEFAULT_PATHEXT, &exists);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0], PathBuf::from(r"\\srv\share\bin").join("t.exe"));
        assert_eq!(r[2], PathBuf::from(r"rel\bin").join("t.exe"));
    }

    #[test]
    fn unicode_directories_dedupe_case_insensitively() {
        let exists = set_exists(&["C:\\Users\\Jos\u{e9}\\\u{65e5}\u{672c}\\t.exe"]);
        let p = join(&[
            "C:\\Users\\Jos\u{e9}\\\u{65e5}\u{672c}",
            "C:\\USERS\\JOS\u{c9}\\\u{65e5}\u{672c}",
        ]);
        assert_eq!(find_all("t", &p, DEFAULT_PATHEXT, &exists).len(), 1);
    }

    #[test]
    fn first_existing_extension_in_pathext_order_wins_in_every_dir() {
        let exists = set_exists(&[
            r"C:\a\t.com",
            r"C:\a\t.exe",
            r"C:\b\t.bat",
            r"C:\b\t.cmd",
            r"C:\c\t.cmd",
        ]);
        let p = join(&[r"C:\a", r"C:\b", r"C:\c"]);
        let r = find_all("t", &p, DEFAULT_PATHEXT, &exists);
        let names: Vec<String> = r
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["t.com", "t.bat", "t.cmd"]);
    }

    #[test]
    fn very_long_path_variable() {
        let dirs: Vec<String> = (0..2000).map(|i| format!(r"C:\dir-{i}\bin")).collect();
        let target = r"C:\dir-1999\bin\t.exe";
        let exists = set_exists(&[target]);
        let r = find_all(
            "t",
            &join(&dirs.iter().map(String::as_str).collect::<Vec<_>>()),
            DEFAULT_PATHEXT,
            &exists,
        );
        assert_eq!(r, vec![PathBuf::from(target)]);
    }

    #[test]
    fn real_filesystem_lookup() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a dir");
        let b = t.path().join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("tool.cmd"), "").unwrap();
        std::fs::write(b.join("tool.exe"), "").unwrap();
        // A directory named like a tool must not count as a file.
        std::fs::create_dir(b.join("other.exe")).unwrap();
        let p = join(&[a.to_str().unwrap(), b.to_str().unwrap()]);
        let is_file = |p: &Path| p.is_file();
        let r = find_all("tool", &p, DEFAULT_PATHEXT, &is_file);
        assert_eq!(r, vec![a.join("tool.cmd"), b.join("tool.exe")]);
        assert!(find_all("other", &p, DEFAULT_PATHEXT, &is_file).is_empty());
    }

    fn pool_dirs() -> Vec<&'static str> {
        vec![
            r"C:\a",
            r"c:\A",
            r"C:\b",
            "\"C:\\b\"",
            "",
            "  C:\\c  ",
            r"D:\Ünï",
            r"d:\ünï",
        ]
    }

    const EXTS: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

    proptest! {
        #[test]
        fn results_match_an_independent_model(
            path_idx in prop::collection::vec(0usize..8, 0..10),
            present in prop::collection::vec(any::<bool>(), 8 * 4),
            ext_idx in prop::collection::vec(0usize..4, 0..5),
        ) {
            let dirs = pool_dirs();
            let norm = |d: &str| d.trim().trim_matches('"').to_string();
            // Which (dir, ext) files exist (by lowercase full path).
            let mut files = Set::new();
            for (di, d) in ["C:\\a", "C:\\b", "C:\\c", "D:\\\u{dc}n\u{ef}"].iter().enumerate() {
                for (ei, e) in EXTS.iter().enumerate() {
                    if present[di * 4 + ei] {
                        files.insert(format!("{d}\\t{e}").to_lowercase());
                    }
                }
            }
            let exists = |p: &Path| files.contains(&p.to_string_lossy().to_lowercase());
            let path = path_idx.iter().map(|&i| dirs[i]).collect::<Vec<_>>().join(&PATH_SEP.to_string());
            let pathext = ext_idx.iter().map(|&i| EXTS[i].to_uppercase()).collect::<Vec<_>>().join(";");

            let got = find_all("t", &path, &pathext, &exists);

            // Model.
            let mut seen = Set::new();
            let mut want: Vec<PathBuf> = Vec::new();
            for &i in &path_idx {
                let d = norm(dirs[i]);
                if d.is_empty() || !seen.insert(d.to_lowercase()) { continue; }
                for &e in &ext_idx {
                    let cand = Path::new(&d).join(format!("t{}", EXTS[e]));
                    if exists(&cand) {
                        if !want.iter().any(|w| w.to_string_lossy().to_lowercase() == cand.to_string_lossy().to_lowercase()) {
                            want.push(cand);
                        }
                        break;
                    }
                }
            }
            prop_assert_eq!(&got, &want);
            for r in &got {
                prop_assert!(exists(r));
            }
        }

        #[test]
        fn never_panics_and_results_are_unique_and_exist(
            bin in any::<String>(),
            path in any::<String>(),
            pathext in any::<String>(),
            all_exist in any::<bool>(),
        ) {
            let exists = move |_: &Path| all_exist;
            let r = find_all(&bin, &path, &pathext, &exists);
            let lower: Set<String> = r.iter().map(|p| p.to_string_lossy().to_lowercase()).collect();
            prop_assert_eq!(lower.len(), r.len());
            if !all_exist {
                prop_assert!(r.is_empty());
            }
        }
    }
}
