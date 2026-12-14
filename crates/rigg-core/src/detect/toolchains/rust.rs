//! Rust: toolchains come from `rustup toolchain list -v`; rustup owns them (`delegated`).

use std::path::{Path, PathBuf};

use super::common::{Detection, Env, make_install, par_map};
use super::host::{Host, which_all};
use super::types::{InstallKind, InstallSource, InstalledVersion, Management};
use super::version::first_dotted_number;
use crate::detect::source::norm;

/// One line of `rustup toolchain list -v`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustupEntry {
    pub name: String,
    pub active: bool,
    pub default: bool,
    pub path: String,
}

/// Parse `<name> (active, default) <path>`, `<name> (default) <path>` and `<name> <path>`.
pub fn parse_toolchain_list(out: &str) -> Vec<RustupEntry> {
    let mut v = Vec::new();
    for raw in out.lines() {
        let line = raw.trim();
        let Some((name, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let mut rest = rest.trim();
        let (mut active, mut default) = (false, false);
        if let Some(r) = rest.strip_prefix('(')
            && let Some((flags, after)) = r.split_once(')')
        {
            for f in flags.split(',').map(str::trim) {
                match f {
                    "active" => active = true,
                    "default" => default = true,
                    _ => {}
                }
            }
            rest = after.trim();
        }
        // Skip rustup's informational lines (`info: ...`, `no installed toolchains`).
        if name.ends_with(':') || rest.is_empty() {
            continue;
        }
        v.push(RustupEntry {
            name: name.to_string(),
            active,
            default,
            path: rest.to_string(),
        });
    }
    v
}

/// Version from `rustc 1.100.0 (abc1234 2026-11-01)` (nightlies keep their suffix).
pub fn parse_rustc_version(out: &str) -> Option<String> {
    let line = out.lines().map(str::trim).find(|l| !l.is_empty())?;
    let v = line.strip_prefix("rustc ")?.split_whitespace().next()?;
    v.starts_with(|c: char| c.is_ascii_digit())
        .then(|| v.to_string())
}

/// `stable` for `stable-x86_64-pc-windows-msvc`, `1.75.0` for `1.75.0-x86_64-...`.
pub fn channel_of(name: &str) -> String {
    for arch in ["-x86_64-", "-aarch64-", "-i686-"] {
        if let Some(i) = name.find(arch) {
            return name[..i].to_string();
        }
    }
    name.to_string()
}

fn find_rustup(host: &dyn Host) -> Option<PathBuf> {
    if let Some(p) = which_all(host, "rustup").into_iter().next() {
        return Some(p);
    }
    let home = host.env("CARGO_HOME").map(PathBuf::from).or_else(|| {
        host.env("USERPROFILE")
            .map(|u| Path::new(&u).join(".cargo"))
    })?;
    let exe = home.join("bin").join("rustup.exe");
    host.is_file(&exe).then_some(exe)
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    let Some(rustup) = find_rustup(host) else {
        return detect_without_rustup(host, env);
    };
    let Some(out) = host.run(&rustup, &["toolchain", "list", "-v"]) else {
        return Detection::failed(format!(
            "rustup was found at {} but `rustup toolchain list -v` failed or timed out",
            rustup.display()
        ));
    };
    let entries = parse_toolchain_list(out.text());
    if entries.is_empty() {
        return Detection::absent();
    }

    let answers = par_map(&entries, |e| {
        let rustc = Path::new(&e.path).join("bin").join("rustc.exe");
        if !host.is_file(&rustc) {
            return None;
        }
        host.run(&rustc, &["--version"])
            .and_then(|o| parse_rustc_version(o.text()))
    });
    let installed: Vec<InstalledVersion> = entries
        .iter()
        .zip(answers)
        .map(|(e, a)| {
            let version = a.flatten().unwrap_or_else(|| {
                let ch = channel_of(&e.name);
                first_dotted_number(&ch).unwrap_or(ch)
            });
            let source = if env
                .rigg_home
                .as_deref()
                .is_some_and(|h| super::common::is_under(Path::new(&e.path), Path::new(h)))
            {
                InstallSource::Rigg
            } else {
                InstallSource::Rustup
            };
            make_install(InstallKind::Toolchain, &version, Path::new(&e.path), source)
        })
        .collect();

    let path_of =
        |f: &dyn Fn(&RustupEntry) -> bool| entries.iter().find(|e| f(e)).map(|e| e.path.clone());
    let default = path_of(&|e| e.default);
    let active = path_of(&|e| e.active).or_else(|| default.clone());
    Detection {
        management: Management::Delegated,
        manager: Some("rustup".into()),
        installed,
        active_path: active,
        default_path: default,
        failure: None,
        issues: Vec::new(),
    }
}

/// `rustc` on PATH with no rustup around (scoop, a distro package): read-only `detected`.
fn detect_without_rustup(host: &dyn Host, env: &Env) -> Detection {
    let Some(exe) = which_all(host, "rustc").into_iter().next() else {
        return Detection::absent();
    };
    let Some(version) = host
        .run(&exe, &["--version"])
        .and_then(|o| parse_rustc_version(o.text()))
    else {
        return Detection::failed(format!(
            "rustc was found at {} but `rustc --version` failed or timed out",
            exe.display()
        ));
    };
    let p = norm(&exe.to_string_lossy());
    let source = if env
        .rigg_home
        .as_deref()
        .is_some_and(|h| super::common::is_under(&exe, Path::new(h)))
    {
        InstallSource::Rigg
    } else if p.contains("\\chocolatey\\") {
        InstallSource::Chocolatey
    } else if p.contains("\\scoop\\") {
        InstallSource::Scoop
    } else if p.contains("\\winget\\") {
        InstallSource::Winget
    } else {
        InstallSource::Other
    };
    let path = exe.to_string_lossy().into_owned();
    Detection {
        management: Management::Detected,
        manager: None,
        installed: vec![make_install(InstallKind::Toolchain, &version, &exe, source)],
        active_path: Some(path),
        default_path: None,
        failure: None,
        issues: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::common::same_path;
    use super::super::host::testutil::FakeHost;
    use super::*;
    use proptest::prelude::*;

    const LIST: &str = include_str!("../fixtures/dev-pc-2026-11-21/rustup-toolchain-list-v.txt");
    const TC: &str = r"C:\Users\dev\.rustup\toolchains\stable-x86_64-pc-windows-msvc";

    #[test]
    fn parses_the_real_list() {
        let v = parse_toolchain_list(LIST);
        assert_eq!(
            v,
            vec![RustupEntry {
                name: "stable-x86_64-pc-windows-msvc".into(),
                active: true,
                default: true,
                path: TC.into()
            }]
        );
    }

    #[test]
    fn parses_flag_variants_and_noise() {
        let out = "stable-x86_64-pc-windows-msvc (default) C:\\a\\stable\r\n\
                   nightly-x86_64-pc-windows-msvc (active) C:\\a\\nightly\r\n\
                   1.75.0-x86_64-pc-windows-msvc C:\\a\\1.75.0\r\n\
                   weird (override, unknown) D:\\x y\\tc\r\n\
                   info: something\r\n\
                   lonely\r\n\
                   no-path (default)\r\n";
        let v = parse_toolchain_list(out);
        assert_eq!(v.len(), 4);
        assert!(v[0].default && !v[0].active);
        assert!(v[1].active && !v[1].default);
        assert!(!v[2].active && !v[2].default);
        assert_eq!(v[3].path, r"D:\x y\tc", "paths may contain spaces");
        assert!(parse_toolchain_list("").is_empty());
    }

    #[test]
    fn rustc_version_and_channels() {
        assert_eq!(
            parse_rustc_version("rustc 1.100.0 (abc1234 2026-11-01)\r\n").as_deref(),
            Some("1.100.0")
        );
        assert_eq!(
            parse_rustc_version("rustc 1.95.0-nightly (def 2026-10-01)").as_deref(),
            Some("1.95.0-nightly")
        );
        assert_eq!(parse_rustc_version("rustc"), None);
        assert_eq!(parse_rustc_version("cargo 1.0.0"), None);
        assert_eq!(parse_rustc_version("rustc x"), None);
        assert_eq!(parse_rustc_version(""), None);
        assert_eq!(channel_of("stable-x86_64-pc-windows-msvc"), "stable");
        assert_eq!(channel_of("1.75.0-aarch64-pc-windows-msvc"), "1.75.0");
        assert_eq!(channel_of("custom"), "custom");
    }

    #[test]
    fn this_pc_is_delegated_to_rustup() {
        let rustc = format!(r"{TC}\bin\rustc.exe");
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Users\dev\.cargo\bin")
            .file(r"C:\Users\dev\.cargo\bin\rustup.exe", 1)
            .file(&rustc, 1)
            .out(
                r"C:\Users\dev\.cargo\bin\rustup.exe",
                &["toolchain", "list", "-v"],
                LIST,
            )
            .out(&rustc, &["--version"], "rustc 1.100.0 (abc 2026-11-01)\r\n");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Delegated);
        assert_eq!(d.manager.as_deref(), Some("rustup"));
        assert_eq!(d.installed.len(), 1);
        assert_eq!(d.installed[0].version, "1.100.0");
        assert_eq!(d.installed[0].kind, InstallKind::Toolchain);
        assert_eq!(d.installed[0].source, InstallSource::Rustup);
        assert_eq!(d.active_path.as_deref(), Some(TC));
        assert_eq!(d.default_path.as_deref(), Some(TC));
    }

    #[test]
    fn rustup_found_in_cargo_home_and_version_falls_back_to_the_name() {
        let rustup = r"C:\Users\me\.cargo\bin\rustup.exe";
        let h = FakeHost::new()
            .with_env("USERPROFILE", r"C:\Users\me")
            .file(rustup, 1)
            .out(
                rustup,
                &["toolchain", "list", "-v"],
                "stable-x86_64-pc-windows-msvc (default) C:\\t\\stable\r\n1.75.0-x86_64-pc-windows-msvc (active) C:\\t\\old\r\n",
            );
        let d = detect(&h, &Env::load(&h));
        let versions: Vec<&str> = d.installed.iter().map(|i| i.version.as_str()).collect();
        assert_eq!(versions, ["stable", "1.75.0"]);
        assert_eq!(d.active_path.as_deref(), Some(r"C:\t\old"));
        assert_eq!(d.default_path.as_deref(), Some(r"C:\t\stable"));
        // CARGO_HOME wins over USERPROFILE.
        let h = FakeHost::new()
            .with_env("CARGO_HOME", r"D:\cargo")
            .with_env("USERPROFILE", r"C:\Users\me")
            .file(r"D:\cargo\bin\rustup.exe", 1)
            .out(r"D:\cargo\bin\rustup.exe", &["toolchain", "list", "-v"], "");
        assert_eq!(detect(&h, &Env::load(&h)).management, Management::Absent);
    }

    #[test]
    fn rustup_that_fails_is_a_failure() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\r")
            .file(r"C:\r\rustup.exe", 1);
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.unwrap().contains("toolchain list"));
    }

    #[test]
    fn rustc_without_rustup_is_detected_read_only() {
        let rustc = r"C:\Users\me\scoop\apps\rust\current\bin\rustc.exe";
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Users\me\scoop\apps\rust\current\bin")
            .file(rustc, 1)
            .out(rustc, &["--version"], "rustc 1.90.0 (x 2026-01-01)");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        assert!(d.manager.is_none());
        assert_eq!(d.installed[0].source, InstallSource::Scoop);
        assert_eq!(d.active_path.as_deref(), Some(rustc));

        for (path, want) in [
            (
                r"C:\ProgramData\chocolatey\bin\rustc.exe",
                InstallSource::Chocolatey,
            ),
            (
                r"C:\Users\me\AppData\Local\Microsoft\WinGet\Links\rustc.exe",
                InstallSource::Winget,
            ),
            (r"C:\tools\rustc.exe", InstallSource::Other),
            (r"C:\rigg\versions\rust\1\rustc.exe", InstallSource::Rigg),
        ] {
            let dir = Path::new(path)
                .parent()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            let h = FakeHost::new()
                .with_env("PATH", &dir)
                .with_env("RIGG_HOME", r"C:\rigg")
                .file(path, 1)
                .out(path, &["--version"], "rustc 1.90.0 (x)");
            assert_eq!(
                detect(&h, &Env::load(&h)).installed[0].source,
                want,
                "{path}"
            );
        }

        // rustc that does not answer, and no rustc at all.
        let h = FakeHost::new()
            .with_env("PATH", r"C:\x")
            .file(r"C:\x\rustc.exe", 1);
        assert!(
            detect(&h, &Env::load(&h))
                .failure
                .unwrap()
                .contains("rustc --version")
        );
        assert_eq!(
            detect(&FakeHost::new(), &Env::default()).management,
            Management::Absent
        );
    }

    #[test]
    fn toolchains_under_rigg_home_count_as_rigg() {
        let rustup = r"C:\r\rustup.exe";
        let h = FakeHost::new()
            .with_env("PATH", r"C:\r")
            .with_env("RIGG_HOME", r"C:\rigg")
            .file(rustup, 1)
            .out(
                rustup,
                &["toolchain", "list", "-v"],
                "stable (default) C:\\rigg\\rust\\stable\r\n",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed[0].source, InstallSource::Rigg);
        assert!(same_path(
            d.active_path.as_deref().unwrap(),
            r"C:\rigg\rust\stable"
        ));
    }

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,200}") {
            let _ = parse_toolchain_list(&s);
            let _ = parse_rustc_version(&s);
            let _ = channel_of(&s);
        }

        #[test]
        fn entries_always_have_name_and_path(s in "[ -~\r\n]{0,200}") {
            for e in parse_toolchain_list(&s) {
                prop_assert!(!e.name.is_empty() && !e.path.is_empty());
            }
        }
    }
}
