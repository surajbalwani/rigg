//! Node.js: rigg-managed versions (`versions\node\*`) plus whatever is on PATH.

use super::common::{Candidate, Detection, Env, gather, is_under, make_install, same_path};
use super::host::{Host, which_all};
use super::types::{InstallKind, InstallSource, Issue, Management, Severity, ToolchainId};
use crate::detect::npm::parse_version_output;

/// Version from `node -v` (`v24.22.3`).
pub fn parse_version(out: &str) -> Option<String> {
    parse_version_output("node", out)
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
    let shims = env.rigg_path("shims");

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
    let g = gather(
        host,
        env,
        tc,
        &|_| InstallKind::Runtime,
        base,
        cands,
        &["-v"],
        &parse_version,
    );

    if g.installed.is_empty() {
        return if on_path && !g.failed.is_empty() {
            Detection::failed(format!(
                "node was found at {} but `node -v` failed or timed out",
                g.failed[0]
            ))
        } else {
            Detection::absent()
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
        title: "A Node outside rigg shadows the rigg-managed ones".into(),
        detail: format!(
            "`node` on PATH resolves to {path}, so the versions rigg installed are not used."
        ),
        fix: Some("rigg setup".into()),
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
            .with_env("PATH", format!(r"{HOME}\shims").as_str())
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
            .file(format!(r"{HOME}\shims\node.exe").as_str(), 1)
            .out(
                format!(r"{HOME}\shims\node.exe").as_str(),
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
                r"C:\Program Files\nodejs;C:\Users\me\AppData\Local\rigg\shims",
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

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,60}") {
            let _ = parse_version(&s);
            let _ = parse_default(&s);
        }
    }
}
