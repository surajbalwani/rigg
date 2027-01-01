//! The one check every folder removal passes through (`docs/api/move.md`, "Removing").
//!
//! Pure: what is on disk is passed in as [`Facts`], so every refusal is tested without a disk.

use std::path::{Component, Path, PathBuf, Prefix};

/// What the folder is supposed to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    Nvm,
    Fnm,
    Volta,
    SharedNpm,
}

/// What only nvm-windows 2 puts in its folder, lower case.
const NVM_2: [&str; 15] = [
    ".cache",
    ".icons",
    ".link",
    ".nodejs",
    ".shim",
    ".sync",
    ".verify",
    "installs",
    "utils",
    "head.cose",
    "malware.db",
    "malware.lock",
    "nvmwindows.events.dll",
    "nvmwindows.events.man",
    "proxy.exe",
];

/// What was found at the path.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// The path with every link followed.
    pub real: PathBuf,
    /// It is a folder, and not a link to one.
    pub real_dir: bool,
    /// The names directly inside it.
    pub entries: Vec<String>,
}

/// The names of an absolute drive path, lower case; the drive letter is the first. `None` for
/// anything else, or a name Windows could read differently from how it looks.
fn plain_names(path: &Path) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut rooted = false;
    for part in path.components() {
        match part {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    names.push(char::from(d.to_ascii_lowercase()).to_string());
                }
                _ => return None,
            },
            Component::RootDir => rooted = true,
            Component::CurDir => {}
            Component::ParentDir => return None,
            Component::Normal(name) => {
                let name = name.to_str()?;
                if name.ends_with(['.', ' ']) || name.contains([':', '\0']) {
                    return None;
                }
                names.push(name.to_lowercase());
            }
        }
    }
    let drive = matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    (drive && rooted).then_some(names)
}

/// May `path` go to the Recycle Bin? `protected`: folders that are never removed, nor any
/// parent of them. `home` (rigg's own) is protected with everything inside it. The error says
/// why not.
pub fn check_folder(
    path: &Path,
    expected: Expected,
    facts: &Facts,
    protected: &[PathBuf],
    home: &Path,
) -> Result<(), &'static str> {
    // Where the path says it is, and where it really is: both have to be safe.
    for candidate in [path, facts.real.as_path()] {
        let names = plain_names(candidate).ok_or("it is not a plain absolute path")?;
        // The drive, then two folders.
        if names.len() < 3 {
            return Err("it is too close to the root of the drive");
        }
        for keep in protected.iter().map(PathBuf::as_path).chain([home]) {
            if plain_names(keep).is_some_and(|keep| keep.starts_with(&names)) {
                return Err("it is, or holds, a folder that must stay");
            }
        }
        if plain_names(home).is_some_and(|home| names.starts_with(&home)) {
            return Err("it is inside rigg's own folder");
        }
    }
    if !facts.real_dir {
        return Err("it is not a real folder");
    }
    let has = |name: &str| facts.entries.iter().any(|e| e.eq_ignore_ascii_case(name));
    // A variable can point a manager at any folder, so nothing unknown may be in there either.
    let only = |known: &dyn Fn(&str) -> bool| {
        let mut entries = facts.entries.iter();
        entries.all(|e| known(&e.to_lowercase()))
    };
    let starts = |name: &str, with: &[&str]| with.iter().any(|w| name.starts_with(w));
    let looks = match expected {
        Expected::Nvm => {
            (has("settings.txt") || has("nvm.exe"))
                && only(&|e| {
                    let version = e.strip_prefix('v').unwrap_or(e);
                    version.starts_with(|c: char| c.is_ascii_digit())
                        || [
                            "settings.txt",
                            "temp",
                            "run.cmd",
                            "setuserenv.vbs",
                            "unsetuserenv.vbs",
                        ]
                        .contains(&e)
                        || (has("proxy.exe") && NVM_2.contains(&e))
                        || e.ends_with(".ico")
                        || starts(
                            e,
                            &[
                                "nvm.",
                                "author-nvm.",
                                "elevate.",
                                "install.",
                                "uninstall.",
                                "unins0",
                                "license",
                                "readme",
                            ],
                        )
                })
        }
        Expected::Fnm => {
            has("node-versions")
                && only(&|e| {
                    ["node-versions", "aliases", "fnm.exe", "fnm_multishells"].contains(&e)
                })
        }
        Expected::Volta => {
            has("tools")
                && only(&|e| {
                    ["tools", "bin", "cache", "log", "tmp", "hooks.json"].contains(&e)
                        || starts(e, &["volta", "layout.", "license", "readme"])
                })
        }
        // Projects have `node_modules` too, and npm can be pointed at any folder: it only goes
        // when everything in it is npm's. npm writes each launcher as `name` and `name.cmd`.
        Expected::SharedNpm => {
            has("node_modules")
                && facts.entries.iter().all(|entry| {
                    let lower = entry.to_lowercase();
                    let launcher = lower
                        .strip_suffix(".cmd")
                        .or_else(|| lower.strip_suffix(".ps1"))
                        .unwrap_or(&lower);
                    ["node_modules", "etc"].contains(&lower.as_str())
                        || (has(launcher) && has(&format!("{launcher}.cmd")))
                })
        }
    };
    if looks {
        Ok(())
    } else {
        Err("it holds something rigg did not expect there")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn protected() -> Vec<PathBuf> {
        [
            r"C:\Users\me",
            r"C:\Users\me\AppData",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\me\AppData\Local",
            r"C:\Program Files",
            r"D:\tools\rigg",
        ]
        .map(PathBuf::from)
        .to_vec()
    }

    fn home() -> &'static Path {
        Path::new(r"D:\tools\rigg")
    }

    fn facts(path: &str, entries: &[&str]) -> Facts {
        Facts {
            real: PathBuf::from(path),
            real_dir: true,
            entries: entries.iter().map(|s| s.to_string()).collect(),
        }
    }

    const ALL: [(Expected, &str); 5] = [
        (Expected::Nvm, "settings.txt"),
        (Expected::Nvm, "NVM.EXE"),
        (Expected::Fnm, "node-versions"),
        (Expected::Volta, "tools"),
        (Expected::SharedNpm, "node_modules"),
    ];

    fn check(path: &str, expected: Expected, marker: &str) -> Result<(), &'static str> {
        check_folder(
            Path::new(path),
            expected,
            &facts(path, &[marker]),
            &protected(),
            home(),
        )
    }

    #[test]
    fn a_folder_that_looks_right_may_go() {
        for (expected, marker) in ALL {
            assert_eq!(
                check(r"C:\Users\me\AppData\Roaming\thing", expected, marker),
                Ok(()),
                "{marker}"
            );
        }
    }

    #[test]
    fn only_absolute_paths_at_least_two_levels_below_the_drive() {
        for p in [
            r"nvm",
            r".\nvm",
            r"C:nvm",
            r"\Users\me\nvm",
            r"C:\",
            r"C:\nvm",
            r"\\server\share\a\nvm",
            r"C:\a\b\..",
            r"C:\a\b\..\..",
            r"C:\a\nvm. ",
            r"C:\a\nvm.",
            r"C:\a\nvm:stream",
        ] {
            assert!(check(p, Expected::Nvm, "nvm.exe").is_err(), "{p}");
        }
        assert_eq!(check(r"C:\a\nvm", Expected::Nvm, "nvm.exe"), Ok(()));
        assert_eq!(check(r"\\?\C:\a\nvm", Expected::Nvm, "nvm.exe"), Ok(()));
    }

    #[test]
    fn never_a_protected_folder_or_a_parent_of_one() {
        for p in [
            r"C:\Users\me",
            r"c:\users\ME\appdata",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\me\AppData\Local\",
            r"C:\Program Files",
            r"C:\Users",
            r"D:\tools\rigg",
            r"D:\tools",
            r"C:\Users\me\..\me",
        ] {
            assert!(check(p, Expected::Nvm, "nvm.exe").is_err(), "{p}");
        }
        // The same through a link higher up: where it really is counts too.
        let mut f = facts(r"C:\Users\me", &["nvm.exe"]);
        f.real = PathBuf::from(r"\\?\C:\Users\me");
        assert!(
            check_folder(
                Path::new(r"C:\a\nvm"),
                Expected::Nvm,
                &f,
                &protected(),
                home()
            )
            .is_err()
        );
    }

    #[test]
    fn rigg_and_everything_inside_it_stays() {
        let p = r"D:\tools\rigg\versions\node";
        assert!(check(p, Expected::Nvm, "nvm.exe").is_err());
    }

    #[test]
    fn a_link_or_a_missing_folder_is_refused() {
        let mut f = facts(r"C:\a\nvm", &["nvm.exe"]);
        f.real_dir = false;
        let got = check_folder(
            Path::new(r"C:\a\nvm"),
            Expected::Nvm,
            &f,
            &protected(),
            home(),
        );
        assert!(got.is_err());
    }

    #[test]
    fn a_folder_that_does_not_look_like_it_is_refused() {
        for (expected, marker) in ALL {
            for wrong in ["", "readme.txt", "node_modules.bak"] {
                assert!(
                    check(r"C:\a\thing", expected, wrong).is_err(),
                    "{marker} {wrong}"
                );
            }
        }
        // npm's folder never is a project or a checkout.
        for extra in ["package.json", ".git"] {
            let f = facts(r"C:\a\thing", &["node_modules", extra]);
            let got = check_folder(
                Path::new(r"C:\a\thing"),
                Expected::SharedNpm,
                &f,
                &protected(),
                home(),
            );
            assert!(got.is_err(), "{extra}");
        }
    }

    /// What the real installers put there, as listed on a clean Windows machine.
    #[test]
    fn the_folders_of_the_real_nvm_installers_may_go() {
        let v1 = "v20.20.2 v22.24.0 alert.ico author-nvm.exe author.ico download.ico elevate.cmd \
                  elevate.vbs install.cmd LICENSE nodejs.ico nvm.exe nvm.ico run.cmd settings.txt \
                  setuserenv.vbs success.ico unins000.dat unins000.exe unsetuserenv.vbs";
        let v2 = ".cache .icons .link .nodejs .shim .sync .verify installs utils head.cose \
                  malware.db malware.lock nvm.exe NVMWindows.Events.dll NVMWindows.Events.man \
                  proxy.exe unins000.dat unins000.exe";
        for list in [v1, v2] {
            let entries: Vec<&str> = list.split_whitespace().collect();
            let path = r"C:\Users\me\AppData\Local\x\nvm";
            let go = |entries: &[&str]| {
                let facts = facts(path, entries);
                check_folder(Path::new(path), Expected::Nvm, &facts, &protected(), home())
            };
            assert_eq!(go(&entries), Ok(()), "{list}");
            for own in ["projects", ".git", "run.sh", "installs.txt"] {
                let with_own = [&entries[..], &[own]].concat();
                assert!(go(&with_own).is_err(), "{own}");
            }
        }
    }

    #[test]
    fn a_manager_pointed_at_someones_own_folder_stays() {
        let nvm = [
            "nvm.exe",
            "settings.txt",
            "elevate.cmd",
            "unins000.dat",
            "nvm.ico",
            "LICENSE",
            "temp",
            "v22.24.0",
        ];
        let fnm = ["node-versions", "aliases"];
        let volta = [
            "tools",
            "bin",
            "cache",
            "log",
            "tmp",
            "volta.exe",
            "layout.v4",
        ];
        for (expected, known) in [
            (Expected::Nvm, &nvm[..]),
            (Expected::Fnm, &fnm),
            (Expected::Volta, &volta),
        ] {
            let go = |entries: &[&str]| {
                let p = r"D:\dev\mine";
                check_folder(
                    Path::new(p),
                    expected,
                    &facts(p, entries),
                    &protected(),
                    home(),
                )
            };
            assert_eq!(go(known), Ok(()), "{expected:?}");
            for own in ["projects", "ffmpeg.exe", "thesis.docx", "videos"] {
                let mut entries = known.to_vec();
                entries.push(own);
                assert!(go(&entries).is_err(), "{expected:?} {own}");
            }
        }
    }

    #[test]
    fn npms_folder_goes_only_with_nothing_but_npms_files_in_it() {
        let go = |entries: &[&str]| {
            check_folder(
                Path::new(r"C:\dev\tools"),
                Expected::SharedNpm,
                &facts(r"C:\dev\tools", entries),
                &protected(),
                home(),
            )
        };
        let npm = [
            "node_modules",
            "etc",
            "ng",
            "ng.CMD",
            "ng.ps1",
            "x.js",
            "x.js.cmd",
        ];
        assert_eq!(go(&npm), Ok(()));
        // Someone's own folder that npm was pointed at.
        for own in [
            "ffmpeg.exe",
            "backup",
            "deploy.cmd",
            "notes.ps1",
            "readme.txt",
        ] {
            let mut entries = npm.to_vec();
            entries.push(own);
            assert!(go(&entries).is_err(), "{own}");
        }
    }

    proptest! {
        /// Whatever the path: accepted means plain, two deep, and clear of every protected one.
        #[test]
        fn accepted_paths_are_always_a_known_shape(
            parts in prop::collection::vec(
                prop_oneof![
                    Just("Users".to_string()), Just("me".into()), Just("AppData".into()),
                    Just("Roaming".into()), Just("Local".into()), Just("Program Files".into()),
                    Just("tools".into()), Just("rigg".into()), Just("..".into()),
                    Just(".".into()), "[a-z .:]{1,6}",
                ],
                0..6,
            ),
            prefix in prop_oneof![Just(r"C:\"), Just(r"D:\"), Just("C:"), Just(r"\"), Just("")],
        ) {
            let path = format!("{prefix}{}", parts.join(r"\"));
            if check(&path, Expected::Nvm, "nvm.exe").is_ok() {
                prop_assert!(prefix.ends_with(":\\"), "{path}");
                let names: Vec<_> = path[3..].split('\\')
                    .filter(|p| !p.is_empty() && *p != ".")
                    .collect();
                prop_assert!(names.len() >= 2, "{path}");
                prop_assert!(!names.contains(&".."), "{path}");
                let lower = path.to_lowercase();
                let lower = lower.trim_end_matches('\\');
                for keep in protected() {
                    let keep = keep.to_string_lossy().to_lowercase();
                    prop_assert!(lower != keep, "{path}");
                    prop_assert!(!keep.starts_with(&format!("{lower}\\")), "{path}");
                }
            }
        }

        #[test]
        fn never_panics(p in "\\PC{0,50}") {
            let _ = check(&p, Expected::Volta, "tools");
        }
    }
}
