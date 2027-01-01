//! Finding the installs there are (`docs/api/move.md`, "Finding installs"). Read-only.

use super::roots::{self, Folders};
use super::{
    FoundVersion, InstallRecord, Machine, ManualStep, MoveGroup, MoveScan, Product, Removal,
    RiggHas, Tool,
};
use crate::detect::toolchains::{InstallSource, ToolchainId};
use crate::sandbox::expand;
use crate::{config, globals, paths, platform};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// How a group is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Route {
    Msi {
        code: String,
    },
    Nvm {
        uninstaller: Option<PathBuf>,
        /// It was installed for all users, so Windows asks before its uninstaller runs.
        asks: bool,
        /// `NVM_SYMLINK`, when it is a link: removed itself, never its target.
        link: Option<PathBuf>,
    },
    Volta {
        code: Option<String>,
    },
    Fnm {
        /// The package manager command that uninstalls fnm itself.
        program: Option<(PathBuf, Vec<String>)>,
        /// Where fnm itself is, when no package manager is known for it.
        left: Option<PathBuf>,
    },
    Scoop {
        scoop: PathBuf,
        app: String,
    },
    Manual,
}

impl Route {
    /// Removing it makes Windows ask.
    pub(super) fn asks(&self) -> bool {
        match self {
            Route::Msi { .. } | Route::Volta { code: Some(_) } => true,
            Route::Nvm { asks, .. } => *asks,
            _ => false,
        }
    }
}

/// A group with what the job needs to know about it.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub group: MoveGroup,
    pub route: Route,
    /// `node_modules` folders that hold this group's tools, with the version that used them.
    pub modules: Vec<(String, PathBuf)>,
    /// Version folders whose version cannot be told: they cannot come along.
    pub unread: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub(super) struct Inventory {
    pub scan: MoveScan,
    pub found: Vec<Found>,
}

/// Where a path really is, without the `\\?\` prefix; the path itself when that fails.
pub(super) fn real(path: &Path) -> PathBuf {
    let Ok(real) = std::fs::canonicalize(path) else {
        return path.to_path_buf();
    };
    let text = real.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => real,
    }
}

fn folded(path: &Path) -> Vec<String> {
    real(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// Is `path` the folder `dir`, or inside it? Links are followed.
pub(super) fn within(path: &Path, dir: &Path) -> bool {
    folded(path).starts_with(&folded(dir))
}

fn same(a: &Path, b: &Path) -> bool {
    folded(a) == folded(b)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| platform::is_reparse_point(&m))
}

/// The folders of both PATHs, expanded, machine first: the order Windows searches them.
pub(super) fn path_dirs(machine: &dyn Machine) -> crate::Result<Vec<PathBuf>> {
    let store = machine.paths();
    let joined = format!(
        "{};{}",
        store.read_machine()?.unwrap_or_default(),
        store.read_user()?.unwrap_or_default()
    );
    Ok(joined
        .split(';')
        .map(|entry| expand(entry.trim().trim_matches('"'), &|n| machine.env(n)))
        .filter(|entry| !entry.trim().is_empty())
        .map(PathBuf::from)
        .filter(|entry| entry.is_absolute())
        .collect())
}

/// `{8-4-4-4-12}` hex digits: the only thing ever handed to `msiexec`.
fn is_product_code(s: &str) -> bool {
    let Some(inner) = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups
            .iter()
            .all(|g| g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The one MSI product Windows lists under `name` (and `version`, when given). `None` when
/// nothing or more than one thing matches: rigg never guesses what to uninstall.
fn msi(products: &[Product], name: &str, version: Option<&str>) -> Option<String> {
    let mut matching = products.iter().filter(|p| {
        p.name == name
            && version.is_none_or(|v| p.version == v)
            && is_product_code(&p.code)
            && p.uninstall.to_lowercase().starts_with("msiexec")
    });
    let first = matching.next()?;
    matching.next().is_none().then(|| first.code.clone())
}

/// NVM for Windows' own uninstaller, only when it sits in the folder rigg is looking at, and
/// whether it was installed for this user only.
fn nvm_uninstaller(products: &[Product], root: &Path) -> Option<(PathBuf, bool)> {
    products
        .iter()
        .filter(|p| p.name.starts_with("NVM for Windows"))
        .find_map(|p| {
            let command = p.uninstall.trim();
            let exe = match command.strip_prefix('"') {
                Some(rest) => rest.split('"').next()?,
                None => {
                    let end = command.to_ascii_lowercase().find(".exe")?;
                    command.get(..end + 4)?
                }
            };
            let exe = PathBuf::from(exe);
            let name = exe.file_name()?.to_string_lossy().to_ascii_lowercase();
            let ours = name.starts_with("unins")
                && name.ends_with(".exe")
                && exe.is_file()
                && same(exe.parent()?, root);
            ours.then_some((exe, p.per_user))
        })
}

/// The value of `prefix` in an `.npmrc`: the folder npm installs global packages into.
fn npmrc_prefix(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let value = text
        .lines()
        .filter_map(|line| line.trim().split_once('='))
        .filter(|(key, _)| key.trim() == "prefix")
        .map(|(_, value)| value.trim().trim_matches(['"', '\'']).to_string())
        .next_back()?;
    // npm writes variables as `${NAME}`.
    let mut out = String::new();
    let mut rest = value.as_str();
    while let Some(start) = rest.find("${") {
        let Some(len) = rest[start + 2..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str(&env(&rest[start + 2..start + 2 + len])?);
        rest = &rest[start + 3 + len..];
    }
    out.push_str(rest);
    Some(PathBuf::from(out)).filter(|p| p.is_absolute())
}

/// npm's shared folder of global packages.
pub(super) fn shared_dir(machine: &dyn Machine) -> Option<PathBuf> {
    let own = machine.env("USERPROFILE").and_then(|home| {
        let text = std::fs::read_to_string(Path::new(&home).join(".npmrc")).ok()?;
        npmrc_prefix(&text, &|n| machine.env(n))
    });
    let dir = own.or_else(|| Some(PathBuf::from(machine.env("APPDATA")?).join("npm")))?;
    // Written with `..`, it is looked at where it really is.
    let dotted = dir
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir));
    Some(if dotted { real(&dir) } else { dir })
}

fn packages(node_modules: &Path) -> Vec<Tool> {
    globals::list_packages(node_modules)
        .into_iter()
        .map(|p| Tool {
            name: p.name,
            version: p.version,
        })
        .collect()
}

/// Each name once (the first one seen), sorted.
fn union(tools: impl IntoIterator<Item = Tool>) -> Vec<Tool> {
    let mut by_name = std::collections::BTreeMap::new();
    for tool in tools {
        by_name.entry(tool.name.to_lowercase()).or_insert(tool);
    }
    by_name.into_values().collect()
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

/// Volta keeps each global package in a folder of its own.
fn volta_packages(root: &Path) -> Vec<Tool> {
    let images = root.join("tools").join("image").join("packages");
    let mut found = Vec::new();
    for dir in subdirs(&images) {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        // A scope holds one folder per package.
        let images: Vec<(String, PathBuf)> = if name.starts_with('@') {
            subdirs(&dir)
                .into_iter()
                .map(|d| {
                    let leaf = d.file_name().unwrap_or_default().to_string_lossy();
                    (format!("{name}/{leaf}"), d)
                })
                .collect()
        } else {
            vec![(name.into_owned(), dir)]
        };
        for (name, image) in images {
            let tool = [
                image.join("node_modules"),
                image.join("lib").join("node_modules"),
            ]
            .iter()
            .flat_map(|m| packages(m))
            .find(|t| t.name == name);
            found.extend(tool);
        }
    }
    union(found)
}

/// The Node.js that Volta's own launcher runs.
fn volta_default(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join(r"tools\user\platform.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(json["node"]["runtime"].as_str()?.to_string())
}

fn step(text: String, command: Option<String>, open_apps: bool) -> ManualStep {
    ManualStep {
        text,
        command,
        open_apps,
    }
}

const NVM: InstallSource = InstallSource::NvmWindows;

struct Builder<'a> {
    machine: &'a dyn Machine,
    home: &'a Path,
    products: Vec<Product>,
    records: Vec<InstallRecord>,
    path: Vec<PathBuf>,
    found: Vec<Found>,
}

impl Builder<'_> {
    /// Already part of a group, or rigg's own.
    fn taken(&self, dir: &Path) -> bool {
        within(dir, self.home)
            || self.found.iter().any(|f| {
                within(dir, Path::new(&f.group.root))
                    || f.group
                        .versions
                        .iter()
                        .any(|v| same(dir, Path::new(&v.dir)))
            })
    }

    fn version_of(&self, dir: &Path, named: Option<String>) -> Option<String> {
        named
            .or_else(|| {
                self.records
                    .iter()
                    .find(|r| platform::path_entries_equal(&r.dir, &text(dir)))
                    .and_then(|r| roots::version_from_name(&r.version))
            })
            .or_else(|| self.machine.node_version(&dir.join("node.exe")))
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        source: InstallSource,
        name: String,
        root: &Path,
        versions: Vec<(String, PathBuf)>,
        tools: Vec<Tool>,
        modules: Vec<(String, PathBuf)>,
        route: Route,
        manual: ManualStep,
    ) {
        if versions.is_empty() {
            return;
        }
        let mut versions: Vec<FoundVersion> = versions
            .into_iter()
            .map(|(version, dir)| FoundVersion {
                version,
                dir: text(&dir),
                active: false,
            })
            .collect();
        versions.sort_by(|a, b| {
            let parsed = |v: &str| semver::Version::parse(v).ok();
            parsed(&b.version).cmp(&parsed(&a.version))
        });
        let source_id = serde_json::to_value(source)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        let removal = match route {
            Route::Manual => Removal::Manual,
            _ => Removal::Auto,
        };
        self.found.push(Found {
            group: MoveGroup {
                id: format!("{source_id}|{}", text(root).to_lowercase()),
                toolchain: ToolchainId::Node,
                source,
                name,
                root: text(root),
                versions,
                tools,
                whole_manager: matches!(source, NVM | InstallSource::Fnm | InstallSource::Volta),
                removal,
                step: manual,
            },
            route,
            modules,
            unread: Vec::new(),
        });
    }

    fn manager(&mut self, source: InstallSource) {
        let machine = self.machine;
        let found = roots::find(
            source,
            &Folders {
                env: &|n| machine.env(n),
                list: &subdirs,
                is_file: &|p| p.is_file(),
                nvm: &machine.nvm_settings(),
            },
        );
        let Some((root, dirs)) = found else { return };
        if self.taken(&root) {
            return;
        }
        let mut versions: Vec<(String, PathBuf)> = Vec::new();
        let mut unread = Vec::new();
        for d in dirs {
            match self.version_of(&d.dir, d.version) {
                Some(version) => versions.push((version, d.dir)),
                None => unread.push(d.dir),
            }
        }
        let modules: Vec<(String, PathBuf)> = match source {
            InstallSource::Volta => Vec::new(),
            _ => versions
                .iter()
                .map(|(v, d)| (v.clone(), d.join("node_modules")))
                .collect(),
        };
        let mut newest = modules.clone();
        newest.sort_by(|a, b| {
            let parsed = |v: &str| semver::Version::parse(v).ok();
            parsed(&b.0).cmp(&parsed(&a.0))
        });
        let tools = match source {
            InstallSource::Volta => volta_packages(&root),
            _ => union(newest.iter().flat_map(|(_, m)| packages(m))),
        };
        let shown = text(&root);
        let delete = format!("Delete the folder {shown}.");
        let (name, route, manual) = match source {
            InstallSource::NvmWindows => {
                let found = nvm_uninstaller(&self.products, &root);
                let asks = found.as_ref().is_some_and(|(_, per_user)| !per_user);
                let uninstaller = found.map(|(exe, _)| exe);
                let link = self.nvm_link(&root);
                let manual = match uninstaller {
                    Some(_) => step(
                        "Uninstall NVM for Windows in Windows Settings > Apps.".into(),
                        None,
                        true,
                    ),
                    None => step(delete, None, false),
                };
                let route = Route::Nvm {
                    uninstaller,
                    asks,
                    link,
                };
                ("nvm", route, manual)
            }
            InstallSource::Volta => {
                let code = msi(&self.products, "Volta", None);
                let manual = match code {
                    Some(_) => step(
                        "Uninstall Volta in Windows Settings > Apps.".into(),
                        None,
                        true,
                    ),
                    None => step(delete, None, false),
                };
                ("Volta", Route::Volta { code }, manual)
            }
            _ => {
                let (program, left) = self.fnm_program();
                let manual = match (&program, &left) {
                    (None, None) => step(delete, None, false),
                    _ => step(
                        format!("Uninstall fnm, then delete the folder {shown}."),
                        None,
                        false,
                    ),
                };
                ("fnm", Route::Fnm { program, left }, manual)
            }
        };
        self.push(
            source,
            name.into(),
            &root,
            versions,
            tools,
            modules,
            route,
            manual,
        );
        if let Some(found) = self.found.last_mut().filter(|f| f.group.source == source) {
            found.unread = unread;
        }
    }

    fn nvm_link(&self, root: &Path) -> Option<PathBuf> {
        let from_settings = || {
            let text = std::fs::read_to_string(root.join("settings.txt")).ok()?;
            let line = text.lines().find_map(|l| l.trim().strip_prefix("path:"))?;
            Some(line.trim().to_string())
        };
        let link = PathBuf::from(self.machine.env("NVM_SYMLINK").or_else(from_settings)?);
        (link.is_absolute() && is_link(&link)).then_some(link)
    }

    fn scoop_root(&self) -> Option<PathBuf> {
        self.machine
            .env("SCOOP")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(self.machine.env("USERPROFILE")?).join("scoop")))
    }

    /// The package manager fnm itself came from, or where it is when none is known.
    #[allow(clippy::type_complexity)]
    fn fnm_program(&self) -> (Option<(PathBuf, Vec<String>)>, Option<PathBuf>) {
        let Some(dir) = self.path.iter().find(|d| d.join("fnm.exe").is_file()) else {
            return (None, None);
        };
        let lower = text(dir).to_lowercase();
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        if let Some(scoop) = self.scoop_root().filter(|s| within(dir, s)) {
            let program = scoop.join("shims").join("scoop.cmd");
            (Some((program, args(&["uninstall", "fnm"]))), None)
        } else if lower.contains("\\winget\\") {
            let program = PathBuf::from("winget.exe");
            let args = args(&["uninstall", "--id", "Schniz.fnm", "--exact", "--silent"]);
            (Some((program, args)), None)
        } else {
            (None, Some(dir.clone()))
        }
    }

    fn scoop(&mut self) {
        let Some(scoop) = self.scoop_root() else {
            return;
        };
        for app_dir in subdirs(&scoop.join("apps")) {
            let app = app_dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let plain = app
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
            let dir = app_dir.join("current");
            if !plain
                || !app.to_ascii_lowercase().starts_with("nodejs")
                || !dir.join("node.exe").is_file()
                || self.taken(&dir)
            {
                continue;
            }
            let named = real(&dir)
                .file_name()
                .and_then(|n| roots::version_from_name(&n.to_string_lossy()));
            let Some(version) = self.version_of(&dir, named) else {
                continue;
            };
            let modules = scoop.join("persist").join(&app).join(r"bin\node_modules");
            let command = format!("scoop uninstall {app}");
            self.push(
                InstallSource::Scoop,
                "Scoop".into(),
                &dir,
                vec![(version.clone(), dir.clone())],
                packages(&modules),
                vec![(version, modules)],
                Route::Scoop {
                    scoop: scoop.join("shims").join("scoop.cmd"),
                    app,
                },
                step("Run this in a terminal.".into(), Some(command), false),
            );
        }
    }

    fn installer(&mut self) {
        let mut dirs: Vec<PathBuf> = self
            .records
            .iter()
            .map(|r| PathBuf::from(r.dir.trim_end_matches(['\\', '/'])))
            .collect();
        if let Some(program_files) = self.machine.env("ProgramFiles") {
            dirs.push(Path::new(&program_files).join("nodejs"));
        }
        for dir in dirs {
            if !dir.is_absolute()
                || is_link(&dir)
                || !dir.join("node.exe").is_file()
                || self.taken(&dir)
            {
                continue;
            }
            let record = self
                .records
                .iter()
                .find(|r| platform::path_entries_equal(&r.dir, &text(&dir)));
            let code = record.and_then(|r| msi(&self.products, "Node.js", Some(&r.version)));
            let Some(version) = self.version_of(&dir, None) else {
                continue;
            };
            let modules = dir.join("node_modules");
            let manual = step(
                "Uninstall Node.js in Windows Settings > Apps.".into(),
                None,
                true,
            );
            self.push(
                InstallSource::NodeInstaller,
                "the Node.js installer".into(),
                &dir,
                vec![(version.clone(), dir.clone())],
                packages(&modules),
                vec![(version, modules)],
                code.map_or(Route::Manual, |code| Route::Msi { code }),
                manual,
            );
        }
    }

    /// Any other `node.exe` on PATH: listed, never removed by rigg.
    fn others(&mut self) {
        let scoop_launchers = self.scoop_root().map(|s| s.join("shims"));
        for dir in self.path.clone() {
            let launcher = dir.join("volta.exe").is_file()
                || scoop_launchers.as_deref().is_some_and(|l| same(&dir, l));
            if launcher || !dir.join("node.exe").is_file() || self.taken(&dir) {
                continue;
            }
            let Some(version) = self.version_of(&dir, None) else {
                continue;
            };
            let choco = text(&dir).to_lowercase().contains("\\chocolatey\\");
            let (source, name, manual) = if choco {
                (
                    InstallSource::Chocolatey,
                    "Chocolatey".to_string(),
                    step(
                        "Run this in a terminal that runs as administrator.".into(),
                        Some("choco uninstall nodejs".into()),
                        false,
                    ),
                )
            } else {
                let shown = text(&dir);
                let words = format!("Delete the folder {shown}, or uninstall what put it there.");
                (InstallSource::Other, shown, step(words, None, false))
            };
            let versions = vec![(version, dir.clone())];
            self.push(
                source,
                name,
                &dir,
                versions,
                Vec::new(),
                Vec::new(),
                Route::Manual,
                manual,
            );
        }
    }

    /// Mark what `node` runs in a new terminal.
    fn mark_active(&mut self) {
        let first = self
            .path
            .iter()
            .find(|d| d.join("node.exe").is_file() && !within(d, self.home));
        let Some(dir) = first.cloned() else { return };
        let volta = dir.join("volta.exe").is_file();
        let nvm = self.machine.nvm_settings().active;
        for found in &mut self.found {
            let group = &mut found.group;
            let root = Path::new(&group.root);
            // Their `node` is a stand-in, which says nothing about the version it starts.
            let default = match group.source {
                InstallSource::Volta if volta => volta_default(root),
                NVM if within(&dir, root)
                    && roots::is_nvm_2(root, &|p| p.is_file())
                    && !group.versions.iter().any(|v| same(&dir, Path::new(&v.dir))) =>
                {
                    nvm.as_deref().and_then(roots::version_from_name)
                }
                _ => None,
            };
            for v in &mut group.versions {
                v.active = match &default {
                    Some(default) => &v.version == default,
                    None => same(&dir, Path::new(&v.dir)),
                };
            }
        }
    }
}

fn rigg_has(home: &Path) -> crate::Result<RiggHas> {
    let versions = paths::installed_versions_in(home, crate::Tool::Node)?;
    let mut tools: Vec<String> = versions
        .iter()
        .filter_map(|v| paths::version_dir_in(home, crate::Tool::Node, v).ok())
        .flat_map(|d| packages(&d.join("node_modules")))
        .map(|t| t.name)
        .collect();
    tools.sort();
    tools.dedup();
    Ok(RiggHas {
        default: config::get_default(&home.join("config.toml"), crate::Tool::Node)?,
        versions,
        tools,
    })
}

fn id_of(scan: &MoveScan) -> String {
    let seen = serde_json::json!([
        scan.groups,
        scan.shared_tools,
        scan.shared_dir,
        scan.needs_path,
        scan.asks_permission,
    ]);
    Sha256::digest(seen.to_string().as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn inventory(machine: &dyn Machine, home: &Path) -> crate::Result<Inventory> {
    let mut b = Builder {
        machine,
        home,
        products: machine.products()?,
        records: machine.records()?,
        path: path_dirs(machine)?,
        found: Vec::new(),
    };
    for source in roots::MANAGERS {
        b.manager(source);
    }
    b.scoop();
    b.installer();
    b.others();
    b.mark_active();

    // npm's shared folder, unless it is part of an install already listed.
    let shared = (!b.found.is_empty())
        .then(|| shared_dir(machine))
        .flatten()
        .filter(|d| d.join("node_modules").is_dir() && !b.taken(d));
    let shared_tools = shared
        .as_ref()
        .map(|d| packages(&d.join("node_modules")))
        .unwrap_or_default();

    let user = machine.paths().read_user()?.unwrap_or_default();
    let bin = text(&paths::shims_dir_in(home));
    let mut scan = MoveScan {
        id: String::new(),
        asks_permission: b.found.iter().any(|f| f.route.asks()),
        groups: b.found.iter().map(|f| f.group.clone()).collect(),
        shared_tools,
        shared_dir: shared.as_deref().map(text),
        needs_path: !platform::path_contains(&expand(&user, &|n| machine.env(n)), &bin),
        rigg: rigg_has(home)?,
    };
    scan.id = id_of(&scan);
    Ok(Inventory {
        scan,
        found: b.found,
    })
}

/// What could be moved into the rigg in `home`.
pub fn scan(machine: &dyn Machine, home: &Path) -> crate::Result<MoveScan> {
    Ok(inventory(machine, home)?.scan)
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{Fake, node, package, write};
    use super::super::{MoveGroup, Product, Removal, Tool};
    use super::*;
    use crate::detect::toolchains::InstallSource;
    use proptest::prelude::*;

    fn run(f: &Fake) -> MoveScan {
        scan(f, &f.home()).unwrap()
    }

    fn only(s: &MoveScan) -> &MoveGroup {
        assert_eq!(s.groups.len(), 1, "{:#?}", s.groups);
        &s.groups[0]
    }

    fn versions(g: &MoveGroup) -> Vec<(&str, bool)> {
        g.versions
            .iter()
            .map(|v| (v.version.as_str(), v.active))
            .collect()
    }

    fn tool(name: &str, version: &str) -> Tool {
        Tool {
            name: name.into(),
            version: Some(version.into()),
        }
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn an_empty_pc_has_nothing_to_move() {
        let f = Fake::new();
        let got = run(&f);
        assert!(got.groups.is_empty() && got.shared_tools.is_empty());
        assert_eq!(got.shared_dir, None);
        assert!(got.needs_path && !got.asks_permission);
        assert!(!got.id.is_empty());
    }

    #[test]
    fn nvm_versions_newest_first_with_tools_and_the_active_one() {
        let f = Fake::new();
        let root = f.nvm(&["20.1.0", "22.2.0"]);
        std::fs::create_dir_all(root.join("vjunk")).unwrap();
        node(&root.join("temp"), "9.9.9");
        let modules = root.join("v22.2.0").join("node_modules");
        package(&modules, "typescript", "5.0.0");
        package(&modules, "npm", "10.0.0");
        package(&modules, "corepack", "0.1.0");
        package(
            &root.join("v20.1.0").join("node_modules"),
            "typescript",
            "4.0.0",
        );
        // `%NVM_SYMLINK%` on PATH, as nvm writes it; the folder stands in for the link.
        f.set_env("NVM_SYMLINK", &s(&root.join("v20.1.0")));
        f.store.set_user("%NVM_HOME%;%NVM_SYMLINK%");
        let got = run(&f);
        let g = only(&got);
        assert_eq!(g.source, InstallSource::NvmWindows);
        assert_eq!(g.name, "nvm");
        assert_eq!(g.root, s(&root));
        assert_eq!(g.id, format!("nvm-windows|{}", s(&root).to_lowercase()));
        assert_eq!(versions(g), [("22.2.0", false), ("20.1.0", true)]);
        assert_eq!(g.tools, [tool("typescript", "5.0.0")]);
        assert!(g.whole_manager);
        assert_eq!(g.removal, Removal::Auto);
        assert!(!got.asks_permission, "no uninstaller, only a folder");
        assert_eq!(g.step.text, format!("Delete the folder {}.", s(&root)));
    }

    #[test]
    fn nvm_2_keeps_versions_in_installs_and_the_active_one_in_the_registry() {
        let f = Fake::new();
        let root = f.nvm2(&["20.1.0", "22.2.0"], "20.1.0");
        package(
            &root.join(r"installs\v22.2.0\node_modules"),
            "cowsay",
            "1.0.0",
        );
        let got = run(&f);
        let g = only(&got);
        assert_eq!((g.source, g.name.as_str()), (NVM, "nvm"));
        assert_eq!(g.root, s(&root));
        assert_eq!(versions(g), [("22.2.0", false), ("20.1.0", true)]);
        assert_eq!(g.tools, [tool("cowsay", "1.0.0")]);
        assert_eq!(g.removal, Removal::Auto);
        assert!(g.step.open_apps);
        assert!(!got.asks_permission, "it is installed for this user only");
    }

    #[test]
    fn nvm_2_is_found_in_its_default_place_without_its_variable() {
        let f = Fake::new();
        f.nvm2(&["22.2.0"], "22.2.0");
        f.state.lock().unwrap().env.remove("NVM_HOME");
        assert_eq!(versions(only(&run(&f))), [("22.2.0", true)]);
    }

    /// Its uninstaller deletes those too, so missing them would lose them.
    #[test]
    fn nvm_2_versions_in_another_folder_are_found_as_well() {
        let f = Fake::new();
        f.nvm2(&["22.2.0"], "18.0.0");
        let other = f.dir(r"elsewhere\nodes");
        node(&other.join("v18.0.0"), "18.0.0");
        f.state.lock().unwrap().nvm.install_root = Some(other);
        assert_eq!(
            versions(only(&run(&f))),
            [("22.2.0", false), ("18.0.0", true)]
        );
    }

    /// The settings of a removed nvm 2 say nothing about the nvm 1 that is there now.
    #[test]
    fn nvm_1_ignores_the_settings_of_nvm_2() {
        let f = Fake::new();
        let root = f.nvm(&["20.1.0"]);
        let other = f.dir(r"elsewhere\nodes");
        node(&other.join("v18.0.0"), "18.0.0");
        f.state.lock().unwrap().nvm.install_root = Some(other);
        node(&root.join("installs").join("v16.0.0"), "16.0.0");
        assert_eq!(versions(only(&run(&f))), [("20.1.0", false)]);
    }

    #[test]
    fn nvm_in_its_default_place_and_with_its_own_uninstaller() {
        let f = Fake::new();
        let root = f.dir(r"user\AppData\Local\nvm");
        node(&root.join("v18.0.0"), "18.0.0");
        write(&root.join("unins000.exe"), "x");
        f.state.lock().unwrap().products.push(Product {
            code: "nvm_is1".into(),
            name: "NVM for Windows 1.2.2".into(),
            version: "1.2.2".into(),
            uninstall: format!("\"{}\"", s(&root.join("unins000.exe"))),
            per_user: false,
        });
        let got = run(&f);
        assert!(got.asks_permission);
        assert_eq!(
            only(&got).step.text,
            "Uninstall NVM for Windows in Windows Settings > Apps."
        );
        assert!(only(&got).step.open_apps);
    }

    #[test]
    fn a_manager_without_a_version_is_not_there() {
        let f = Fake::new();
        f.nvm(&[]);
        std::fs::create_dir_all(f.dir(r"user\AppData\Roaming\fnm\node-versions")).unwrap();
        std::fs::create_dir_all(f.dir(r"user\scoop\apps\nodejs")).unwrap();
        assert!(run(&f).groups.is_empty());
    }

    #[test]
    fn fnm_in_the_default_place_or_where_its_variable_says() {
        let f = Fake::new();
        let usual = f.dir(r"user\.fnm");
        node(&usual.join(r"node-versions\v18.1.0\installation"), "18.1.0");
        let got = run(&f);
        assert_eq!(only(&got).source, InstallSource::Fnm);
        assert_eq!(only(&got).name, "fnm");
        assert_eq!(only(&got).root, s(&usual));
        let own = f.dir(r"custom\fnm");
        node(&own.join(r"node-versions\v16.0.0\installation"), "16.0.0");
        f.set_env("FNM_DIR", &s(&own));
        let got = run(&f);
        assert_eq!(only(&got).root, s(&own));
        assert_eq!(versions(only(&got)), [("16.0.0", false)]);
    }

    #[test]
    fn volta_versions_packages_and_its_default_as_the_active_one() {
        let f = Fake::new();
        let root = f.dir(r"user\AppData\Local\Volta");
        node(&root.join(r"tools\image\node\20.0.0"), "20.0.0");
        node(&root.join(r"tools\image\node\22.0.0"), "22.0.0");
        package(
            &root.join(r"tools\image\packages\serve\node_modules"),
            "serve",
            "14.0.0",
        );
        write(
            &root.join(r"tools\user\platform.json"),
            r#"{"node":{"runtime":"20.0.0","npm":null}}"#,
        );
        // Volta's own launcher folder is on PATH and is no install of its own.
        let launcher = f.dir(r"Program Files\Volta");
        write(&launcher.join("node.exe"), "x");
        write(&launcher.join("volta.exe"), "x");
        f.store.set_user(&s(&launcher));
        let got = run(&f);
        let g = only(&got);
        assert_eq!(g.source, InstallSource::Volta);
        assert_eq!(g.name, "Volta");
        assert_eq!(versions(g), [("22.0.0", false), ("20.0.0", true)]);
        assert_eq!(g.tools, [tool("serve", "14.0.0")]);
    }

    #[test]
    fn scoop_keeps_its_place_and_loses_only_node() {
        let f = Fake::new();
        let scoop = f.dir(r"user\scoop");
        node(&scoop.join(r"apps\nodejs-lts\current"), "22.5.0");
        node(&scoop.join(r"apps\git\current"), "1.0.0");
        package(
            &scoop.join(r"persist\nodejs-lts\bin\node_modules"),
            "yarn",
            "1.0.0",
        );
        let got = run(&f);
        let g = only(&got);
        assert_eq!(g.source, InstallSource::Scoop);
        assert_eq!(g.name, "Scoop");
        assert_eq!(g.root, s(&scoop.join(r"apps\nodejs-lts\current")));
        assert!(!g.whole_manager);
        assert_eq!(versions(g), [("22.5.0", false)]);
        assert_eq!(g.tools, [tool("yarn", "1.0.0")]);
        assert_eq!(
            g.step.command.as_deref(),
            Some("scoop uninstall nodejs-lts")
        );
    }

    #[test]
    fn the_installer_with_the_shared_folder() {
        let f = Fake::new();
        let dir = f.installer("24.1.0");
        let shared = f.dir(r"user\AppData\Roaming\npm");
        package(&shared.join("node_modules"), "eslint", "9.0.0");
        package(&shared.join("node_modules"), "npm", "11.0.0");
        f.store.set_user(&s(&dir));
        let got = run(&f);
        let g = only(&got);
        assert_eq!(g.source, InstallSource::NodeInstaller);
        assert_eq!(g.name, "the Node.js installer");
        assert_eq!(versions(g), [("24.1.0", true)]);
        assert!(g.tools.is_empty() && !g.whole_manager);
        assert_eq!(g.removal, Removal::Auto);
        assert!(g.step.open_apps && got.asks_permission);
        assert_eq!(got.shared_dir.as_deref(), Some(s(&shared).as_str()));
        assert_eq!(got.shared_tools, [tool("eslint", "9.0.0")]);

        // Two products Windows could mean: rigg does not guess.
        let twin = f.state.lock().unwrap().products[0].clone();
        f.state.lock().unwrap().products.push(twin);
        assert_eq!(only(&run(&f)).removal, Removal::Manual);
    }

    #[test]
    fn nothing_to_run_when_windows_lists_no_matching_product() {
        let change: [fn(&mut Product); 4] = [
            |p| p.version = "20.1.0".into(),
            |p| p.name = "Node.js Tools".into(),
            |p| p.uninstall = r"C:\x\uninstall.exe".into(),
            |p| p.code = "Node.js /quiet".into(),
        ];
        for change in change {
            let f = Fake::new();
            f.installer("24.1.0");
            change(&mut f.state.lock().unwrap().products[0]);
            let got = run(&f);
            assert_eq!(only(&got).removal, Removal::Manual);
            assert!(!got.asks_permission);
        }
    }

    #[test]
    fn only_real_product_codes_reach_the_uninstaller() {
        const CODE: &str = "{7989E57E-52F7-45BE-9D87-E0C4C372752D}";
        assert!(is_product_code(CODE));
        assert!(is_product_code(&CODE.to_lowercase()));
        for bad in [
            "",
            "Node.js",
            "{}",
            &CODE[1..],
            &format!("{CODE} /q"),
            "{7989E57E-52F7-45BE-9D87-E0C4C372752G}",
        ] {
            assert!(!is_product_code(bad), "{bad}");
        }
    }

    proptest! {
        #[test]
        fn product_codes_never_carry_anything_else(s in ".{0,45}") {
            if is_product_code(&s) {
                prop_assert!(s.len() == 38 && !s.contains(' '));
            }
        }
    }

    #[test]
    fn npmrc_names_another_shared_folder() {
        let f = Fake::new();
        f.installer("24.1.0");
        let own = f.dir(r"user\npm-global");
        package(&own.join("node_modules"), "pnpm", "9.0.0");
        write(
            &f.dir(r"user\.npmrc"),
            "; mine\nregistry=x\n prefix = \"${APPDATA}\\..\\..\\npm-global\" \n",
        );
        let got = run(&f);
        assert_eq!(got.shared_tools, [tool("pnpm", "9.0.0")]);
    }

    #[test]
    fn other_nodes_are_listed_as_manual() {
        let f = Fake::new();
        let other = f.dir(r"tools\node-portable");
        node(&other, "19.0.0");
        let choco = f.dir(r"ProgramData\chocolatey\bin");
        node(&choco, "21.0.0");
        f.store.set_user(&format!("{};{}", s(&other), s(&choco)));
        let got = run(&f);
        let names: Vec<_> = got
            .groups
            .iter()
            .map(|g| (g.name.as_str(), g.source, g.removal))
            .collect();
        assert_eq!(
            names,
            [
                (s(&other).as_str(), InstallSource::Other, Removal::Manual),
                ("Chocolatey", InstallSource::Chocolatey, Removal::Manual),
            ]
        );
        assert_eq!(versions(&got.groups[0]), [("19.0.0", true)]);
        assert_eq!(
            got.groups[1].step.command.as_deref(),
            Some("choco uninstall nodejs")
        );
    }

    #[test]
    fn a_link_to_a_version_is_not_a_second_install() {
        let f = Fake::new();
        let root = f.nvm(&["20.1.0"]);
        let link = f.dir(r"Program Files\nodejs");
        crate::platform::create_junction(&link, &root.join("v20.1.0")).unwrap();
        f.set_env("NVM_SYMLINK", &s(&link));
        f.store.set_user(&s(&link));
        let got = run(&f);
        assert_eq!(versions(only(&got)), [("20.1.0", true)]);
    }

    #[test]
    fn riggs_own_node_never_counts_and_says_what_it_has() {
        let f = Fake::new();
        let have = f.home().join(r"versions\node\22.0.0");
        node(&have, "22.0.0");
        package(&have.join("node_modules"), "tsx", "4.0.0");
        node(&f.home().join("bin"), "22.0.0");
        f.store
            .set_user(&format!("{};{}", s(&f.home().join("bin")), s(&have)));
        let got = run(&f);
        assert!(got.groups.is_empty());
        assert!(!got.needs_path);
        assert_eq!(got.rigg.versions, ["22.0.0"]);
        assert_eq!(got.rigg.tools, ["tsx"]);
    }

    #[test]
    fn the_id_follows_what_was_found_and_not_what_rigg_has() {
        let f = Fake::new();
        f.nvm(&["20.1.0"]);
        let a = run(&f).id;
        node(&f.home().join(r"versions\node\22.0.0"), "22.0.0");
        assert_eq!(run(&f).id, a);
        f.nvm(&["22.2.0"]);
        assert_ne!(run(&f).id, a);
    }

    #[test]
    fn json_names_follow_the_contract() {
        let f = Fake::new();
        f.nvm(&["20.1.0"]);
        let v = serde_json::to_value(run(&f)).unwrap();
        for key in [
            "id",
            "groups",
            "sharedTools",
            "sharedDir",
            "needsPath",
            "asksPermission",
            "rigg",
        ] {
            assert!(v.get(key).is_some(), "{key}");
        }
        let g = &v["groups"][0];
        assert_eq!(g["source"], "nvm-windows");
        assert_eq!(g["toolchain"], "node");
        assert_eq!(g["wholeManager"], true);
        assert_eq!(g["removal"], "auto");
        assert_eq!(g["step"]["openApps"], false);
        assert!(g["step"]["command"].is_null());
        assert_eq!(g["versions"][0]["active"], false);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn any_npmrc_path_and_folder_name_is_read_without_panicking(
            npmrc in "\\PC{0,80}",
            path in "[a-zA-Z0-9%;\\\\:\" .]{0,80}",
            folder in "v?[0-9a-z. -]{1,10}",
        ) {
            let f = Fake::new();
            let root = f.nvm(&["20.1.0"]);
            let _ = std::fs::create_dir_all(root.join(&folder));
            write(&f.dir(r"user\.npmrc"), &format!("prefix={npmrc}\n{npmrc}"));
            f.store.set_user(&path);
            let got = run(&f);
            prop_assert!(!got.id.is_empty());
        }
    }
}
