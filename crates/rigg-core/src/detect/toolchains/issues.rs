//! Issue rules (`docs/api/toolchains.md`, "Issues to raise"), as pure functions over a
//! finished [`Toolchain`]. Detector-specific issues (Store alias, PATH shadowing) are raised
//! by their detectors; everything derivable from the report itself lives here.

use std::collections::BTreeMap;

use super::types::{
    InstallKind, InstallSource, InstalledVersion, Issue, Phase, Severity, Toolchain, ToolchainId,
};

/// Short product name for sentences.
fn short(tc: ToolchainId) -> &'static str {
    match tc {
        ToolchainId::Dotnet => ".NET",
        other => other.display_name(),
    }
}

fn kind_word(k: InstallKind) -> &'static str {
    match k {
        InstallKind::Sdk => "SDK ",
        InstallKind::Runtime => "runtime ",
        InstallKind::Interpreter => "",
        InstallKind::Toolchain => "toolchain ",
    }
}

/// Human name of an install source.
pub fn source_label(s: InstallSource) -> &'static str {
    match s {
        InstallSource::Rigg => "rigg",
        InstallSource::NodeInstaller => "the Node.js installer",
        InstallSource::NvmWindows => "nvm-windows",
        InstallSource::Fnm => "fnm",
        InstallSource::Volta => "Volta",
        InstallSource::DotnetInstaller => "the .NET installer",
        InstallSource::VisualStudio => "Visual Studio",
        InstallSource::PythonOrg => "python.org",
        InstallSource::PyLauncher => "the py launcher",
        InstallSource::Uv => "uv",
        InstallSource::PyenvWin => "pyenv-win",
        InstallSource::Conda => "conda",
        InstallSource::MicrosoftStore => "the Microsoft Store",
        InstallSource::Rustup => "rustup",
        InstallSource::Chocolatey => "Chocolatey",
        InstallSource::Scoop => "Scoop",
        InstallSource::Winget => "winget",
        InstallSource::Other => "another installer",
    }
}

fn eol_issue(tc: ToolchainId, v: &InstalledVersion) -> Issue {
    let date = v.eol_date.as_deref().unwrap_or("an earlier date");
    let what = format!("{} {}{}", short(tc), kind_word(v.kind), v.version);
    let (id, severity, detail) = if v.is_default {
        (
            format!("{}.eol-default", tc.id()),
            Severity::Error,
            format!(
                "{what} is the one you run by default. Support ended on {date}, so it no longer gets security fixes."
            ),
        )
    } else {
        (
            format!("{}.eol-installed.{}", tc.id(), v.version),
            Severity::Warn,
            format!(
                "{what} is installed at {}. Support ended on {date}, so it no longer gets security fixes.",
                v.path
            ),
        )
    };
    Issue {
        id,
        severity,
        toolchain: tc,
        title: format!("{what} reached end of life on {date}"),
        detail,
        fix: Some(format!(
            "Install a supported {} version, then remove {}",
            short(tc),
            v.version
        )),
    }
}

/// Raise every rule-based issue for `t` (installs and pins must already carry their phase).
pub fn raise(t: &Toolchain) -> Vec<Issue> {
    let tc = t.id;
    let mut out = Vec::new();

    // 1. End-of-life versions: the default one, and any other installed one.
    for v in t.installed.iter().filter(|v| v.phase == Phase::Eol) {
        out.push(eol_issue(tc, v));
    }

    // 2. Project pins.
    for pin in &t.pins {
        match &pin.resolved {
            None => out.push(Issue {
                id: format!("{}.pin-unresolved:{}", tc.id(), pin.project_path),
                severity: Severity::Warn,
                toolchain: tc,
                title: format!(
                    "{} asks for {} {}, which is not installed",
                    pin.project_path,
                    short(tc),
                    pin.spec
                ),
                detail: format!(
                    "{} in {} pins {}, but nothing installed satisfies it.",
                    pin.file, pin.project_path, pin.spec
                ),
                fix: Some(match tc {
                    ToolchainId::Node => format!("rigg install node {}", pin.spec),
                    _ => format!("Install {} {}", short(tc), pin.spec),
                }),
            }),
            Some(r) => {
                if let Some(v) = t
                    .installed
                    .iter()
                    .find(|v| &v.version == r && v.phase == Phase::Eol)
                {
                    out.push(Issue {
                        id: format!("{}.eol-pinned:{}", tc.id(), pin.project_path),
                        severity: Severity::Warn,
                        toolchain: tc,
                        title: format!(
                            "{} is pinned to {} {}, which reached end of life",
                            pin.project_path,
                            short(tc),
                            v.version
                        ),
                        detail: format!(
                            "{} in {} resolves to {}, unsupported since {}.",
                            pin.file,
                            pin.project_path,
                            v.version,
                            v.eol_date.as_deref().unwrap_or("an earlier date")
                        ),
                        fix: Some(format!("Update {} to a supported version", pin.file)),
                    });
                }
            }
        }
    }

    // 3. The same toolchain from more than one source.
    let mut by_source: BTreeMap<&'static str, Vec<&InstalledVersion>> = BTreeMap::new();
    for v in t
        .installed
        .iter()
        .filter(|v| v.source != InstallSource::PyLauncher)
    {
        by_source.entry(source_label(v.source)).or_default().push(v);
    }
    if by_source.len() > 1 {
        let parts: Vec<String> = by_source
            .iter()
            .map(|(label, vs)| {
                let list: Vec<&str> = vs.iter().map(|v| v.version.as_str()).collect();
                format!("{label} ({})", list.join(", "))
            })
            .collect();
        let labels: Vec<&str> = by_source.keys().copied().collect();
        let has_rigg = t.installed.iter().any(|v| v.source == InstallSource::Rigg);
        out.push(Issue {
            id: format!("{}.multiple-sources", tc.id()),
            severity: if has_rigg {
                Severity::Info
            } else {
                Severity::Warn
            },
            toolchain: tc,
            title: format!(
                "{} is installed from {} sources: {}",
                short(tc),
                by_source.len(),
                labels.join(" and ")
            ),
            detail: format!(
                "{}. Mixed sources make it unclear which copy updates and which one runs.",
                parts.join("; ")
            ),
            fix: Some("Keep one source and uninstall the others".into()),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::super::types::{Management, ProjectPin};
    use super::*;
    use proptest::prelude::*;

    fn iv(
        version: &str,
        kind: InstallKind,
        source: InstallSource,
        phase: Phase,
        default: bool,
    ) -> InstalledVersion {
        InstalledVersion {
            version: version.into(),
            kind,
            path: format!(r"C:\x\{version}"),
            source,
            is_default: default,
            phase,
            eol_date: (phase == Phase::Eol).then(|| "2026-11-10".to_string()),
            size_bytes: None,
        }
    }

    fn tc(id: ToolchainId, installed: Vec<InstalledVersion>, pins: Vec<ProjectPin>) -> Toolchain {
        Toolchain {
            id,
            name: id.display_name().into(),
            management: Management::Detected,
            manager: None,
            active: None,
            installed,
            lines: vec![],
            pins,
            issues: vec![],
            configured_default: None,
        }
    }

    fn pin(spec: &str, resolved: Option<&str>) -> ProjectPin {
        ProjectPin {
            project_path: r"C:\code\api".into(),
            file: ".nvmrc".into(),
            spec: spec.into(),
            resolved: resolved.map(str::to_string),
        }
    }

    #[test]
    fn an_eol_runtime_is_a_warning_with_its_date() {
        let t = tc(
            ToolchainId::Dotnet,
            vec![
                iv(
                    "10.0.401",
                    InstallKind::Sdk,
                    InstallSource::DotnetInstaller,
                    Phase::Active,
                    true,
                ),
                iv(
                    "8.0.21",
                    InstallKind::Runtime,
                    InstallSource::DotnetInstaller,
                    Phase::Eol,
                    false,
                ),
            ],
            vec![],
        );
        let issues = raise(&t);
        assert_eq!(issues.len(), 1);
        let i = &issues[0];
        assert_eq!(i.id, "dotnet.eol-installed.8.0.21");
        assert_eq!(i.severity, Severity::Warn);
        assert!(
            i.title.contains(".NET runtime 8.0.21") && i.title.contains("2026-11-10"),
            "{}",
            i.title
        );
        assert_eq!(i.toolchain, ToolchainId::Dotnet);
        assert!(i.fix.is_some());
    }

    #[test]
    fn an_eol_default_is_an_error() {
        let t = tc(
            ToolchainId::Python,
            vec![iv(
                "3.10.11",
                InstallKind::Interpreter,
                InstallSource::PythonOrg,
                Phase::Eol,
                true,
            )],
            vec![],
        );
        let issues = raise(&t);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].id, "python.eol-default");
        assert_eq!(issues[0].severity, Severity::Error);
        assert!(issues[0].detail.contains("by default"));
    }

    #[test]
    fn supported_versions_raise_nothing() {
        let t = tc(
            ToolchainId::Node,
            vec![
                iv(
                    "24.1.0",
                    InstallKind::Runtime,
                    InstallSource::NodeInstaller,
                    Phase::Active,
                    true,
                ),
                iv(
                    "26.0.0",
                    InstallKind::Runtime,
                    InstallSource::NodeInstaller,
                    Phase::Unknown,
                    false,
                ),
            ],
            vec![],
        );
        assert!(raise(&t).is_empty());
    }

    #[test]
    fn multiple_sources_names_them_and_their_versions() {
        let t = tc(
            ToolchainId::Python,
            vec![
                iv(
                    "3.12.10",
                    InstallKind::Interpreter,
                    InstallSource::PythonOrg,
                    Phase::Maintenance,
                    true,
                ),
                iv(
                    "3.14.7",
                    InstallKind::Interpreter,
                    InstallSource::Uv,
                    Phase::Active,
                    false,
                ),
            ],
            vec![],
        );
        let issues = raise(&t);
        assert_eq!(issues.len(), 1);
        let i = &issues[0];
        assert_eq!(i.id, "python.multiple-sources");
        assert_eq!(i.severity, Severity::Warn);
        assert!(
            i.title.contains("python.org") && i.title.contains("uv"),
            "{}",
            i.title
        );
        assert!(i.detail.contains("3.12.10") && i.detail.contains("3.14.7"));
    }

    #[test]
    fn one_source_or_only_the_launcher_is_fine() {
        let t = tc(
            ToolchainId::Python,
            vec![
                iv(
                    "3.12.10",
                    InstallKind::Interpreter,
                    InstallSource::PythonOrg,
                    Phase::Unknown,
                    true,
                ),
                iv(
                    "3.11.9",
                    InstallKind::Interpreter,
                    InstallSource::PythonOrg,
                    Phase::Unknown,
                    false,
                ),
                iv(
                    "3.9",
                    InstallKind::Interpreter,
                    InstallSource::PyLauncher,
                    Phase::Unknown,
                    false,
                ),
            ],
            vec![],
        );
        assert!(raise(&t).is_empty());
    }

    #[test]
    fn rigg_next_to_another_source_is_only_informational() {
        let t = tc(
            ToolchainId::Node,
            vec![
                iv(
                    "24.1.0",
                    InstallKind::Runtime,
                    InstallSource::Rigg,
                    Phase::Unknown,
                    false,
                ),
                iv(
                    "20.1.0",
                    InstallKind::Runtime,
                    InstallSource::NodeInstaller,
                    Phase::Unknown,
                    true,
                ),
            ],
            vec![],
        );
        let issues = raise(&t);
        assert_eq!(issues[0].id, "node.multiple-sources");
        assert_eq!(issues[0].severity, Severity::Info);
    }

    #[test]
    fn a_pin_that_resolves_to_nothing_is_a_warning_with_a_fix() {
        let t = tc(ToolchainId::Node, vec![], vec![pin("24", None)]);
        let issues = raise(&t);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].id, r"node.pin-unresolved:C:\code\api");
        assert_eq!(issues[0].severity, Severity::Warn);
        assert_eq!(issues[0].fix.as_deref(), Some("rigg install node 24"));
        let t = tc(ToolchainId::Python, vec![], vec![pin("3.13", None)]);
        assert_eq!(raise(&t)[0].fix.as_deref(), Some("Install Python 3.13"));
    }

    #[test]
    fn a_pin_that_resolves_to_an_eol_version_is_flagged() {
        let t = tc(
            ToolchainId::Node,
            vec![iv(
                "18.20.0",
                InstallKind::Runtime,
                InstallSource::Rigg,
                Phase::Eol,
                false,
            )],
            vec![pin("18", Some("18.20.0")), pin("20", Some("20.0.0"))],
        );
        let ids: Vec<String> = raise(&t).into_iter().map(|i| i.id).collect();
        assert!(ids.contains(&"node.eol-installed.18.20.0".to_string()));
        assert!(ids.contains(&r"node.eol-pinned:C:\code\api".to_string()));
        assert_eq!(
            ids.len(),
            2,
            "the second pin resolves to nothing known, which is not EOL"
        );
    }

    #[test]
    fn labels_cover_every_source() {
        use InstallSource::*;
        for s in [
            Rigg,
            NodeInstaller,
            NvmWindows,
            Fnm,
            Volta,
            DotnetInstaller,
            VisualStudio,
            PythonOrg,
            PyLauncher,
            Uv,
            PyenvWin,
            Conda,
            MicrosoftStore,
            Rustup,
            Chocolatey,
            Scoop,
            Winget,
            Other,
        ] {
            assert!(!source_label(s).is_empty());
        }
        for k in [
            InstallKind::Sdk,
            InstallKind::Runtime,
            InstallKind::Interpreter,
            InstallKind::Toolchain,
        ] {
            let _ = kind_word(k);
        }
    }

    proptest! {
        #[test]
        fn rules_never_panic(
            versions in proptest::collection::vec("[0-9a-z._-]{0,10}", 0..6),
            srcs in proptest::collection::vec(0usize..4, 6),
            spec in "\\PC{0,10}",
            resolved in proptest::option::of("[0-9.]{0,6}"),
        ) {
            let sources = [InstallSource::Rigg, InstallSource::Uv, InstallSource::Other, InstallSource::PyLauncher];
            let installed: Vec<InstalledVersion> = versions
                .iter()
                .enumerate()
                .map(|(i, v)| iv(v, InstallKind::Runtime, sources[srcs[i]], if i % 2 == 0 { Phase::Eol } else { Phase::Active }, i == 0))
                .collect();
            let t = tc(ToolchainId::Node, installed, vec![pin(&spec, resolved.as_deref())]);
            let _ = raise(&t);
        }
    }
}
