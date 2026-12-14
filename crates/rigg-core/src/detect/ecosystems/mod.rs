//! Global tools outside npm: `dotnet tool list -g`, `pipx list --json`, `uv tool list` and
//! `cargo install --list`. Each ecosystem is only queried when its manager is on PATH.

mod cargo;
mod dotnet_tool;
mod pipx;
mod uv_tool;

use serde::{Deserialize, Serialize};

use super::toolchains::{Env, Host, ToolchainId, which_all};
use super::{SourceContext, ToolGroup, ToolKind, ToolReport, classify};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ecosystem {
    Npm,
    DotnetTool,
    Pipx,
    UvTool,
    Cargo,
    GoInstall,
    BunGlobal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EcosystemInfo {
    pub id: Ecosystem,
    /// The ecosystem's manager (`dotnet`, `pipx`, `uv`, `cargo`, `npm`) is on PATH.
    pub available: bool,
    pub count: usize,
}

/// One parsed row of a global-tool listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcoTool {
    pub name: String,
    pub version: String,
    /// Command names the tool puts on PATH (no `.exe`).
    pub bins: Vec<String>,
}

pub struct EcoScan {
    pub info: EcosystemInfo,
    pub tools: Vec<ToolReport>,
}

struct Spec {
    eco: Ecosystem,
    toolchain: ToolchainId,
    manager: &'static str,
    args: &'static [&'static str],
    parse: fn(&str) -> Vec<EcoTool>,
}

const SPECS: [Spec; 4] = [
    Spec {
        eco: Ecosystem::DotnetTool,
        toolchain: ToolchainId::Dotnet,
        manager: "dotnet",
        args: &["tool", "list", "-g"],
        parse: dotnet_tool::parse,
    },
    Spec {
        eco: Ecosystem::Pipx,
        toolchain: ToolchainId::Python,
        manager: "pipx",
        args: &["list", "--json"],
        parse: pipx::parse,
    },
    Spec {
        eco: Ecosystem::UvTool,
        toolchain: ToolchainId::Python,
        manager: "uv",
        args: &["tool", "list"],
        parse: uv_tool::parse,
    },
    Spec {
        eco: Ecosystem::Cargo,
        toolchain: ToolchainId::Rust,
        manager: "cargo",
        args: &["install", "--list"],
        parse: cargo::parse,
    },
];

fn id_prefix(e: Ecosystem) -> &'static str {
    match e {
        Ecosystem::Npm => "npm",
        Ecosystem::DotnetTool => "dotnet-tool",
        Ecosystem::Pipx => "pipx",
        Ecosystem::UvTool => "uv-tool",
        Ecosystem::Cargo => "cargo",
        Ecosystem::GoInstall => "go-install",
        Ecosystem::BunGlobal => "bun-global",
    }
}

fn to_report(host: &dyn Host, spec: &Spec, t: &EcoTool, ctx: &SourceContext) -> ToolReport {
    let bin = t.bins.first().cloned().unwrap_or_else(|| t.name.clone());
    let hits = which_all(host, &bin);
    let path = hits.first().map(|p| p.to_string_lossy().into_owned());
    let source = path.as_deref().map(|p| classify(p, ctx));
    ToolReport {
        id: format!("{}:{}", id_prefix(spec.eco), t.name),
        name: t.name.clone(),
        package: None,
        bin,
        group: ToolGroup::Utility,
        kind: ToolKind::Standalone,
        in_catalog: false,
        installed: true,
        version: Some(t.version.clone()),
        path,
        source,
        managed: source == Some(super::ToolSource::Rigg),
        shadowed: hits
            .iter()
            .skip(1)
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        ecosystem: spec.eco,
        toolchain: spec.toolchain,
    }
}

fn scan_one(host: &dyn Host, env: &Env, spec: &Spec) -> EcoScan {
    let manager = which_all(host, spec.manager).into_iter().next();
    let tools: Vec<ToolReport> = match &manager {
        Some(exe) => {
            let parsed = host
                .run(exe, spec.args)
                .map(|o| (spec.parse)(o.text()))
                .unwrap_or_default();
            let ctx = SourceContext {
                rigg_home: env.rigg_home.as_deref(),
                ..Default::default()
            };
            parsed
                .iter()
                .map(|t| to_report(host, spec, t, &ctx))
                .collect()
        }
        None => Vec::new(),
    };
    EcoScan {
        info: EcosystemInfo {
            id: spec.eco,
            available: manager.is_some(),
            count: tools.len(),
        },
        tools,
    }
}

/// Query every non-npm ecosystem in parallel (npm has its own path in `scan_global_tools`).
pub fn scan(host: &dyn Host, env: &Env) -> Vec<EcoScan> {
    std::thread::scope(|s| {
        let handles: Vec<_> = SPECS
            .iter()
            .map(|spec| s.spawn(move || scan_one(host, env, spec)))
            .collect();
        handles
            .into_iter()
            .zip(SPECS.iter())
            .map(|(h, spec)| {
                h.join().unwrap_or(EcoScan {
                    info: EcosystemInfo {
                        id: spec.eco,
                        available: false,
                        count: 0,
                    },
                    tools: Vec::new(),
                })
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::super::toolchains::testutil::FakeHost;
    use super::*;

    fn find(scans: &[EcoScan], e: Ecosystem) -> &EcoScan {
        scans.iter().find(|s| s.info.id == e).unwrap()
    }

    #[test]
    fn serde_names() {
        assert_eq!(
            serde_json::to_string(&Ecosystem::DotnetTool).unwrap(),
            "\"dotnet-tool\""
        );
        assert_eq!(
            serde_json::to_string(&Ecosystem::UvTool).unwrap(),
            "\"uv-tool\""
        );
        assert_eq!(
            serde_json::to_string(&Ecosystem::GoInstall).unwrap(),
            "\"go-install\""
        );
        assert_eq!(
            serde_json::to_string(&Ecosystem::BunGlobal).unwrap(),
            "\"bun-global\""
        );
        for e in [Ecosystem::Npm, Ecosystem::Pipx, Ecosystem::Cargo] {
            assert_eq!(
                serde_json::to_string(&e).unwrap(),
                format!("\"{}\"", id_prefix(e))
            );
        }
    }

    #[test]
    fn this_pc_has_cargo_llvm_cov_and_empty_dotnet_and_uv() {
        let cargo_exe = r"C:\Users\dev\.cargo\bin\cargo.exe";
        let h = FakeHost::new()
            .with_env(
                "PATH",
                r"C:\Program Files\dotnet;C:\Users\dev\.cargo\bin;C:\uv",
            )
            .file(r"C:\Program Files\dotnet\dotnet.exe", 1)
            .file(r"C:\uv\uv.exe", 1)
            .file(cargo_exe, 1)
            .file(r"C:\Users\dev\.cargo\bin\cargo-llvm-cov.exe", 1)
            .out(
                r"C:\Program Files\dotnet\dotnet.exe",
                &["tool", "list", "-g"],
                include_str!("../fixtures/dev-pc-2026-11-21/dotnet-tool-list-g.txt"),
            )
            .out(
                r"C:\uv\uv.exe",
                &["tool", "list"],
                include_str!("../fixtures/dev-pc-2026-11-21/uv-tool-list.txt"),
            )
            .out(
                cargo_exe,
                &["install", "--list"],
                include_str!("../fixtures/dev-pc-2026-11-21/cargo-install-list.txt"),
            );
        let scans = scan(&h, &Env::load(&h));
        assert_eq!(scans.len(), 4);

        let c = find(&scans, Ecosystem::Cargo);
        assert!(c.info.available);
        assert_eq!(c.info.count, 1);
        let t = &c.tools[0];
        assert_eq!(t.id, "cargo:cargo-llvm-cov");
        assert_eq!(t.name, "cargo-llvm-cov");
        assert_eq!(t.version.as_deref(), Some("0.9.2"));
        assert_eq!(t.bin, "cargo-llvm-cov");
        assert_eq!(t.ecosystem, Ecosystem::Cargo);
        assert_eq!(t.toolchain, ToolchainId::Rust);
        assert_eq!(t.kind, ToolKind::Standalone);
        assert!(t.installed && !t.in_catalog && !t.managed && t.package.is_none());
        assert_eq!(
            t.path.as_deref(),
            Some(r"C:\Users\dev\.cargo\bin\cargo-llvm-cov.exe")
        );

        for e in [Ecosystem::DotnetTool, Ecosystem::UvTool] {
            let s = find(&scans, e);
            assert!(s.info.available, "{e:?}");
            assert_eq!(s.info.count, 0);
        }
        let p = find(&scans, Ecosystem::Pipx);
        assert!(!p.info.available);
        assert!(p.tools.is_empty());
    }

    #[test]
    fn a_failing_manager_is_available_with_no_tools_and_tools_without_a_path_are_kept() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\p")
            .file(r"C:\p\pipx.exe", 1)
            .file(r"C:\p\uv.exe", 1)
            .out(
                r"C:\p\uv.exe",
                &["tool", "list"],
                "ruff v0.5.0\r\n- ruff.exe\r\nnobin v1.0\r\n",
            );
        let scans = scan(&h, &Env::load(&h));
        let p = find(&scans, Ecosystem::Pipx);
        assert!(p.info.available && p.info.count == 0);
        let u = find(&scans, Ecosystem::UvTool);
        assert_eq!(u.info.count, 2);
        assert_eq!(u.tools[0].path, None, "ruff is not on this PATH");
        assert_eq!(u.tools[0].source, None);
        assert_eq!(
            u.tools[1].bin, "nobin",
            "no listed binary: the tool name is the command"
        );
        assert_eq!(u.tools[0].toolchain, ToolchainId::Python);
    }

    #[test]
    fn duplicate_commands_on_path_are_reported_as_shadowed() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\a;C:\b;C:\p")
            .with_env("RIGG_HOME", r"C:\rigg")
            .file(r"C:\p\pipx.exe", 1)
            .file(r"C:\a\black.exe", 1)
            .file(r"C:\b\black.exe", 1)
            .out(
                r"C:\p\pipx.exe",
                &["list", "--json"],
                r#"{"venvs":{"black":{"metadata":{"main_package":{"package":"black","package_version":"24.1.0","apps":["black.exe"]}}}}}"#,
            );
        let scans = scan(&h, &Env::load(&h));
        let t = &find(&scans, Ecosystem::Pipx).tools[0];
        assert_eq!(t.id, "pipx:black");
        assert_eq!(t.shadowed, [r"C:\b\black.exe"]);
    }
}
