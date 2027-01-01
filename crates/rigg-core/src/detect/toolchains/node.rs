//! Node.js: rigg-managed versions (`versions\node\*`) plus whatever is on PATH.

use super::common::{Candidate, Detection, Env, gather, is_under, make_install, same_path};
use super::host::{Host, which_all};
use super::types::{InstallKind, InstallSource, Issue, Management, Severity, ToolchainId};
use crate::detect::npm::parse_version_output;
use crate::movein::roots::{self, Folders};

/// Version from `node -v` (`v24.22.3`).
pub fn parse_version(out: &str) -> Option<String> {
    // An error message is not a version.
    parse_version_output("node", out).filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// `[defaults] node = "24.1.0"` from rigg's `config.toml`.
pub fn parse_default(config: &str) -> Option<String> {
    let t: toml::Table = toml::from_str(config).ok()?;
    t.get("defaults")?
        .as_table()?
        .get("node")?
        .as_str()
        .map(str::to_string)
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    let tc = ToolchainId::Node;
    let versions_root = env.rigg_path("versions").map(|p| p.join("node"));
    let shims = env.rigg_path(crate::paths::SHIMS_DIR_NAME);

    let mut base = Vec::new();
    if let Some(root) = &versions_root {
        for dir in host.list_dirs(root) {
            let exe = dir.join("node.exe");
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !name.is_empty() && host.is_file(&exe) {
                base.push(make_install(
                    InstallKind::Runtime,
                    name.trim_start_matches('v'),
                    &exe,
                    InstallSource::Rigg,
                ));
            }
        }
    }

    // Every version a manager keeps, not only the one it has put on PATH.
    let folders = Folders {
        env: &|k| host.env(k),
        list: &|p| host.list_dirs(p),
        is_file: &|p| host.is_file(p),
        nvm: &host.nvm_settings(),
    };
    let managed: Vec<_> = roots::MANAGERS
        .iter()
        .filter_map(|&source| Some((source, roots::find(source, &folders)?.1)))
        .flat_map(|(source, dirs)| dirs.into_iter().map(move |d| (source, d)))
        .collect();

    let hits = which_all(host, "node");
    let on_path = !hits.is_empty();
    let cands: Vec<Candidate> = hits
        .into_iter()
        .map(|p| Candidate {
            stub: shims.as_deref().is_some_and(|s| is_under(&p, s)),
            path: p,
            eligible: true,
        })
        .collect();
    let mut g = gather(
        host,
        env,
        tc,
        &|_| InstallKind::Runtime,
        base,
        cands,
        &["-v"],
        &parse_version,
    );
    // A version already listed through PATH (a manager's link) is not listed twice.
    for (source, found) in managed {
        let Some(version) = found.version else {
            continue;
        };
        if !g
            .installed
            .iter()
            .any(|i| i.version == version && i.source == source)
        {
            g.installed.push(make_install(
                InstallKind::Runtime,
                &version,
                &found.dir.join("node.exe"),
                source,
            ));
        }
    }

    if g.installed.is_empty() {
        // rigg's own `node` has nothing to run until rigg has a version: that is no failure.
        let ours = |p: &str| {
            shims
                .as_deref()
                .is_some_and(|s| is_under(std::path::Path::new(p), s))
        };
        return match g.failed.iter().find(|p| !ours(p)) {
            Some(path) if on_path => Detection::failed(format!(
                "node was found at {path} but `node -v` failed or timed out"
            )),
            _ => Detection::absent(),
        };
    }

    // Nothing on PATH: fall back to the version rigg itself would run (config default).
    let mut active = g.active;
    if active.is_none()
        && let Some(cfg) = env.rigg_path("config.toml")
        && let Some(spec) = host.read_to_string(&cfg).and_then(|t| parse_default(&t))
    {
        let versions: Vec<String> = g.installed.iter().map(|v| v.version.clone()).collect();
        if let Some(v) = crate::resolve::match_installed(&spec, &versions) {
            active = g
                .installed
                .iter()
                .find(|i| i.version == v && i.source == InstallSource::Rigg)
                .map(|i| i.path.clone());
        }
    }

    let mut issues = Vec::new();
    let has_rigg = g.installed.iter().any(|v| v.source == InstallSource::Rigg);
    if has_rigg
        && let Some(a) = &active
        && let Some(entry) = g.installed.iter().find(|v| same_path(&v.path, a))
        && entry.source != InstallSource::Rigg
    {
        issues.push(shadow_issue(&entry.path));
    }

    Detection {
        management: Management::Managed,
        manager: None,
        installed: g.installed,
        active_path: active,
        default_path: None,
        failure: None,
        issues,
    }
}

fn shadow_issue(path: &str) -> Issue {
    Issue {
        id: "node.shadows-rigg".into(),
        severity: Severity::Warn,
        toolchain: ToolchainId::Node,
        title: "Windows is using another Node.js, not the one in rigg".into(),
        detail: format!(
            "`node` on PATH resolves to {path}, so the versions rigg installed are not used."
        ),
        fix: Some("rigg doctor".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::*;
    use proptest::prelude::*;

    const HOME: &str = r"C:\Users\me\AppData\Local\rigg";

    fn base() -> FakeHost {
        FakeHost::new().with_env("RIGG_HOME", HOME)
    }

    #[test]
    fn parses_node_v() {
        assert_eq!(parse_version("v24.22.3\r\n").as_deref(), Some("24.22.3"));
        assert_eq!(parse_version("26.13.1").as_deref(), Some("26.13.1"));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("  \r\n"), None);
    }

    #[test]
    fn parses_the_rigg_default() {
        assert_eq!(
            parse_default("[defaults]\nnode = \"24.1.0\"\n").as_deref(),
            Some("24.1.0")
        );
        assert_eq!(parse_default("[defaults]\npython = \"3\"\n"), None);
        assert_eq!(parse_default("not = [toml"), None);
        assert_eq!(parse_default("defaults = 3"), None);
        assert_eq!(parse_default(""), None);
    }

    #[test]
    fn nothing_found_is_absent_without_a_failure() {
        let d = detect(&base(), &Env::load(&base()));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.is_none() && d.installed.is_empty());
    }

    #[test]
    fn a_path_node_is_managed_and_active() {
        let h = base()
            .with_env("PATH", r"C:\Program Files\nodejs")
            .file(r"C:\Program Files\nodejs\node.exe", 10)
            .out(r"C:\Program Files\nodejs\node.exe", &["-v"], "v24.22.3\r\n");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Managed);
        assert_eq!(d.installed.len(), 1);
        assert_eq!(d.installed[0].source, InstallSource::NodeInstaller);
        assert_eq!(d.installed[0].kind, InstallKind::Runtime);
        assert_eq!(
            d.active_path.as_deref(),
            Some(r"C:\Program Files\nodejs\node.exe")
        );
        assert!(d.issues.is_empty());
    }

    #[test]
    fn rigg_installs_are_listed_and_the_shim_resolves_to_one() {
        let h = base()
            .with_env("PATH", format!(r"{HOME}\bin").as_str())
            .dir(
                format!(r"{HOME}\versions\node").as_str(),
                &["24.12.0", "22.12.0", "junk"],
            )
            .file(
                format!(r"{HOME}\versions\node\24.12.0\node.exe").as_str(),
                1,
            )
            .file(
                format!(r"{HOME}\versions\node\22.12.0\node.exe").as_str(),
                1,
            )
            .file(format!(r"{HOME}\bin\node.exe").as_str(), 1)
            .out(
                format!(r"{HOME}\bin\node.exe").as_str(),
                &["-v"],
                "v22.12.0",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 2, "the shim itself is not an install");
        assert!(d.installed.iter().all(|v| v.source == InstallSource::Rigg));
        assert_eq!(
            d.active_path.as_deref(),
            Some(format!(r"{HOME}\versions\node\22.12.0\node.exe").as_str())
        );
        assert!(d.issues.is_empty());
    }

    #[test]
    fn a_foreign_node_first_on_path_shadows_rigg() {
        let h = base()
            .with_env(
                "PATH",
                r"C:\Program Files\nodejs;C:\Users\me\AppData\Local\rigg\bin",
            )
            .dir(format!(r"{HOME}\versions\node").as_str(), &["24.12.0"])
            .file(
                format!(r"{HOME}\versions\node\24.12.0\node.exe").as_str(),
                1,
            )
            .file(r"C:\Program Files\nodejs\node.exe", 1)
            .out(r"C:\Program Files\nodejs\node.exe", &["-v"], "v20.1.0");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 2);
        assert_eq!(d.issues.len(), 1);
        assert_eq!(d.issues[0].id, "node.shadows-rigg");
        // Setup may be done already; only Doctor knows what helps.
        assert_eq!(d.issues[0].fix.as_deref(), Some("rigg doctor"));
        assert_eq!(d.issues[0].severity, Severity::Warn);
    }

    #[test]
    fn without_a_path_node_the_config_default_is_active() {
        let h = base()
            .dir(
                format!(r"{HOME}\versions\node").as_str(),
                &["24.12.0", "22.12.0"],
            )
            .file(
                format!(r"{HOME}\versions\node\24.12.0\node.exe").as_str(),
                1,
            )
            .file(
                format!(r"{HOME}\versions\node\22.12.0\node.exe").as_str(),
                1,
            )
            .text(
                format!(r"{HOME}\config.toml").as_str(),
                "[defaults]\nnode = \"22\"\n",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(
            d.active_path.as_deref(),
            Some(format!(r"{HOME}\versions\node\22.12.0\node.exe").as_str())
        );
        // No default configured: nothing is active.
        let h = base()
            .dir(format!(r"{HOME}\versions\node").as_str(), &["24.12.0"])
            .file(
                format!(r"{HOME}\versions\node\24.12.0\node.exe").as_str(),
                1,
            );
        assert!(detect(&h, &Env::load(&h)).active_path.is_none());
    }

    #[test]
    fn a_node_that_cannot_be_queried_is_a_failure() {
        let h = base().with_env("PATH", r"C:\n").file(r"C:\n\node.exe", 1); // no canned `-v` output: spawn fails
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.unwrap().contains(r"C:\n\node.exe"));
    }

    /// What rigg's own `node` prints while rigg has no version to run.
    const NO_VERSION: &str = "rigg: no Node.js version is set.\r\n";

    #[test]
    fn an_error_message_is_not_a_version() {
        assert_eq!(parse_version(NO_VERSION), None);
        assert_eq!(parse_version("node: not found"), None);
    }

    #[test]
    fn rigg_with_no_version_yet_is_absent_and_not_a_failure() {
        let shim = format!(r"{HOME}\bin\node.exe");
        let h = base()
            .with_env("PATH", format!(r"{HOME}\bin").as_str())
            .file(&shim, 1)
            .err(&shim, &["-v"], NO_VERSION);
        let d = detect(&h, &Env::load(&h));
        assert!(d.installed.is_empty(), "{:?}", d.installed);
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.is_none(), "{:?}", d.failure);
    }

    #[test]
    fn a_path_entry_inside_the_rigg_versions_dir_is_not_double_counted() {
        let exe = format!(r"{HOME}\versions\node\24.12.0\node.exe");
        let h = base()
            .with_env("PATH", format!(r"{HOME}\versions\node\24.12.0").as_str())
            .dir(format!(r"{HOME}\versions\node").as_str(), &["24.12.0"])
            .file(&exe, 1)
            .out(&exe, &["-v"], "v24.12.0");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 1);
        assert_eq!(d.active_path.as_deref(), Some(exe.as_str()));
    }

    fn versions(d: &Detection) -> Vec<(String, InstallSource)> {
        d.installed
            .iter()
            .map(|v| (v.version.clone(), v.source))
            .collect()
    }

    #[test]
    fn every_version_of_a_manager_is_listed_and_not_only_the_one_on_path() {
        let h = base()
            .with_env("NVM_HOME", r"C:\Users\me\AppData\Roaming\nvm")
            .with_env("NVM_SYMLINK", r"C:\nvm4w\nodejs")
            .with_env("APPDATA", r"C:\Users\me\AppData\Roaming")
            .with_env("PATH", r"C:\nvm4w\nodejs")
            .dir(
                r"C:\Users\me\AppData\Roaming\nvm",
                &["v20.1.0", "v22.2.0", "vjunk", "temp"],
            )
            .file(r"C:\Users\me\AppData\Roaming\nvm\v20.1.0\node.exe", 1)
            .file(r"C:\Users\me\AppData\Roaming\nvm\v22.2.0\node.exe", 1)
            .file(r"C:\nvm4w\nodejs\node.exe", 1)
            .out(r"C:\nvm4w\nodejs\node.exe", &["-v"], "v22.2.0")
            // fnm in its default place, Volta where its variable says.
            .dir(
                r"C:\Users\me\AppData\Roaming\fnm\node-versions",
                &["v18.0.0"],
            )
            .file(
                r"C:\Users\me\AppData\Roaming\fnm\node-versions\v18.0.0\installation\node.exe",
                1,
            )
            .with_env("VOLTA_HOME", r"D:\volta")
            .dir(r"D:\volta\tools\image\node", &["16.20.2"])
            .file(r"D:\volta\tools\image\node\16.20.2\node.exe", 1);
        let d = detect(&h, &Env::load(&h));
        let mut got = versions(&d);
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            got,
            [
                ("16.20.2".to_string(), InstallSource::Volta),
                ("18.0.0".to_string(), InstallSource::Fnm),
                ("20.1.0".to_string(), InstallSource::NvmWindows),
                ("22.2.0".to_string(), InstallSource::NvmWindows),
            ]
        );
        assert_eq!(d.active_path.as_deref(), Some(r"C:\nvm4w\nodejs\node.exe"));
    }

    #[test]
    fn nvm_2_lists_every_version_it_keeps() {
        const ROOT: &str = r"C:\Users\me\AppData\Local\Author Software\nvm";
        let mut h = FakeHost::new()
            .with_env("NVM_HOME", ROOT)
            .with_env("PATH", &format!(r"{ROOT};{ROOT}\.nodejs"))
            .file(&format!(r"{ROOT}\proxy.exe"), 1)
            .file(&format!(r"{ROOT}\.nodejs\node.exe"), 1)
            .out(&format!(r"{ROOT}\.nodejs\node.exe"), &["-v"], "v22.2.0")
            .dir(&format!(r"{ROOT}\installs"), &["v20.1.0", "v22.2.0"])
            .file(&format!(r"{ROOT}\installs\v20.1.0\node.exe"), 1)
            .file(&format!(r"{ROOT}\installs\v22.2.0\node.exe"), 1)
            .dir(r"D:\nodes", &["v18.0.0"])
            .file(r"D:\nodes\v18.0.0\node.exe", 1);
        h.nvm.install_root = Some(r"D:\nodes".into());
        let d = detect(&h, &Env::load(&h));
        let mut got = versions(&d);
        got.sort_by(|a, b| a.0.cmp(&b.0));
        let nvm = |v: &str| (v.to_string(), InstallSource::NvmWindows);
        assert_eq!(got, [nvm("18.0.0"), nvm("20.1.0"), nvm("22.2.0")]);
    }

    #[test]
    fn manager_versions_are_listed_even_with_no_node_on_path() {
        let h = base()
            .with_env("LOCALAPPDATA", r"C:\Users\me\AppData\Local")
            .dir(r"C:\Users\me\AppData\Local\nvm", &["v20.1.0"])
            .file(r"C:\Users\me\AppData\Local\nvm\v20.1.0\node.exe", 1);
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Managed);
        assert_eq!(versions(&d).len(), 1);
        assert!(d.active_path.is_none());
    }

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,60}") {
            let _ = parse_version(&s);
            let _ = parse_default(&s);
        }
    }
}
