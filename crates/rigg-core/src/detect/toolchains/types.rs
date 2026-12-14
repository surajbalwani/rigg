//! Types of `docs/api/toolchains.md` (serde camelCase, enums kebab-case).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolchainId {
    Node,
    Dotnet,
    Python,
    Java,
    Go,
    Rust,
    Bun,
    Deno,
}

impl ToolchainId {
    /// Every toolchain, in the fixed report order.
    pub const ALL: [ToolchainId; 8] = [
        ToolchainId::Node,
        ToolchainId::Dotnet,
        ToolchainId::Python,
        ToolchainId::Java,
        ToolchainId::Go,
        ToolchainId::Rust,
        ToolchainId::Bun,
        ToolchainId::Deno,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ToolchainId::Node => "node",
            ToolchainId::Dotnet => "dotnet",
            ToolchainId::Python => "python",
            ToolchainId::Java => "java",
            ToolchainId::Go => "go",
            ToolchainId::Rust => "rust",
            ToolchainId::Bun => "bun",
            ToolchainId::Deno => "deno",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ToolchainId::Node => "Node.js",
            ToolchainId::Dotnet => ".NET SDK",
            ToolchainId::Python => "Python",
            ToolchainId::Java => "Java (JDK)",
            ToolchainId::Go => "Go",
            ToolchainId::Rust => "Rust",
            ToolchainId::Bun => "Bun",
            ToolchainId::Deno => "Deno",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Management {
    Managed,
    Detected,
    Delegated,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallSource {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Preview,
    Current,
    Active,
    Maintenance,
    Eol,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallKind {
    Sdk,
    Runtime,
    Interpreter,
    Toolchain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVersion {
    pub version: String,
    pub kind: InstallKind,
    pub path: String,
    pub source: InstallSource,
    pub is_default: bool,
    pub phase: Phase,
    pub eol_date: Option<String>,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseSpan {
    pub phase: Phase,
    pub from: String,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseLine {
    pub id: String,
    pub label: String,
    pub codename: Option<String>,
    pub phases: Vec<PhaseSpan>,
    pub latest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPin {
    pub project_path: String,
    pub file: String,
    pub spec: String,
    pub resolved: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: String,
    pub severity: Severity,
    pub toolchain: ToolchainId,
    pub title: String,
    pub detail: String,
    pub fix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Toolchain {
    pub id: ToolchainId,
    pub name: String,
    pub management: Management,
    pub manager: Option<String>,
    pub active: Option<InstalledVersion>,
    pub installed: Vec<InstalledVersion>,
    pub lines: Vec<ReleaseLine>,
    pub pins: Vec<ProjectPin>,
    pub issues: Vec<Issue>,
    /// rigg's `config.toml` default for this toolchain (managed toolchains only), else `None`.
    pub configured_default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainsReport {
    pub scan_dir: String,
    pub toolchains: Vec<Toolchain>,
    pub scanned_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_serialize_kebab_case_and_fields_camel_case() {
        assert_eq!(
            serde_json::to_string(&InstallSource::NodeInstaller).unwrap(),
            "\"node-installer\""
        );
        assert_eq!(
            serde_json::to_string(&InstallSource::PyLauncher).unwrap(),
            "\"py-launcher\""
        );
        assert_eq!(
            serde_json::to_string(&Management::Delegated).unwrap(),
            "\"delegated\""
        );
        assert_eq!(serde_json::to_string(&Phase::Eol).unwrap(), "\"eol\"");
        assert_eq!(
            serde_json::to_string(&InstallKind::Interpreter).unwrap(),
            "\"interpreter\""
        );
        assert_eq!(
            serde_json::to_string(&ToolchainId::Dotnet).unwrap(),
            "\"dotnet\""
        );
        let v = InstalledVersion {
            version: "1".into(),
            kind: InstallKind::Sdk,
            path: "p".into(),
            source: InstallSource::Other,
            is_default: true,
            phase: Phase::Unknown,
            eol_date: None,
            size_bytes: None,
        };
        let j = serde_json::to_value(&v).unwrap();
        for k in ["isDefault", "eolDate", "sizeBytes"] {
            assert!(j.get(k).is_some(), "{k}");
        }
        let t = serde_json::to_value(Toolchain {
            id: ToolchainId::Node,
            name: "Node.js".into(),
            management: Management::Managed,
            manager: None,
            active: None,
            installed: vec![],
            lines: vec![],
            pins: vec![],
            issues: vec![],
            configured_default: Some("22.24.0".into()),
        })
        .unwrap();
        assert_eq!(t["configuredDefault"], "22.24.0");
        let r = ToolchainsReport {
            scan_dir: "d".into(),
            toolchains: vec![],
            scanned_ms: 1,
        };
        let j = serde_json::to_value(&r).unwrap();
        assert!(j.get("scanDir").is_some() && j.get("scannedMs").is_some());
        let pin = serde_json::to_value(ProjectPin {
            project_path: "p".into(),
            file: ".nvmrc".into(),
            spec: "24".into(),
            resolved: None,
        })
        .unwrap();
        assert!(pin.get("projectPath").is_some());
    }

    #[test]
    fn all_is_in_contract_order_and_ids_match_serde() {
        let ids: Vec<&str> = ToolchainId::ALL.iter().map(|t| t.id()).collect();
        assert_eq!(
            ids,
            [
                "node", "dotnet", "python", "java", "go", "rust", "bun", "deno"
            ]
        );
        for t in ToolchainId::ALL {
            assert_eq!(
                serde_json::to_string(&t).unwrap(),
                format!("\"{}\"", t.id())
            );
            assert!(!t.display_name().is_empty());
        }
        assert_eq!(ToolchainId::Dotnet.display_name(), ".NET SDK");
    }
}
