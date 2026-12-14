//! Multi-toolchain detection (`docs/api/toolchains.md`): one detector per toolchain, a shared
//! assembly step (lifecycle phases, ordering, issues) and the `scan_toolchains` entry point.
//!
//! Every detector works against the [`Host`] trait, so tests feed it captured command output
//! and never spawn a real tool.

mod bun;
mod common;
mod deno;
mod dotnet;
mod go;
mod host;
mod issues;
mod java;
pub mod lifecycle;
mod node;
mod python;
mod rust;
mod sources;
mod types;
mod version;

use std::cmp::Ordering;
use std::time::Instant;

#[cfg(test)]
pub(crate) use host::testutil;
pub use host::{Cmd, Host, RealHost, which_all};
pub use issues::source_label;
pub use sources::{SourceCtx, classify_install};
pub use types::{
    InstallKind, InstallSource, InstalledVersion, Issue, Management, Phase, PhaseSpan, ProjectPin,
    ReleaseLine, Severity, Toolchain, ToolchainId, ToolchainsReport,
};
pub use version::cmp_versions;

pub(crate) use common::Env;

use common::{Detection, info_issue, same_path};
use lifecycle::LifecycleData;

fn run_detector(id: ToolchainId, host: &dyn Host, env: &Env) -> Detection {
    match id {
        ToolchainId::Node => node::detect(host, env),
        ToolchainId::Dotnet => dotnet::detect(host, env),
        ToolchainId::Python => python::detect(host, env),
        ToolchainId::Java => java::detect(host, env),
        ToolchainId::Go => go::detect(host, env),
        ToolchainId::Rust => rust::detect(host, env),
        ToolchainId::Bun => bun::detect(host, env),
        ToolchainId::Deno => deno::detect(host, env),
    }
}

fn kind_rank(k: InstallKind) -> u8 {
    match k {
        InstallKind::Sdk => 0,
        InstallKind::Runtime => 1,
        InstallKind::Interpreter => 2,
        InstallKind::Toolchain => 3,
    }
}

fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Error => 0,
        Severity::Warn => 1,
        Severity::Info => 2,
    }
}

/// Rust has no lifecycle schedule: its lines are the installed channels.
fn rust_lines(installed: &[InstalledVersion]) -> Vec<ReleaseLine> {
    let mut lines: Vec<ReleaseLine> = Vec::new();
    for v in installed {
        let name = std::path::Path::new(&v.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let channel = rust::channel_of(&name);
        if channel.is_empty() || lines.iter().any(|l| l.id == channel) {
            continue;
        }
        lines.push(ReleaseLine {
            label: format!("Rust {channel}"),
            id: channel,
            codename: None,
            phases: Vec::new(),
            latest: v
                .version
                .starts_with(|c: char| c.is_ascii_digit())
                .then(|| v.version.clone()),
        });
    }
    lines
}

/// Turn one detector's findings into the contract's [`Toolchain`].
pub(crate) fn assemble(
    id: ToolchainId,
    det: Detection,
    lifecycle: Option<&LifecycleData>,
    today: &str,
) -> Toolchain {
    let mut issues = det.issues;
    let mut management = det.management;
    let mut installed = det.installed;
    if let Some(msg) = &det.failure {
        management = Management::Absent;
        installed.clear();
        issues.push(info_issue(
            id,
            &format!("{}.detect-failed", id.id()),
            format!("Could not read {}", id.display_name()),
            msg.clone(),
        ));
    }

    installed.sort_by(|a, b| match kind_rank(a.kind).cmp(&kind_rank(b.kind)) {
        Ordering::Equal => cmp_versions(&b.version, &a.version),
        o => o,
    });

    let default_path = det.default_path.clone().or_else(|| det.active_path.clone());
    let mut default_marked = false;
    for v in &mut installed {
        if !default_marked
            && default_path
                .as_deref()
                .is_some_and(|d| same_path(d, &v.path))
        {
            v.is_default = true;
            default_marked = true;
        }
        if let Some(data) = lifecycle
            && let Some(line_id) = lifecycle::line_id(id, &v.version)
            && let Some(line) = data.lines.iter().find(|l| l.id == line_id)
        {
            v.phase = lifecycle::phase_on(line, today);
            v.eol_date = lifecycle::eol_date(line);
        }
    }

    let active = det
        .active_path
        .as_deref()
        .and_then(|a| installed.iter().find(|v| same_path(&v.path, a)))
        .cloned();

    let lines = if installed.is_empty() {
        Vec::new()
    } else if id == ToolchainId::Rust {
        rust_lines(&installed)
    } else {
        lifecycle.map(|d| d.lines.clone()).unwrap_or_default()
    };

    let mut t = Toolchain {
        id,
        name: id.display_name().to_string(),
        management,
        manager: det.manager,
        active,
        installed,
        lines,
        pins: Vec::new(),
        issues: Vec::new(),
        configured_default: None,
    };
    issues.extend(issues::raise(&t));
    issues.sort_by_key(|i| severity_rank(i.severity));
    t.issues = issues;
    t
}

/// Scan every toolchain through `host`, as of `today` (ISO date).
pub fn scan_with(host: &dyn Host, today: &str) -> ToolchainsReport {
    let start = Instant::now();
    let env = Env::load(host);
    let cache = env.rigg_path("cache").map(|c| c.join("lifecycle"));

    let detections: Vec<Detection> = std::thread::scope(|s| {
        let handles: Vec<_> = ToolchainId::ALL
            .iter()
            .map(|&id| {
                let env = &env;
                s.spawn(move || run_detector(id, host, env))
            })
            .collect();
        handles
            .into_iter()
            .zip(ToolchainId::ALL)
            .map(|(h, id)| {
                h.join().unwrap_or_else(|_| {
                    Detection::failed(format!("the {} detector crashed", id.id()))
                })
            })
            .collect()
    });

    let toolchains = ToolchainId::ALL
        .iter()
        .zip(detections)
        .map(|(&id, det)| {
            let data = lifecycle::load(host, id, cache.as_deref());
            let mut t = assemble(id, det, data.as_ref(), today);
            if id == ToolchainId::Node {
                t.configured_default = env.rigg_path("config.toml").and_then(|p| {
                    crate::config::get_default(&p, crate::Tool::Node)
                        .ok()
                        .flatten()
                });
            }
            t
        })
        .collect();

    ToolchainsReport {
        scan_dir: host.cwd().to_string_lossy().into_owned(),
        toolchains,
        scanned_ms: start.elapsed().as_millis() as u64,
    }
}

/// Scan this machine. Local only (no network); target under 3 s.
pub fn scan_toolchains() -> crate::Result<ToolchainsReport> {
    Ok(scan_with(&RealHost, &lifecycle::today()))
}

#[cfg(test)]
mod tests {
    use super::host::testutil::FakeHost;
    use super::*;

    const SDKS: &str = include_str!("../fixtures/dev-pc-2026-11-21/dotnet-list-sdks.txt");
    const RUNTIMES: &str = include_str!("../fixtures/dev-pc-2026-11-21/dotnet-list-runtimes.txt");
    const PY0P: &str = include_str!("../fixtures/dev-pc-2026-11-21/py-0p.txt");
    const PY312: &str = include_str!("../fixtures/dev-pc-2026-11-21/python312-version.txt");
    const RUSTUP: &str = include_str!("../fixtures/dev-pc-2026-11-21/rustup-toolchain-list-v.txt");
    const TODAY: &str = "2026-11-21";

    const PY312_EXE: &str = r"C:\Users\dev\AppData\Local\Programs\Python\Python312\python.exe";
    const UV_EXE: &str =
        r"C:\Users\dev\AppData\Roaming\uv\python\cpython-3.14.7-windows-x86_64-none\python.exe";
    const TC: &str = r"C:\Users\dev\.rustup\toolchains\stable-x86_64-pc-windows-msvc";

    /// This PC as captured on 2026-11-21: .NET 10 SDK + 8/10 runtimes, python.org 3.12 and
    /// uv 3.14, rustup stable, nothing else.
    fn dev_pc() -> FakeHost {
        let dotnet = r"C:\Program Files\dotnet\dotnet.exe";
        let rustc = format!(r"{TC}\bin\rustc.exe");
        FakeHost::new()
            .with_env(
                "PATH",
                r"C:\Program Files\dotnet;C:\Windows;C:\Users\dev\AppData\Local\Programs\Python\Python312;C:\Users\dev\.cargo\bin",
            )
            .with_env("LOCALAPPDATA", r"C:\Users\dev\AppData\Local")
            .with_env("USERPROFILE", r"C:\Users\dev")
            .file(dotnet, 1)
            .out(dotnet, &["--list-sdks"], SDKS)
            .out(dotnet, &["--list-runtimes"], RUNTIMES)
            .out(dotnet, &["--version"], "10.0.401\r\n")
            .file(r"C:\Windows\py.exe", 1)
            .file(PY312_EXE, 1)
            .file(UV_EXE, 1)
            .out(r"C:\Windows\py.exe", &["-0p"], PY0P)
            .out(PY312_EXE, &["--version"], PY312)
            .out(UV_EXE, &["--version"], "Python 3.14.7\r\n")
            .file(r"C:\Users\dev\.cargo\bin\rustup.exe", 1)
            .out(r"C:\Users\dev\.cargo\bin\rustup.exe", &["toolchain", "list", "-v"], RUSTUP)
            .file(&rustc, 1)
            .out(&rustc, &["--version"], "rustc 1.100.0 (abc 2026-11-01)\r\n")
    }

    fn get(r: &ToolchainsReport, id: ToolchainId) -> &Toolchain {
        r.toolchains.iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn always_all_eight_in_contract_order() {
        let r = scan_with(&FakeHost::new(), TODAY);
        let ids: Vec<ToolchainId> = r.toolchains.iter().map(|t| t.id).collect();
        assert_eq!(ids, ToolchainId::ALL);
        for t in &r.toolchains {
            assert_eq!(t.management, Management::Absent, "{:?}", t.id);
            assert!(t.installed.is_empty() && t.lines.is_empty() && t.active.is_none());
            assert!(t.issues.is_empty() && t.pins.is_empty());
            assert_eq!(t.name, t.id.display_name());
        }
        assert_eq!(r.scan_dir, r"C:\work");
    }

    #[test]
    fn configured_default_comes_from_config_toml_for_node_only() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("config.toml"),
            "[defaults]\nnode = \"22.24.0\"\n",
        )
        .unwrap();
        let host = dev_pc().with_env("RIGG_HOME", &home.path().to_string_lossy());
        let r = scan_with(&host, TODAY);
        for t in &r.toolchains {
            let want = (t.id == ToolchainId::Node).then(|| "22.24.0".to_string());
            assert_eq!(t.configured_default, want, "{:?}", t.id);
        }
    }

    #[test]
    fn configured_default_is_none_without_or_with_a_broken_config() {
        let home = tempfile::tempdir().unwrap();
        let host = dev_pc().with_env("RIGG_HOME", &home.path().to_string_lossy());
        let r = scan_with(&host, TODAY);
        assert!(r.toolchains.iter().all(|t| t.configured_default.is_none()));
        std::fs::write(home.path().join("config.toml"), "not [valid").unwrap();
        let r = scan_with(&host, TODAY);
        assert!(r.toolchains.iter().all(|t| t.configured_default.is_none()));
    }

    #[test]
    fn this_pc_dotnet() {
        let r = scan_with(&dev_pc(), TODAY);
        let t = get(&r, ToolchainId::Dotnet);
        assert_eq!(t.management, Management::Detected);
        assert_eq!(t.active.as_ref().unwrap().version, "10.0.401");
        assert_eq!(t.active.as_ref().unwrap().phase, Phase::Active);
        assert!(t.active.as_ref().unwrap().is_default);
        let kinds: Vec<(InstallKind, &str)> = t
            .installed
            .iter()
            .map(|v| (v.kind, v.version.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (InstallKind::Sdk, "10.0.401"),
                (InstallKind::Runtime, "10.0.12"),
                (InstallKind::Runtime, "8.0.21"),
            ]
        );
        let rt8 = &t.installed[2];
        assert_eq!(rt8.phase, Phase::Eol);
        assert_eq!(rt8.eol_date.as_deref(), Some("2026-11-10"));
        assert!(!rt8.is_default);
        // The required issue.
        let eol = t
            .issues
            .iter()
            .find(|i| i.id == "dotnet.eol-installed.8.0.21")
            .unwrap();
        assert!(eol.title.contains(".NET runtime 8.0.21"));
        assert!(eol.title.contains("2026-11-10"));
        assert!(t.lines.iter().any(|l| l.id == "10.0"));
    }

    #[test]
    fn this_pc_python_has_two_sources() {
        let r = scan_with(&dev_pc(), TODAY);
        let t = get(&r, ToolchainId::Python);
        assert_eq!(t.management, Management::Detected);
        assert_eq!(t.active.as_ref().unwrap().version, "3.12.10");
        assert_eq!(t.active.as_ref().unwrap().phase, Phase::Maintenance);
        assert_eq!(
            t.active.as_ref().unwrap().eol_date.as_deref(),
            Some("2028-10-31")
        );
        let sources: Vec<InstallSource> = t.installed.iter().map(|v| v.source).collect();
        assert_eq!(
            sources,
            [InstallSource::Uv, InstallSource::PythonOrg],
            "newest first"
        );
        let m = t
            .issues
            .iter()
            .find(|i| i.id == "python.multiple-sources")
            .unwrap();
        assert_eq!(m.severity, Severity::Warn);
        assert!(m.title.contains("python.org") && m.title.contains("uv"));
        assert!(
            !t.issues.iter().any(|i| i.id.contains("eol")),
            "3.12 is supported"
        );
    }

    #[test]
    fn this_pc_rust_is_delegated() {
        let r = scan_with(&dev_pc(), TODAY);
        let t = get(&r, ToolchainId::Rust);
        assert_eq!(t.management, Management::Delegated);
        assert_eq!(t.manager.as_deref(), Some("rustup"));
        assert_eq!(t.active.as_ref().unwrap().version, "1.100.0");
        assert!(t.active.as_ref().unwrap().is_default);
        assert_eq!(t.active.as_ref().unwrap().phase, Phase::Unknown);
        assert_eq!(t.lines.len(), 1);
        assert_eq!(t.lines[0].id, "stable");
        assert_eq!(t.lines[0].label, "Rust stable");
        assert_eq!(t.lines[0].latest.as_deref(), Some("1.100.0"));
        assert!(t.issues.is_empty());
    }

    #[test]
    fn this_pc_everything_else_is_absent() {
        let r = scan_with(&dev_pc(), TODAY);
        for id in [
            ToolchainId::Node,
            ToolchainId::Java,
            ToolchainId::Go,
            ToolchainId::Bun,
            ToolchainId::Deno,
        ] {
            assert_eq!(get(&r, id).management, Management::Absent, "{id:?}");
        }
    }

    #[test]
    fn a_failed_detector_is_absent_with_an_info_issue() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\d")
            .file(r"C:\d\dotnet.exe", 1); // answers nothing
        let r = scan_with(&h, TODAY);
        let t = get(&r, ToolchainId::Dotnet);
        assert_eq!(t.management, Management::Absent);
        assert_eq!(t.issues.len(), 1);
        assert_eq!(t.issues[0].id, "dotnet.detect-failed");
        assert_eq!(t.issues[0].severity, Severity::Info);
        assert!(t.issues[0].detail.contains("dotnet.exe"));
    }

    #[test]
    fn the_lifecycle_cache_overrides_the_snapshot() {
        let cache = r#"{"toolchain":"dotnet","snapshot":"2027-02-01","lines":[
          {"id":"10.0","label":".NET 10","codename":"LTS","latest":null,
           "phases":[{"phase":"eol","from":"2026-11-01","to":null}]}]}"#;
        let h = dev_pc().text(
            r"C:\Users\dev\AppData\Local\rigg\cache\lifecycle\dotnet.json",
            cache,
        );
        let r = scan_with(&h, TODAY);
        let t = get(&r, ToolchainId::Dotnet);
        assert_eq!(t.active.as_ref().unwrap().phase, Phase::Eol);
        // The default SDK is end of life: an error, not just a warning.
        let i = t
            .issues
            .iter()
            .find(|i| i.id == "dotnet.eol-default")
            .unwrap();
        assert_eq!(i.severity, Severity::Error);
        assert_eq!(t.issues[0].severity, Severity::Error, "errors sort first");
        // Versions the cache has no line for stay unknown.
        assert_eq!(
            t.installed
                .iter()
                .find(|v| v.version == "8.0.21")
                .unwrap()
                .phase,
            Phase::Unknown
        );
    }

    #[test]
    fn node_rigg_and_path_installs_flow_through() {
        let home = r"C:\Users\dev\AppData\Local\rigg";
        let h = dev_pc()
            .with_env("PATH", format!(r"{home}\shims").as_str())
            .dir(
                format!(r"{home}\versions\node").as_str(),
                &["24.12.0", "18.20.0"],
            )
            .file(
                format!(r"{home}\versions\node\24.12.0\node.exe").as_str(),
                1,
            )
            .file(
                format!(r"{home}\versions\node\18.20.0\node.exe").as_str(),
                1,
            )
            .file(format!(r"{home}\shims\node.exe").as_str(), 1)
            .out(
                format!(r"{home}\shims\node.exe").as_str(),
                &["-v"],
                "v24.12.0",
            );
        let r = scan_with(&h, TODAY);
        let t = get(&r, ToolchainId::Node);
        assert_eq!(t.management, Management::Managed);
        assert_eq!(t.active.as_ref().unwrap().version, "24.12.0");
        assert_eq!(t.active.as_ref().unwrap().phase, Phase::Maintenance);
        assert_eq!(t.installed.len(), 2);
        let n18 = t.installed.iter().find(|v| v.version == "18.20.0").unwrap();
        assert_eq!(n18.phase, Phase::Eol);
        assert!(
            t.issues
                .iter()
                .any(|i| i.id == "node.eol-installed.18.20.0")
        );
        assert!(
            t.lines
                .iter()
                .any(|l| l.id == "24" && l.codename.as_deref() == Some("Krypton"))
        );
    }

    #[test]
    fn a_crashing_detector_does_not_take_the_scan_down() {
        // A host that panics when asked to list the rigg versions directory (node detector).
        struct Panicky(FakeHost);
        impl Host for Panicky {
            fn env(&self, k: &str) -> Option<String> {
                self.0.env(k)
            }
            fn is_file(&self, p: &std::path::Path) -> bool {
                self.0.is_file(p)
            }
            fn file_len(&self, p: &std::path::Path) -> Option<u64> {
                self.0.file_len(p)
            }
            fn list_dirs(&self, p: &std::path::Path) -> Vec<std::path::PathBuf> {
                if p.to_string_lossy().contains("versions") {
                    panic!("boom");
                }
                self.0.list_dirs(p)
            }
            fn read_to_string(&self, p: &std::path::Path) -> Option<String> {
                self.0.read_to_string(p)
            }
            fn run(&self, program: &std::path::Path, args: &[&str]) -> Option<Cmd> {
                self.0.run(program, args)
            }
            fn cwd(&self) -> std::path::PathBuf {
                self.0.cwd()
            }
        }
        let h = Panicky(dev_pc());
        let r = scan_with(&h, TODAY);
        assert_eq!(r.toolchains.len(), 8);
        let t = get(&r, ToolchainId::Node);
        assert_eq!(t.management, Management::Absent);
        assert!(t.issues[0].detail.contains("crashed"));
        assert_eq!(
            get(&r, ToolchainId::Python).management,
            Management::Detected
        );
    }

    #[test]
    fn the_report_serializes_to_the_contract_shape() {
        let r = scan_with(&dev_pc(), TODAY);
        let j = serde_json::to_value(&r).unwrap();
        assert!(j["scanDir"].is_string() && j["scannedMs"].is_number());
        let tcs = j["toolchains"].as_array().unwrap();
        assert_eq!(tcs.len(), 8);
        assert_eq!(tcs[0]["id"], "node");
        assert_eq!(tcs[1]["management"], "detected");
        assert_eq!(tcs[5]["management"], "delegated");
        assert_eq!(tcs[1]["active"]["kind"], "sdk");
        assert_eq!(tcs[2]["installed"][0]["source"], "uv");
        let back: ToolchainsReport = serde_json::from_value(j).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn mixed_kinds_sort_sdk_first_then_newest_first() {
        let mk = |v: &str, k: InstallKind| {
            common::make_install(k, v, std::path::Path::new(v), InstallSource::Other)
        };
        let mut det = Detection::absent();
        det.management = Management::Detected;
        det.installed = vec![
            mk("8.0.21", InstallKind::Runtime),
            mk("9.0.100", InstallKind::Sdk),
            mk("10.0.100", InstallKind::Sdk),
            mk("10.0.12", InstallKind::Runtime),
        ];
        let t = assemble(ToolchainId::Dotnet, det, None, TODAY);
        let order: Vec<&str> = t.installed.iter().map(|v| v.version.as_str()).collect();
        assert_eq!(order, ["10.0.100", "9.0.100", "10.0.12", "8.0.21"]);
        assert!(t.lines.is_empty(), "no lifecycle data");
        assert!(t.active.is_none());
    }
}
