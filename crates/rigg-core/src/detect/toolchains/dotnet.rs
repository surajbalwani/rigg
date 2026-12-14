//! .NET: `dotnet --list-sdks`, `--list-runtimes` and `--version`.

use std::path::{Path, PathBuf};

use super::common::{Detection, Env, make_install, par_map};
use super::host::{Host, which_all};
use super::sources::classify_install;
use super::types::{InstallKind, InstalledVersion, Management, ToolchainId};
use super::version::{cmp_versions, is_prerelease};

/// One line of `--list-sdks` / `--list-runtimes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Runtime name (`Microsoft.NETCore.App`); `None` for SDK lines.
    pub name: Option<String>,
    pub version: String,
    /// The bracketed directory, `None` when the brackets are missing.
    pub dir: Option<String>,
}

fn parse_lines(out: &str, runtimes: bool) -> Vec<Entry> {
    let mut v = Vec::new();
    for raw in out.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (head, dir) = match line.find('[') {
            Some(i) => {
                let rest = &line[i + 1..];
                let dir = rest.rsplit_once(']').map_or(rest, |(d, _)| d).trim();
                (line[..i].trim(), (!dir.is_empty()).then(|| dir.to_string()))
            }
            None => (line, None),
        };
        let mut words: Vec<&str> = head.split_whitespace().collect();
        let Some(version) = words.pop() else {
            continue;
        };
        if !version.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let name = if runtimes {
            if words.is_empty() {
                continue;
            }
            Some(words.join(" "))
        } else {
            if !words.is_empty() {
                continue;
            }
            None
        };
        v.push(Entry {
            name,
            version: version.to_string(),
            dir,
        });
    }
    v
}

/// `10.0.401 [C:\Program Files\dotnet\sdk]` lines.
pub fn parse_sdks(out: &str) -> Vec<Entry> {
    parse_lines(out, false)
}

/// `Microsoft.NETCore.App 8.0.21 [C:\Program Files\dotnet\shared\Microsoft.NETCore.App]` lines.
pub fn parse_runtimes(out: &str) -> Vec<Entry> {
    parse_lines(out, true)
}

/// First non-empty line of `dotnet --version`.
pub fn parse_version(out: &str) -> Option<String> {
    let v = out.lines().map(str::trim).find(|l| !l.is_empty())?;
    v.starts_with(|c: char| c.is_ascii_digit())
        .then(|| v.to_string())
}

fn find_dotnet(host: &dyn Host, env: &Env) -> Option<PathBuf> {
    if let Some(p) = which_all(host, "dotnet").into_iter().next() {
        return Some(p);
    }
    let pf = env.program_files_dir().join("dotnet").join("dotnet.exe");
    host.is_file(&pf).then_some(pf)
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    let Some(exe) = find_dotnet(host, env) else {
        return Detection::absent();
    };
    let jobs: [&[&str]; 3] = [&["--list-sdks"], &["--list-runtimes"], &["--version"]];
    let outs = par_map(&jobs, |args| host.run(&exe, args));
    let get = |i: usize| outs[i].clone().flatten();
    let (sdks_out, rt_out, ver_out) = (get(0), get(1), get(2));
    if sdks_out.is_none() && rt_out.is_none() {
        return Detection::failed(format!(
            "dotnet was found at {} but `dotnet --list-sdks` failed or timed out",
            exe.display()
        ));
    }
    let host_dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let sctx = env.source_ctx();
    let install = |kind: InstallKind, e: &Entry, sub: Option<&str>| -> InstalledVersion {
        let path = match (&e.dir, sub) {
            (Some(d), _) => Path::new(d).join(&e.version),
            (None, Some(s)) => host_dir.join(s).join(&e.version),
            (None, None) => host_dir.clone(),
        };
        let source = classify_install(ToolchainId::Dotnet, &path.to_string_lossy(), &sctx);
        make_install(kind, &e.version, &path, source)
    };

    let mut installed: Vec<InstalledVersion> = Vec::new();
    for e in parse_sdks(sdks_out.as_ref().map_or("", |o| o.text())) {
        installed.push(install(InstallKind::Sdk, &e, Some("sdk")));
    }
    let mut seen_rt = std::collections::HashSet::new();
    for e in parse_runtimes(rt_out.as_ref().map_or("", |o| o.text())) {
        // The shared framework is what matters; ASP.NET and Desktop ride along with it.
        if e.name.as_deref() == Some("Microsoft.NETCore.App") && seen_rt.insert(e.version.clone()) {
            installed.push(install(
                InstallKind::Runtime,
                &e,
                Some("shared\\Microsoft.NETCore.App"),
            ));
        }
    }
    if installed.is_empty() {
        return Detection::absent();
    }

    let active = pick_active_sdk(
        &installed,
        ver_out
            .as_ref()
            .and_then(|o| parse_version(o.text()))
            .as_deref(),
    );
    Detection {
        management: Management::Detected,
        manager: None,
        installed,
        active_path: active,
        default_path: None,
        failure: None,
        issues: Vec::new(),
    }
}

/// The SDK `dotnet` would use: the one `--version` names, else the newest stable one.
fn pick_active_sdk(installed: &[InstalledVersion], reported: Option<&str>) -> Option<String> {
    let sdks = || installed.iter().filter(|v| v.kind == InstallKind::Sdk);
    if let Some(r) = reported
        && let Some(v) = sdks().find(|v| v.version == r)
    {
        return Some(v.path.clone());
    }
    sdks()
        .filter(|v| !is_prerelease(&v.version))
        .max_by(|a, b| cmp_versions(&a.version, &b.version))
        .or_else(|| sdks().max_by(|a, b| cmp_versions(&a.version, &b.version)))
        .map(|v| v.path.clone())
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::super::types::InstallSource;
    use super::*;
    use proptest::prelude::*;

    const SDKS: &str = include_str!("../fixtures/dev-pc-2026-11-21/dotnet-list-sdks.txt");
    const RUNTIMES: &str = include_str!("../fixtures/dev-pc-2026-11-21/dotnet-list-runtimes.txt");

    #[test]
    fn parses_the_real_sdk_list() {
        let v = parse_sdks(SDKS);
        assert_eq!(
            v,
            vec![Entry {
                name: None,
                version: "10.0.401".into(),
                dir: Some(r"C:\Program Files\dotnet\sdk".into())
            }]
        );
    }

    #[test]
    fn parses_the_real_runtime_list() {
        let v = parse_runtimes(RUNTIMES);
        assert_eq!(v.len(), 4);
        assert_eq!(v[1].name.as_deref(), Some("Microsoft.NETCore.App"));
        assert_eq!(v[1].version, "8.0.21");
        assert_eq!(
            v[1].dir.as_deref(),
            Some(r"C:\Program Files\dotnet\shared\Microsoft.NETCore.App")
        );
        assert_eq!(v[3].name.as_deref(), Some("Microsoft.WindowsDesktop.App"));
    }

    #[test]
    fn preview_versions_missing_brackets_and_noise() {
        let out = "9.0.100-preview.7.24407.12 [C:\\x\\sdk]\r\n\
                   8.0.100\r\n\
                   7.0.400 [C:\\y\\sdk\r\n\
                   No SDKs were found.\r\n\
                   \r\n\
                   10.0.100-rc.2.25502.107 []\r\n";
        let v = parse_sdks(out);
        let got: Vec<(&str, Option<&str>)> = v
            .iter()
            .map(|e| (e.version.as_str(), e.dir.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("9.0.100-preview.7.24407.12", Some(r"C:\x\sdk")),
                ("8.0.100", None),
                ("7.0.400", Some(r"C:\y\sdk")),
                ("10.0.100-rc.2.25502.107", None),
            ]
        );
    }

    #[test]
    fn empty_and_malformed_output() {
        assert!(parse_sdks("").is_empty());
        assert!(parse_sdks("\r\n  \r\n").is_empty());
        assert!(parse_runtimes("").is_empty());
        // A runtime line needs a name; an SDK line must not have one.
        assert!(parse_runtimes("8.0.21 [C:\\x]").is_empty());
        assert!(parse_sdks("Microsoft.NETCore.App 8.0.21 [C:\\x]").is_empty());
        assert!(parse_runtimes("Microsoft.NETCore.App [C:\\x]").is_empty());
        assert!(parse_sdks("[C:\\x]").is_empty());
    }

    #[test]
    fn version_output() {
        assert_eq!(parse_version("10.0.401\r\n").as_deref(), Some("10.0.401"));
        assert_eq!(parse_version("\r\n9.0.100\r\n").as_deref(), Some("9.0.100"));
        assert_eq!(parse_version(""), None);
        assert_eq!(
            parse_version("Could not execute because the application was not found"),
            None
        );
    }

    fn pc() -> FakeHost {
        let exe = r"C:\Program Files\dotnet\dotnet.exe";
        FakeHost::new()
            .with_env("PATH", r"C:\Program Files\dotnet")
            .file(exe, 1)
            .out(exe, &["--list-sdks"], SDKS)
            .out(exe, &["--list-runtimes"], RUNTIMES)
            .out(exe, &["--version"], "10.0.401\r\n")
    }

    #[test]
    fn this_pc() {
        let h = pc();
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        // One SDK plus the two distinct Microsoft.NETCore.App runtimes.
        assert_eq!(d.installed.len(), 3, "{:#?}", d.installed);
        assert!(
            d.installed
                .iter()
                .all(|v| v.source == InstallSource::DotnetInstaller)
        );
        let rt: Vec<&str> = d
            .installed
            .iter()
            .filter(|v| v.kind == InstallKind::Runtime)
            .map(|v| v.version.as_str())
            .collect();
        assert_eq!(rt, ["8.0.21", "10.0.12"]);
        assert_eq!(
            d.active_path.as_deref(),
            Some(r"C:\Program Files\dotnet\sdk\10.0.401")
        );
        assert!(
            d.installed
                .iter()
                .any(|v| v.path == r"C:\Program Files\dotnet\shared\Microsoft.NETCore.App\8.0.21")
        );
    }

    #[test]
    fn found_off_path_in_program_files() {
        let exe = r"C:\Program Files\dotnet\dotnet.exe";
        let h = FakeHost::new()
            .with_env("ProgramFiles", r"C:\Program Files")
            .file(exe, 1)
            .out(exe, &["--list-sdks"], SDKS);
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 1);
        // `--version` failed: the newest stable SDK is active.
        assert_eq!(
            d.active_path.as_deref(),
            Some(r"C:\Program Files\dotnet\sdk\10.0.401")
        );
    }

    #[test]
    fn missing_dotnet_failed_dotnet_and_empty_dotnet() {
        assert_eq!(
            detect(&FakeHost::new(), &Env::default()).management,
            Management::Absent
        );
        let h = FakeHost::new()
            .with_env("PATH", r"C:\d")
            .file(r"C:\d\dotnet.exe", 1);
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.unwrap().contains("--list-sdks"));
        let h = FakeHost::new()
            .with_env("PATH", r"C:\d")
            .file(r"C:\d\dotnet.exe", 1)
            .out(r"C:\d\dotnet.exe", &["--list-sdks"], "")
            .out(r"C:\d\dotnet.exe", &["--list-runtimes"], "");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.is_none());
    }

    #[test]
    fn user_dotnet_without_brackets_and_active_selection() {
        let exe = r"C:\Users\me\.dotnet\dotnet.exe";
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Users\me\.dotnet")
            .file(exe, 1)
            .out(
                exe,
                &["--list-sdks"],
                "9.0.100-preview.1\r\n8.0.404\r\n9.0.0 [C:\\Users\\me\\.dotnet\\sdk]\r\n",
            )
            .out(
                exe,
                &["--list-runtimes"],
                "Microsoft.NETCore.App 8.0.11\r\n",
            )
            .out(exe, &["--version"], "8.0.404\r\n");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 4);
        assert!(d.installed.iter().all(|v| v.source == InstallSource::Other));
        assert_eq!(
            d.active_path.as_deref(),
            Some(r"C:\Users\me\.dotnet\sdk\8.0.404"),
            "global.json style pin from --version wins"
        );
        let rt = d
            .installed
            .iter()
            .find(|v| v.kind == InstallKind::Runtime)
            .unwrap();
        assert_eq!(
            rt.path,
            r"C:\Users\me\.dotnet\shared\Microsoft.NETCore.App\8.0.11"
        );
    }

    #[test]
    fn newest_stable_beats_a_newer_preview_when_no_version_is_reported() {
        let mk = |v: &str| make_install(InstallKind::Sdk, v, Path::new(v), InstallSource::Other);
        let i = vec![mk("10.0.100-rc.1"), mk("9.0.300"), mk("9.0.100")];
        assert_eq!(pick_active_sdk(&i, None).as_deref(), Some("9.0.300"));
        assert_eq!(
            pick_active_sdk(&i, Some("1.0.0")).as_deref(),
            Some("9.0.300")
        );
        let only_pre = vec![mk("10.0.100-rc.1")];
        assert_eq!(
            pick_active_sdk(&only_pre, None).as_deref(),
            Some("10.0.100-rc.1")
        );
        assert_eq!(pick_active_sdk(&[], None), None);
    }

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,200}") {
            let _ = parse_sdks(&s);
            let _ = parse_runtimes(&s);
            let _ = parse_version(&s);
        }

        #[test]
        fn every_parsed_version_starts_with_a_digit(a in "[0-9][0-9.a-z-]{0,10}", d in "[A-Za-z:\\\\ ]{0,20}") {
            let line = format!("{a} [{d}]");
            for e in parse_sdks(&line) {
                prop_assert!(e.version.starts_with(|c: char| c.is_ascii_digit()));
            }
        }
    }
}
