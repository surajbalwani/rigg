//! Detection of globally installed developer tools (Node, npm globals, ...).
//!
//! The wire format is specified in `docs/api/global-tools.md`.

mod catalog;
mod ecosystems;
mod npm;
mod path_lookup;
pub(crate) mod process;
mod source;
pub mod toolchains;

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub use catalog::{CATALOG, CatalogEntry};
pub use ecosystems::{Ecosystem, EcosystemInfo};
pub use npm::{NpmPackage, clean_version, parse_ls, parse_outdated, parse_version_output};
pub use path_lookup::{DEFAULT_PATHEXT, find_all};
pub use source::{SourceContext, classify};
pub use toolchains::{Toolchain, ToolchainId, ToolchainsReport, scan_toolchains};

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const OUTDATED_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolGroup {
    Runtime,
    Framework,
    Utility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolKind {
    Runtime,
    Bundled,
    NpmGlobal,
    Standalone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolSource {
    Rigg,
    NodeInstaller,
    NpmGlobal,
    NvmWindows,
    Fnm,
    Volta,
    Chocolatey,
    Scoop,
    Winget,
    BunInstaller,
    PnpmStandalone,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolReport {
    pub id: String,
    pub name: String,
    pub package: Option<String>,
    pub bin: String,
    pub group: ToolGroup,
    pub kind: ToolKind,
    pub in_catalog: bool,
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub source: Option<ToolSource>,
    pub managed: bool,
    pub shadowed: Vec<String>,
    pub ecosystem: Ecosystem,
    pub toolchain: ToolchainId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSummary {
    pub version: String,
    pub path: String,
    pub source: ToolSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalToolsReport {
    pub node: Option<NodeSummary>,
    pub npm_prefix: Option<String>,
    pub tools: Vec<ToolReport>,
    /// One entry per queried ecosystem: is its manager on PATH, and how many tools it lists.
    pub ecosystems: Vec<EcosystemInfo>,
    pub scanned_ms: u64,
    /// npm globals of every rigg Node version, newest first (always present).
    #[serde(default)]
    pub node_globals: Vec<crate::globals::NodeGlobals>,
    /// `%APPDATA%\npm\node_modules`, read-only; `null` when it does not exist.
    #[serde(default)]
    pub shared_globals: Option<crate::globals::SharedGlobals>,
}

/// Fill the rigg-Node and shared npm globals (read from package.json files; no process runs).
pub(crate) fn fill_globals(report: &mut GlobalToolsReport, home: &Path, appdata: Option<&Path>) {
    report.node_globals = crate::globals::node_globals(home);
    report.shared_globals = crate::globals::shared_globals(appdata);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageUpdate {
    pub package: String,
    pub current: String,
    pub latest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesReport {
    pub updates: Vec<PackageUpdate>,
    pub checked_ms: u64,
}

struct ProcessEnv {
    path: String,
    pathext: String,
    nvm_home: Option<String>,
    nvm_symlink: Option<String>,
    pnpm_home: Option<String>,
    /// The actual rigg home (`RIGG_HOME` or the default), for the "managed" check.
    rigg_home: Option<String>,
}

impl ProcessEnv {
    fn from_process() -> Self {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        ProcessEnv {
            path: get("PATH").or_else(|| get("Path")).unwrap_or_default(),
            pathext: get("PATHEXT").unwrap_or_else(|| DEFAULT_PATHEXT.to_string()),
            nvm_home: get("NVM_HOME"),
            nvm_symlink: get("NVM_SYMLINK"),
            pnpm_home: get("PNPM_HOME"),
            rigg_home: crate::paths::home()
                .ok()
                .map(|p| p.to_string_lossy().into_owned()),
        }
    }

    fn lookup(&self, bin: &str) -> Vec<PathBuf> {
        find_all(bin, &self.path, &self.pathext, &|p: &Path| p.is_file())
    }
}

/// Raw probe results, gathered from the machine, fed to [`assemble`].
struct Probes<'a> {
    /// PATH matches per catalog entry (same order as `CATALOG`).
    lookups: &'a [Vec<PathBuf>],
    /// `--version` result per catalog entry.
    versions: &'a [Option<String>],
    npm_prefix: Option<String>,
    npm_pkgs: &'a [NpmPackage],
}

fn assemble(
    probes: &Probes,
    ctx_env: &ProcessEnv,
    extra_lookup: &dyn Fn(&str) -> Vec<PathBuf>,
    scanned_ms: u64,
) -> GlobalToolsReport {
    let ctx = SourceContext {
        npm_prefix: probes.npm_prefix.as_deref(),
        nvm_home: ctx_env.nvm_home.as_deref(),
        nvm_symlink: ctx_env.nvm_symlink.as_deref(),
        pnpm_home: ctx_env.pnpm_home.as_deref(),
        rigg_home: ctx_env.rigg_home.as_deref(),
    };
    let npm_version = |pkg: &str| {
        probes
            .npm_pkgs
            .iter()
            .find(|p| p.name == pkg)
            .map(|p| p.version.clone())
    };

    let mut tools = Vec::new();
    for (i, entry) in CATALOG.iter().enumerate() {
        let hits = &probes.lookups[i];
        let first = hits.first();
        let path = first.map(|p| p.to_string_lossy().into_owned());
        let mut source = path.as_deref().map(|p| classify(p, &ctx));
        let mut kind = entry.kind;
        let listed = entry
            .package
            .filter(|_| kind == ToolKind::NpmGlobal || matches!(entry.id, "pnpm" | "yarn"))
            .and_then(npm_version);

        // pnpm/yarn found inside the npm prefix, or only known from `npm ls -g` (prefix not
        // on PATH), are npm globals.
        if matches!(entry.id, "pnpm" | "yarn")
            && (source == Some(ToolSource::NpmGlobal) || (path.is_none() && listed.is_some()))
        {
            kind = ToolKind::NpmGlobal;
        }
        let mut version = probes.versions[i].clone();
        if version.is_none() {
            version = listed.clone().flatten();
        }
        // Listed by npm but not on PATH: still installed via the npm prefix.
        if source.is_none() && kind == ToolKind::NpmGlobal && listed.is_some() {
            source = Some(ToolSource::NpmGlobal);
        }
        let installed = path.is_some() || (kind == ToolKind::NpmGlobal && listed.is_some());
        tools.push(ToolReport {
            id: entry.id.into(),
            name: entry.name.into(),
            package: entry.package.map(Into::into),
            bin: entry.bin.into(),
            group: entry.group,
            kind,
            in_catalog: true,
            installed,
            version,
            path,
            source,
            managed: source == Some(ToolSource::Rigg),
            shadowed: hits
                .iter()
                .skip(1)
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            ecosystem: Ecosystem::Npm,
            toolchain: match entry.id {
                "bun" => ToolchainId::Bun,
                "deno" => ToolchainId::Deno,
                _ => ToolchainId::Node,
            },
        });
    }

    for pkg in probes.npm_pkgs {
        if CATALOG.iter().any(|c| c.package == Some(pkg.name.as_str())) {
            continue;
        }
        let hits = if pkg.name.starts_with('@') || pkg.name.contains('/') {
            Vec::new()
        } else {
            extra_lookup(&pkg.name)
        };
        let path = hits.first().map(|p| p.to_string_lossy().into_owned());
        let source = Some(
            path.as_deref()
                .map_or(ToolSource::NpmGlobal, |p| classify(p, &ctx)),
        );
        tools.push(ToolReport {
            id: pkg.name.clone(),
            name: pkg.name.clone(),
            package: Some(pkg.name.clone()),
            bin: pkg.name.clone(),
            group: ToolGroup::Utility,
            kind: ToolKind::NpmGlobal,
            in_catalog: false,
            installed: true,
            version: pkg.version.clone(),
            path,
            source,
            managed: source == Some(ToolSource::Rigg),
            shadowed: hits
                .iter()
                .skip(1)
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            ecosystem: Ecosystem::Npm,
            toolchain: ToolchainId::Node,
        });
    }

    let npm_available = CATALOG
        .iter()
        .position(|c| c.id == "npm")
        .is_some_and(|i| !probes.lookups[i].is_empty());
    let npm_count = tools
        .iter()
        .filter(|t| t.kind == ToolKind::NpmGlobal && t.installed)
        .count();

    let node =
        tools
            .iter()
            .find(|t| t.id == "node")
            .and_then(|t| match (&t.version, &t.path, t.source) {
                (Some(version), Some(path), Some(source)) => Some(NodeSummary {
                    version: version.clone(),
                    path: path.clone(),
                    source,
                }),
                _ => None,
            });

    GlobalToolsReport {
        node,
        npm_prefix: probes.npm_prefix.clone(),
        tools,
        ecosystems: vec![EcosystemInfo {
            id: Ecosystem::Npm,
            available: npm_available,
            count: npm_count,
        }],
        scanned_ms,
        node_globals: Vec::new(),
        shared_globals: None,
    }
}

/// Scan this machine for the catalog tools and every global npm package.
pub fn scan_global_tools() -> Result<GlobalToolsReport> {
    let start = Instant::now();
    let env = ProcessEnv::from_process();
    let lookups: Vec<Vec<PathBuf>> = CATALOG.iter().map(|c| env.lookup(c.bin)).collect();
    let npm_path = env.lookup("npm").into_iter().next();

    let host = toolchains::RealHost;
    let tc_env = toolchains::Env::load(&host);
    let (prefix, ls_json, versions, eco_scans) = thread::scope(|s| {
        let eco_h = s.spawn(|| ecosystems::scan(&host, &tc_env));
        let prefix_h = npm_path
            .as_deref()
            .map(|p| s.spawn(move || process::run(p, &["prefix", "-g"], VERSION_TIMEOUT)));
        let ls_h = npm_path.as_deref().map(|p| {
            s.spawn(move || process::run(p, &["ls", "-g", "--depth=0", "--json"], VERSION_TIMEOUT))
        });
        let version_hs: Vec<_> = CATALOG
            .iter()
            .zip(&lookups)
            .map(|(entry, hits)| {
                let first = hits.first()?;
                if entry.kind == ToolKind::NpmGlobal {
                    return None; // version comes from `npm ls -g`
                }
                let bin = entry.bin;
                Some(s.spawn(move || {
                    process::run(first, &["--version"], VERSION_TIMEOUT)
                        .and_then(|o| parse_version_output(bin, &o.stdout))
                }))
            })
            .collect();

        let join = |h: Option<thread::ScopedJoinHandle<'_, Option<process::Output>>>| {
            h.and_then(|h| h.join().ok().flatten())
        };
        let prefix = join(prefix_h)
            .map(|o| o.stdout.trim().to_string())
            .filter(|s| !s.is_empty());
        // `npm ls` can exit non-zero (extraneous/missing); stdout is still valid.
        let ls_json = join(ls_h).map(|o| o.stdout).unwrap_or_default();
        let versions: Vec<Option<String>> = version_hs
            .into_iter()
            .map(|h| h.and_then(|h| h.join().ok().flatten()))
            .collect();
        let eco_scans = eco_h.join().unwrap_or_default();
        (prefix, ls_json, versions, eco_scans)
    });

    let npm_pkgs = parse_ls(&ls_json);
    let probes = Probes {
        lookups: &lookups,
        versions: &versions,
        npm_prefix: prefix,
        npm_pkgs: &npm_pkgs,
    };
    let mut report = assemble(
        &probes,
        &env,
        &|bin| env.lookup(bin),
        start.elapsed().as_millis() as u64,
    );
    for scan in eco_scans {
        report.ecosystems.push(scan.info);
        report.tools.extend(scan.tools);
    }
    if let Ok(home) = crate::paths::home() {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        fill_globals(&mut report, &home, appdata.as_deref());
    }
    Ok(report)
}

/// Ask npm which global packages have a newer version (hits the registry).
pub fn check_global_updates() -> Result<UpdatesReport> {
    let start = Instant::now();
    let env = ProcessEnv::from_process();
    let npm = env
        .lookup("npm")
        .into_iter()
        .next()
        .ok_or_else(|| Error::Detect("npm was not found on PATH".into()))?;
    // Exit code 1 means "there are outdated packages": that is success.
    let out = process::run(&npm, &["outdated", "-g", "--json"], OUTDATED_TIMEOUT)
        .ok_or_else(|| Error::Detect("`npm outdated -g` failed or timed out".into()))?;
    if out.code.is_some_and(|c| c > 1) && out.stdout.trim().is_empty() {
        return Err(Error::Detect(format!(
            "`npm outdated -g` exited with code {}",
            out.code.unwrap_or_default()
        )));
    }
    Ok(UpdatesReport {
        updates: parse_outdated(&out.stdout),
        checked_ms: start.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn env() -> ProcessEnv {
        ProcessEnv {
            path: String::new(),
            pathext: DEFAULT_PATHEXT.into(),
            nvm_home: None,
            nvm_symlink: None,
            pnpm_home: None,
            rigg_home: Some(r"C:\Users\me\AppData\Local\rigg".into()),
        }
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn assemble_end_to_end() {
        let mut lookups = vec![Vec::new(); CATALOG.len()];
        let mut versions = vec![None; CATALOG.len()];
        let idx = |id: &str| CATALOG.iter().position(|c| c.id == id).unwrap();
        lookups[idx("node")] = vec![
            p("C:\\Program Files\\nodejs\\node.exe"),
            p("C:\\other\\node.exe"),
        ];
        versions[idx("node")] = Some("26.13.1".into());
        lookups[idx("pnpm")] = vec![p("C:\\Users\\me\\AppData\\Roaming\\npm\\pnpm.cmd")];
        versions[idx("pnpm")] = Some("10.0.0".into());
        lookups[idx("angular-cli")] = vec![p("C:\\Users\\me\\AppData\\Roaming\\npm\\ng.cmd")];
        let pkgs = vec![
            NpmPackage {
                name: "@angular/cli".into(),
                version: Some("19.0.1".into()),
            },
            NpmPackage {
                name: "typescript".into(),
                version: Some("5.9.0".into()),
            },
            NpmPackage {
                name: "playwright".into(),
                version: Some("1.50.0".into()),
            },
            NpmPackage {
                name: "@scope/thing".into(),
                version: None,
            },
        ];
        let probes = Probes {
            lookups: &lookups,
            versions: &versions,
            npm_prefix: Some("C:\\Users\\me\\AppData\\Roaming\\npm".into()),
            npm_pkgs: &pkgs,
        };
        let r = assemble(
            &probes,
            &env(),
            &|b| {
                if b == "playwright" {
                    vec![p("C:\\Users\\me\\AppData\\Roaming\\npm\\playwright.cmd")]
                } else {
                    vec![]
                }
            },
            7,
        );

        let node = r.node.unwrap();
        assert_eq!(node.version, "26.13.1");
        assert_eq!(node.source, ToolSource::NodeInstaller);

        let get = |id: &str| r.tools.iter().find(|t| t.id == id).unwrap();
        assert_eq!(get("node").shadowed, vec!["C:\\other\\node.exe"]);
        assert_eq!(get("pnpm").kind, ToolKind::NpmGlobal);
        assert_eq!(get("yarn").kind, ToolKind::Standalone);
        assert!(!get("yarn").installed);
        let ng = get("angular-cli");
        assert!(ng.installed && ng.version.as_deref() == Some("19.0.1"));
        assert_eq!(ng.source, Some(ToolSource::NpmGlobal));
        // Listed by npm but not on PATH.
        let ts = get("typescript");
        assert!(ts.installed && ts.path.is_none());
        assert_eq!(ts.source, Some(ToolSource::NpmGlobal));
        // Extras come after catalog entries.
        assert_eq!(r.tools[CATALOG.len()].id, "playwright");
        let pw = get("playwright");
        assert!(!pw.in_catalog && pw.installed);
        assert_eq!(pw.group, ToolGroup::Utility);
        assert!(pw.path.is_some());
        assert_eq!(get("@scope/thing").path, None);
        assert_eq!(r.tools.len(), CATALOG.len() + 2);
    }

    #[test]
    fn serializes_to_contract_shape() {
        let probes = Probes {
            lookups: &vec![Vec::new(); CATALOG.len()],
            versions: &vec![None; CATALOG.len()],
            npm_prefix: None,
            npm_pkgs: &[],
        };
        let r = assemble(&probes, &env(), &|_| vec![], 0);
        let v = serde_json::to_value(&r).unwrap();
        assert!(v.get("npmPrefix").is_some() && v.get("scannedMs").is_some());
        let t = &v["tools"][8];
        assert_eq!(t["kind"], "npm-global");
        assert_eq!(t["inCatalog"], true);
        assert_eq!(
            serde_json::to_value(ToolSource::NodeInstaller).unwrap(),
            "node-installer"
        );
        let u = serde_json::to_value(UpdatesReport {
            updates: vec![],
            checked_ms: 1,
        })
        .unwrap();
        assert_eq!(u["checkedMs"], 1);
    }

    #[test]
    #[ignore]
    fn real_machine_scan() {
        let r = scan_global_tools().unwrap();
        println!("{}", serde_json::to_string_pretty(&r).unwrap());
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use std::cell::RefCell;
    use std::collections::HashMap;

    fn idx(id: &str) -> usize {
        CATALOG.iter().position(|c| c.id == id).unwrap()
    }

    #[derive(Default)]
    struct Fixture {
        lookups: HashMap<&'static str, Vec<PathBuf>>,
        versions: HashMap<&'static str, String>,
        pkgs: Vec<NpmPackage>,
        prefix: Option<String>,
        env: Option<ProcessEnv>,
        extra: HashMap<&'static str, Vec<PathBuf>>,
    }

    impl Fixture {
        fn run(&self) -> (GlobalToolsReport, Vec<String>) {
            let mut lookups = vec![Vec::new(); CATALOG.len()];
            let mut versions = vec![None; CATALOG.len()];
            for (id, v) in &self.lookups {
                lookups[idx(id)] = v.clone();
            }
            for (id, v) in &self.versions {
                versions[idx(id)] = Some(v.clone());
            }
            let probes = Probes {
                lookups: &lookups,
                versions: &versions,
                npm_prefix: self.prefix.clone(),
                npm_pkgs: &self.pkgs,
            };
            let default_env = env();
            let env = self.env.as_ref().unwrap_or(&default_env);
            let asked = RefCell::new(Vec::new());
            let r = assemble(
                &probes,
                env,
                &|b| {
                    asked.borrow_mut().push(b.to_string());
                    self.extra.get(b).cloned().unwrap_or_default()
                },
                42,
            );
            (r, asked.into_inner())
        }
    }

    fn pkg(name: &str, version: Option<&str>) -> NpmPackage {
        NpmPackage {
            name: name.into(),
            version: version.map(Into::into),
        }
    }

    fn tool<'a>(r: &'a GlobalToolsReport, id: &str) -> &'a ToolReport {
        r.tools.iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn nothing_found_reports_everything_missing() {
        let (r, asked) = Fixture::default().run();
        assert_eq!(r.tools.len(), CATALOG.len());
        assert!(r.node.is_none());
        assert_eq!(r.npm_prefix, None);
        assert_eq!(r.scanned_ms, 42);
        assert!(asked.is_empty());
        for t in &r.tools {
            assert!(
                !t.installed && t.version.is_none() && t.path.is_none(),
                "{}",
                t.id
            );
            assert!(t.source.is_none() && !t.managed && t.shadowed.is_empty());
            assert!(t.in_catalog);
        }
        // Catalog order is preserved.
        let ids: Vec<&str> = r.tools.iter().map(|t| t.id.as_str()).collect();
        let want: Vec<&str> = CATALOG.iter().map(|c| c.id).collect();
        assert_eq!(ids, want);
    }

    #[test]
    fn catalog_metadata_is_copied_into_the_report() {
        let (r, _) = Fixture::default().run();
        let ng = tool(&r, "angular-cli");
        assert_eq!(ng.name, "Angular CLI");
        assert_eq!(ng.package.as_deref(), Some("@angular/cli"));
        assert_eq!(ng.bin, "ng");
        assert_eq!(ng.group, ToolGroup::Framework);
        assert_eq!(ng.kind, ToolKind::NpmGlobal);
        assert_eq!(tool(&r, "node").package, None);
    }

    #[test]
    fn env_dirs_drive_source_classification() {
        let mut f = Fixture::default();
        f.env = Some(ProcessEnv {
            path: String::new(),
            pathext: DEFAULT_PATHEXT.into(),
            nvm_home: Some(r"D:\nvmhome".into()),
            nvm_symlink: Some(r"D:\nodelink".into()),
            pnpm_home: Some(r"E:\pn".into()),
            rigg_home: None,
        });
        f.lookups
            .insert("node", vec![PathBuf::from(r"D:\nvmhome\v20.1.0\node.exe")]);
        f.lookups
            .insert("pnpm", vec![PathBuf::from(r"E:\pn\pnpm.exe")]);
        f.lookups
            .insert("bun", vec![PathBuf::from(r"D:\nodelink\bun.exe")]);
        let (r, _) = f.run();
        assert_eq!(tool(&r, "node").source, Some(ToolSource::NvmWindows));
        assert_eq!(tool(&r, "pnpm").source, Some(ToolSource::PnpmStandalone));
        assert_eq!(tool(&r, "bun").source, Some(ToolSource::NvmWindows));
    }

    #[test]
    fn v2_fields_tag_every_tool_with_an_ecosystem_and_toolchain() {
        let mut f = Fixture::default();
        f.lookups.insert(
            "npm",
            vec![PathBuf::from(r"C:\Program Files\nodejs\npm.cmd")],
        );
        f.lookups.insert(
            "angular-cli",
            vec![PathBuf::from(r"C:\Users\me\AppData\Roaming\npm\ng.cmd")],
        );
        f.pkgs = vec![pkg("left-pad", Some("1.3.0"))];
        let (r, _) = f.run();
        for t in &r.tools {
            assert_eq!(t.ecosystem, Ecosystem::Npm, "{}", t.id);
        }
        assert_eq!(tool(&r, "node").toolchain, ToolchainId::Node);
        assert_eq!(tool(&r, "angular-cli").toolchain, ToolchainId::Node);
        assert_eq!(tool(&r, "bun").toolchain, ToolchainId::Bun);
        assert_eq!(tool(&r, "deno").toolchain, ToolchainId::Deno);
        assert_eq!(tool(&r, "left-pad").toolchain, ToolchainId::Node);
        let want = EcosystemInfo {
            id: Ecosystem::Npm,
            available: true,
            count: 2,
        };
        assert_eq!(r.ecosystems, vec![want]);
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["tools"][0]["ecosystem"], "npm");
        assert_eq!(j["tools"][0]["toolchain"], "node");
        assert_eq!(j["ecosystems"][0]["id"], "npm");
    }

    #[test]
    fn npm_is_unavailable_without_npm_on_path() {
        let (r, _) = Fixture::default().run();
        let want = EcosystemInfo {
            id: Ecosystem::Npm,
            available: false,
            count: 0,
        };
        assert_eq!(r.ecosystems, vec![want]);
    }

    #[test]
    fn npm_prefix_drives_classification_and_is_echoed() {
        let mut f = Fixture::default();
        f.prefix = Some(r"F:\globals".into());
        f.lookups
            .insert("angular-cli", vec![PathBuf::from(r"F:\globals\ng.cmd")]);
        let (r, _) = f.run();
        assert_eq!(r.npm_prefix.as_deref(), Some(r"F:\globals"));
        assert_eq!(tool(&r, "angular-cli").source, Some(ToolSource::NpmGlobal));
        assert!(tool(&r, "angular-cli").installed);
    }

    #[test]
    fn a_probed_version_beats_the_npm_listed_one() {
        let mut f = Fixture::default();
        f.lookups.insert(
            "pnpm",
            vec![PathBuf::from(r"C:\Users\me\scoop\shims\pnpm.exe")],
        );
        f.versions.insert("pnpm", "10.1.0".into());
        f.pkgs = vec![pkg("pnpm", Some("9.0.0"))];
        let (r, _) = f.run();
        assert_eq!(tool(&r, "pnpm").version.as_deref(), Some("10.1.0"));
        assert_eq!(
            tool(&r, "pnpm").kind,
            ToolKind::Standalone,
            "scoop, not npm"
        );
        assert_eq!(tool(&r, "pnpm").source, Some(ToolSource::Scoop));
    }

    #[test]
    fn pnpm_found_under_the_npm_prefix_is_reclassified_as_npm_global() {
        let mut f = Fixture::default();
        f.prefix = Some(r"C:\npm".into());
        f.lookups
            .insert("yarn", vec![PathBuf::from(r"C:\npm\yarn.cmd")]);
        f.versions.insert("yarn", "1.22.22".into());
        let (r, _) = f.run();
        let y = tool(&r, "yarn");
        assert_eq!(y.kind, ToolKind::NpmGlobal);
        assert_eq!(y.source, Some(ToolSource::NpmGlobal));
        assert_eq!(y.version.as_deref(), Some("1.22.22"));
    }

    #[test]
    fn npm_global_listed_without_a_version_is_still_installed() {
        let mut f = Fixture::default();
        f.pkgs = vec![pkg("nx", None)];
        let (r, _) = f.run();
        let nx = tool(&r, "nx");
        assert!(nx.installed);
        assert_eq!(nx.version, None);
        assert_eq!(nx.path, None);
        assert_eq!(nx.source, Some(ToolSource::NpmGlobal));
        assert!(!nx.managed);
    }

    #[test]
    fn npm_global_on_path_but_not_listed_is_installed_without_a_version() {
        let mut f = Fixture::default();
        f.lookups
            .insert("serve", vec![PathBuf::from(r"C:\somewhere\serve.cmd")]);
        let (r, _) = f.run();
        let s = tool(&r, "serve");
        assert!(s.installed);
        assert_eq!(s.version, None);
        assert_eq!(s.source, Some(ToolSource::Other));
    }

    #[test]
    fn standalone_tool_listed_by_npm_but_missing_from_path_is_consistent() {
        // Repro: pnpm installed with `npm i -g` while the npm prefix is not on PATH.
        let mut f = Fixture::default();
        f.pkgs = vec![pkg("pnpm", Some("10.0.0"))];
        let (r, _) = f.run();
        let p = tool(&r, "pnpm");
        // A tool that reports a version must also report itself as installed.
        assert!(
            p.version.is_none() || p.installed,
            "version {:?} but installed={}",
            p.version,
            p.installed
        );
        // Contract (docs/api/global-tools.md): npm-global, no path.
        assert!(p.installed);
        assert_eq!(p.path, None);
        assert_eq!(p.source, Some(ToolSource::NpmGlobal));
        assert_eq!(p.kind, ToolKind::NpmGlobal);
        assert_eq!(p.version.as_deref(), Some("10.0.0"));
        assert!(!p.managed);
        // yarn too, and a tool npm does not list stays not installed.
        let mut f = Fixture::default();
        f.pkgs = vec![pkg("yarn", Some("1.22.22"))];
        let (r, _) = f.run();
        let y = tool(&r, "yarn");
        assert!(y.installed && y.path.is_none() && y.version.as_deref() == Some("1.22.22"));
        assert_eq!(y.source, Some(ToolSource::NpmGlobal));
        let p = tool(&r, "pnpm");
        assert!(!p.installed && p.version.is_none() && p.source.is_none());
    }

    #[test]
    fn a_checkout_folder_named_rigg_is_not_managed() {
        let mut f = Fixture::default();
        f.lookups.insert(
            "typescript",
            vec![PathBuf::from(r"C:\dev\rigg\node_modules\.bin\tsc.cmd")],
        );
        let (r, _) = f.run();
        let t = tool(&r, "typescript");
        assert!(!t.managed);
        assert_ne!(t.source, Some(ToolSource::Rigg));
    }

    #[test]
    fn the_real_rigg_home_decides_managed() {
        let mut f = Fixture::default();
        f.env = Some(ProcessEnv {
            path: String::new(),
            pathext: DEFAULT_PATHEXT.into(),
            nvm_home: None,
            nvm_symlink: None,
            pnpm_home: None,
            rigg_home: Some(r"D:\elsewhere\rh".into()),
        });
        f.lookups.insert(
            "node",
            vec![PathBuf::from(r"D:\Elsewhere\RH\shims\node.exe")],
        );
        let (r, _) = f.run();
        assert!(tool(&r, "node").managed);
    }

    #[test]
    fn rigg_shims_are_managed() {
        let mut f = Fixture::default();
        f.lookups.insert(
            "node",
            vec![
                PathBuf::from(r"C:\Users\me\AppData\Local\rigg\shims\node.exe"),
                PathBuf::from(r"C:\Program Files\nodejs\node.exe"),
            ],
        );
        f.versions.insert("node", "22.11.0".into());
        let (r, _) = f.run();
        let n = tool(&r, "node");
        assert!(n.managed);
        assert_eq!(n.source, Some(ToolSource::Rigg));
        assert_eq!(n.shadowed, vec![r"C:\Program Files\nodejs\node.exe"]);
        assert_eq!(r.node.as_ref().unwrap().source, ToolSource::Rigg);
        // Not rigg: not managed.
        assert!(!tool(&r, "npm").managed);
    }

    #[test]
    fn node_summary_needs_version_path_and_source() {
        // Path but no version (the `--version` probe failed).
        let mut f = Fixture::default();
        f.lookups.insert(
            "node",
            vec![PathBuf::from(r"C:\Program Files\nodejs\node.exe")],
        );
        let (r, _) = f.run();
        assert!(r.node.is_none());
        assert!(tool(&r, "node").installed);
        // Version but no path.
        let mut f = Fixture::default();
        f.versions.insert("node", "22.0.0".into());
        let (r, _) = f.run();
        assert!(r.node.is_none());
        // Both.
        let mut f = Fixture::default();
        f.lookups.insert(
            "node",
            vec![PathBuf::from(r"C:\Program Files\nodejs\node.exe")],
        );
        f.versions.insert("node", "22.0.0".into());
        let (r, _) = f.run();
        let n = r.node.unwrap();
        assert_eq!(
            (n.version.as_str(), n.path.as_str(), n.source),
            (
                "22.0.0",
                r"C:\Program Files\nodejs\node.exe",
                ToolSource::NodeInstaller
            )
        );
    }

    #[test]
    fn extra_packages_scoped_names_are_not_looked_up_on_path() {
        let mut f = Fixture::default();
        f.pkgs = vec![
            pkg("@scope/tool", Some("1.0.0")),
            pkg("org/tool", None),
            pkg("plain", Some("2.0.0")),
        ];
        f.extra.insert(
            "plain",
            vec![
                PathBuf::from(r"C:\Users\me\AppData\Local\rigg\shims\plain.cmd"),
                PathBuf::from(r"C:\other\plain.cmd"),
            ],
        );
        let (r, asked) = f.run();
        assert_eq!(
            asked,
            ["plain"],
            "scoped and slash names skip the PATH lookup"
        );
        let plain = tool(&r, "plain");
        assert_eq!(plain.source, Some(ToolSource::Rigg));
        assert!(plain.managed);
        assert_eq!(plain.shadowed, vec![r"C:\other\plain.cmd"]);
        assert_eq!(plain.version.as_deref(), Some("2.0.0"));
        let scoped = tool(&r, "@scope/tool");
        assert_eq!(scoped.path, None);
        assert_eq!(scoped.source, Some(ToolSource::NpmGlobal));
        assert_eq!(tool(&r, "org/tool").version, None);
        for t in [plain, scoped] {
            assert!(!t.in_catalog && t.installed);
            assert_eq!(t.kind, ToolKind::NpmGlobal);
            assert_eq!(t.group, ToolGroup::Utility);
            assert_eq!(t.bin, t.id);
            assert_eq!(t.package.as_deref(), Some(t.id.as_str()));
        }
        // Extras keep npm's order, after the catalog entries.
        let tail: Vec<&str> = r.tools[CATALOG.len()..]
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(tail, ["@scope/tool", "org/tool", "plain"]);
    }

    #[test]
    fn extra_package_not_on_path_is_npm_global_without_a_path() {
        let mut f = Fixture::default();
        f.pkgs = vec![pkg("left-pad", Some("1.0.0"))];
        let (r, asked) = f.run();
        assert_eq!(asked, ["left-pad"]);
        let t = tool(&r, "left-pad");
        assert_eq!(t.path, None);
        assert_eq!(t.source, Some(ToolSource::NpmGlobal));
        assert!(!t.managed);
    }

    #[test]
    fn catalog_packages_are_not_repeated_as_extras() {
        let mut f = Fixture::default();
        f.pkgs = vec![
            pkg("npm", Some("10.0.0")),
            pkg("corepack", Some("0.30.0")),
            pkg("typescript", Some("5.9.0")),
            pkg("@angular/cli", Some("19.0.0")),
            pkg("pnpm", Some("10.0.0")),
        ];
        let (r, asked) = f.run();
        assert_eq!(r.tools.len(), CATALOG.len());
        assert!(asked.is_empty());
    }

    #[test]
    fn process_env_lookup_finds_real_files_in_path_order() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("first dir");
        let b = t.path().join("second");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("zz-tool.cmd"), "").unwrap();
        std::fs::write(b.join("zz-tool.exe"), "").unwrap();
        std::fs::create_dir(b.join("dir-tool.exe")).unwrap();
        let e = ProcessEnv {
            path: format!("{}{}{}", a.display(), PATH_SEP_FOR_TESTS, b.display()),
            pathext: DEFAULT_PATHEXT.into(),
            nvm_home: None,
            nvm_symlink: None,
            pnpm_home: None,
            rigg_home: None,
        };
        assert_eq!(
            e.lookup("zz-tool"),
            vec![a.join("zz-tool.cmd"), b.join("zz-tool.exe")]
        );
        assert!(e.lookup("dir-tool").is_empty(), "directories are not tools");
        assert!(e.lookup("nothing-here").is_empty());
    }

    #[cfg(windows)]
    const PATH_SEP_FOR_TESTS: char = ';';
    #[cfg(not(windows))]
    const PATH_SEP_FOR_TESTS: char = ':';

    #[test]
    fn process_env_from_process_has_a_pathext() {
        let e = ProcessEnv::from_process();
        assert!(!e.pathext.is_empty());
        assert!(e.nvm_home.as_deref() != Some(""));
        assert!(e.nvm_symlink.as_deref() != Some(""));
        assert!(e.pnpm_home.as_deref() != Some(""));
    }

    #[test]
    fn enums_serialize_kebab_case() {
        use ToolSource::*;
        let sources = [
            (Rigg, "rigg"),
            (NodeInstaller, "node-installer"),
            (NpmGlobal, "npm-global"),
            (NvmWindows, "nvm-windows"),
            (Fnm, "fnm"),
            (Volta, "volta"),
            (Chocolatey, "chocolatey"),
            (Scoop, "scoop"),
            (Winget, "winget"),
            (BunInstaller, "bun-installer"),
            (PnpmStandalone, "pnpm-standalone"),
            (Other, "other"),
        ];
        for (s, wire) in sources {
            assert_eq!(serde_json::to_value(s).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<ToolSource>(wire.into()).unwrap(),
                s
            );
        }
        for (g, wire) in [
            (ToolGroup::Runtime, "runtime"),
            (ToolGroup::Framework, "framework"),
            (ToolGroup::Utility, "utility"),
        ] {
            assert_eq!(serde_json::to_value(g).unwrap(), wire);
        }
        for (k, wire) in [
            (ToolKind::Runtime, "runtime"),
            (ToolKind::Bundled, "bundled"),
            (ToolKind::NpmGlobal, "npm-global"),
            (ToolKind::Standalone, "standalone"),
        ] {
            assert_eq!(serde_json::to_value(k).unwrap(), wire);
        }
    }

    #[test]
    fn fill_globals_adds_per_version_and_shared_packages() {
        let (mut r, _) = Fixture::default().run();
        let home = tempfile::tempdir().unwrap();
        let appdata = tempfile::tempdir().unwrap();
        let write = |root: &Path| {
            let d = root.join("node_modules").join("typescript");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join("package.json"),
                r#"{"name":"typescript","version":"5.0.0","bin":{"tsc":"bin/tsc"}}"#,
            )
            .unwrap();
        };
        write(&home.path().join("versions/node/22.1.0"));
        write(&appdata.path().join("npm"));
        fill_globals(&mut r, home.path(), Some(appdata.path()));
        assert_eq!(r.node_globals.len(), 1);
        assert_eq!(r.node_globals[0].node_version, "22.1.0");
        assert_eq!(r.node_globals[0].packages[0].bins, ["tsc"]);
        assert_eq!(
            r.shared_globals.as_ref().unwrap().packages[0].name,
            "typescript"
        );
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["nodeGlobals"][0]["nodeVersion"], "22.1.0");
        assert_eq!(v["sharedGlobals"]["packages"][0]["version"], "5.0.0");
    }

    #[test]
    fn reports_serialize_with_camel_case_fields_and_round_trip() {
        let mut f = Fixture::default();
        f.prefix = Some(r"C:\npm".into());
        f.lookups.insert(
            "node",
            vec![PathBuf::from(r"C:\Program Files\nodejs\node.exe")],
        );
        f.versions.insert("node", "22.0.0".into());
        let (r, _) = f.run();
        let v = serde_json::to_value(&r).unwrap();
        for key in ["node", "npmPrefix", "tools", "scannedMs"] {
            assert!(v.get(key).is_some(), "{key}");
        }
        assert_eq!(v["node"]["version"], "22.0.0");
        let t0 = &v["tools"][0];
        for key in [
            "id",
            "name",
            "package",
            "bin",
            "group",
            "kind",
            "inCatalog",
            "installed",
            "version",
            "path",
            "source",
            "managed",
            "shadowed",
        ] {
            assert!(t0.get(key).is_some(), "{key}");
        }
        // Always present, even with no rigg Node versions (the UI reads the length directly).
        assert_eq!(v["nodeGlobals"], serde_json::json!([]));
        assert!(v["sharedGlobals"].is_null());
        assert!(v.as_object().unwrap().contains_key("sharedGlobals"));
        let back: GlobalToolsReport = serde_json::from_value(v).unwrap();
        assert_eq!(back, r);

        let u = UpdatesReport {
            updates: vec![PackageUpdate {
                package: "x".into(),
                current: "1".into(),
                latest: "2".into(),
            }],
            checked_ms: 5,
        };
        let v = serde_json::to_value(&u).unwrap();
        assert_eq!(v["updates"][0]["latest"], "2");
        assert_eq!(v["checkedMs"], 5);
        assert_eq!(serde_json::from_value::<UpdatesReport>(v).unwrap(), u);
    }
}
