//! The Projects page (`docs/api/projects.md`): which Node.js each project in the picked
//! folders needs, and whether it is installed. Scanning only reads.

use crate::install::{self, NodeRelease};
use crate::resolve::{self, Range, Source};
use crate::{Error, Result, Tool, config, paths};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolders {
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderStatus {
    pub path: String,
    /// `false` when the folder no longer exists.
    pub found: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsReport {
    pub folders: Vec<FolderStatus>,
    /// Sorted by name, then path, ignoring case.
    pub projects: Vec<Project>,
    /// The fewest installs that make every missing project ready.
    pub installs: Vec<NeededInstall>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectStatus {
    Ready,
    Missing,
    Unset,
    Unclear,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub toolchain: String,
    /// Folder name.
    pub name: String,
    pub path: String,
    pub status: ProjectStatus,
    /// As written, normalized; `None` when unset.
    pub spec: Option<String>,
    /// The file that says so; may be in a parent folder.
    pub file: Option<String>,
    /// The installed version that runs, when ready.
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NeededInstall {
    /// What goes into the `install` job: the exact version when known, else the spec.
    pub spec: String,
    pub version: Option<String>,
    /// Paths of the projects this install makes ready.
    pub projects: Vec<String>,
}

/// How far a scan goes before it gives up and says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Levels below a picked folder.
    pub depth: usize,
    /// Folders looked at in one scan, over all picked folders.
    pub folders: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            depth: 8,
            folders: 50_000,
        }
    }
}

/// Folder names never entered, besides those starting with `.`.
const SKIPPED: [&str; 11] = [
    "node_modules",
    "bower_components",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "venv",
    "appdata",
    "$recycle.bin",
    "system volume information",
];

pub fn scan(home: &Path) -> Result<ProjectsReport> {
    scan_with(home, Limits::default())
}

/// [`scan`] with other limits.
pub fn scan_with(home: &Path, limits: Limits) -> Result<ProjectsReport> {
    let folders: Vec<FolderStatus> = config::project_folders(&home.join("config.toml"))?
        .into_iter()
        .map(|path| FolderStatus {
            found: Path::new(&path).is_dir(),
            path,
        })
        .collect();
    let installed = paths::installed_versions_in(home, Tool::Node)?;
    let cache = home.join("cache");

    let roots = folders.iter().filter(|f| f.found).map(|f| &f.path);
    let (dirs, truncated) = walk(roots, limits);
    let mut projects: Vec<Project> = dirs
        .iter()
        .map(|dir| project(dir, &installed, &cache))
        .collect();
    projects.sort_by_cached_key(|p| (p.name.to_lowercase(), p.path.to_lowercase()));

    let index = resolve::load_cached_index_in(&cache);
    let installs = needed_installs(&projects, index.as_deref());
    Ok(ProjectsReport {
        folders,
        projects,
        installs,
        truncated,
    })
}

/// A project folder and what its files say.
struct Found {
    dir: PathBuf,
    pin: Option<(String, PathBuf)>,
}

/// The version `dir` runs and the file that says so. A file that cannot be read says nothing.
fn pin_of(dir: &Path) -> Option<(String, PathBuf)> {
    let resolved = resolve::find_project_version(Tool::Node, dir).ok()??;
    match resolved.source {
        Source::File { path, .. } => Some((resolved.spec, path)),
        _ => None,
    }
}

/// Breadth first, so that a truncated scan has covered the shallow folders.
fn walk<'a>(roots: impl Iterator<Item = &'a String>, limits: Limits) -> (Vec<Found>, bool) {
    // (folder, level below its picked folder, inside a project)
    let mut queue: VecDeque<(PathBuf, usize, bool)> =
        roots.map(|r| (PathBuf::from(r), 0, false)).collect();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    let mut truncated = false;
    while let Some((dir, depth, inside)) = queue.pop_front() {
        if !seen.insert(key(&dir.to_string_lossy())) {
            continue;
        }
        if seen.len() > limits.folders {
            truncated = true;
            break;
        }

        let entries: Vec<std::fs::DirEntry> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        let has = |name: &str| {
            entries
                .iter()
                .any(|e| e.file_name().eq_ignore_ascii_case(name))
        };
        let has_file = [".nvmrc", ".node-version", "package.json"]
            .iter()
            .any(|f| has(f) && dir.join(f).is_file());
        // Looking up a version also reads every parent folder, so only where a file may say one.
        let pin = (has_file || has(".tool-versions"))
            .then(|| pin_of(&dir))
            .flatten();
        let names_own = pin
            .as_ref()
            .is_some_and(|(_, file)| file.parent() == Some(dir.as_path()));
        let is_project = names_own || (!inside && has_file);

        // `file_type` does not follow: a link or junction is not a directory here.
        let mut children: Vec<PathBuf> = entries
            .iter()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| !is_skipped(&e.file_name().to_string_lossy()))
            .map(|e| e.path())
            .collect();
        children.sort();
        if depth < limits.depth {
            let inside = inside || is_project;
            queue.extend(children.into_iter().map(|c| (c, depth + 1, inside)));
        } else if !children.is_empty() {
            truncated = true;
        }

        if is_project {
            found.push(Found { dir, pin });
        }
    }
    (found, truncated)
}

fn is_skipped(name: &str) -> bool {
    name.starts_with('.') || SKIPPED.contains(&name.to_lowercase().as_str())
}

fn project(found: &Found, installed: &[String], cache: &Path) -> Project {
    let dir = &found.dir;
    let spec = found.pin.as_ref().map(|(spec, _)| spec.clone());
    let version = spec
        .as_deref()
        .and_then(|s| resolve::match_installed_cached_in(Some(cache), s, installed));
    let status = match (&spec, &version) {
        (None, _) => ProjectStatus::Unset,
        (Some(_), Some(_)) => ProjectStatus::Ready,
        (Some(s), None) if kind(s).is_some() => ProjectStatus::Missing,
        _ => ProjectStatus::Unclear,
    };
    let path = dir.display().to_string();
    Project {
        toolchain: Tool::Node.id().to_string(),
        name: dir
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned()),
        path,
        status,
        spec,
        file: found.pin.as_ref().map(|(_, f)| f.display().to_string()),
        version,
    }
}

/// What a spec is, in the order installs are chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Exact,
    Partial,
    Range,
    Alias,
}

/// `None` when the spec cannot be understood.
fn kind(spec: &str) -> Option<Kind> {
    if semver::Version::parse(spec).is_ok() {
        return Some(Kind::Exact);
    }
    let parts: Vec<&str> = spec.split('.').collect();
    if parts.len() <= 2 && parts.iter().all(|p| p.parse::<u64>().is_ok()) {
        return Some(Kind::Partial);
    }
    let lower = spec.to_ascii_lowercase();
    let codename = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphabetic());
    if matches!(
        lower.as_str(),
        "lts" | "lts/*" | "latest" | "current" | "node"
    ) || lower.strip_prefix("lts/").is_some_and(codename)
    {
        return Some(Kind::Alias);
    }
    Range::parse(spec).map(|_| Kind::Range)
}

fn needed_installs(projects: &[Project], index: Option<&[NodeRelease]>) -> Vec<NeededInstall> {
    let mut wanted: Vec<(Kind, Option<semver::Version>, usize, &str)> = projects
        .iter()
        .enumerate()
        .filter(|(_, p)| p.status == ProjectStatus::Missing)
        .filter_map(|(i, p)| {
            let spec = p.spec.as_deref()?;
            let release = index.and_then(|idx| install::resolve_spec(spec, idx).ok());
            let version = release.and_then(|r| semver::Version::parse(r.bare_version()).ok());
            Some((kind(spec)?, version, i, spec))
        })
        .collect();
    // Exact and partial versions first, then ranges and aliases. Of those, the ones that can
    // only take an old version come first, so that broader ones can share it.
    wanted.sort_by_cached_key(|(kind, version, i, _)| {
        let ceiling = (*kind >= Kind::Range).then(|| version.clone()).flatten();
        (*kind, ceiling, *i)
    });

    // (version, spec, indexes into `projects`)
    let mut chosen: Vec<(Option<semver::Version>, String, Vec<usize>)> = Vec::new();
    for (_, version, i, spec) in wanted {
        if version.is_none()
            && let Some(c) = chosen.iter_mut().find(|c| surely_matches(spec, &c.1))
        {
            c.2.push(i);
            continue;
        }
        let have: Vec<String> = chosen
            .iter()
            .filter_map(|c| c.0.as_ref().map(ToString::to_string))
            .collect();
        let covering = index
            .and_then(|idx| resolve::match_installed_with_index(spec, &have, Some(idx)))
            .and_then(|v| semver::Version::parse(&v).ok());
        let target = covering.or(version);
        let text = target
            .as_ref()
            .map_or_else(|| spec.to_string(), ToString::to_string);
        match chosen.iter_mut().find(|c| c.1 == text) {
            Some(c) => c.2.push(i),
            None => chosen.push((target, text, vec![i])),
        }
    }
    // Newest first; those without a known version keep their order at the end.
    chosen.sort_by(|a, b| b.0.cmp(&a.0));
    chosen
        .into_iter()
        .map(|(version, spec, mut members)| {
            members.sort_unstable();
            NeededInstall {
                spec,
                version: version.map(|v| v.to_string()),
                projects: members.iter().map(|&i| projects[i].path.clone()).collect(),
            }
        })
        .collect()
}

/// Without the release list: will installing `chosen` (`20.11.0`, or a partial like `20`) satisfy
/// `spec`, whichever release it turns out to be? Checks the oldest and the newest it could be.
fn surely_matches(spec: &str, chosen: &str) -> bool {
    let missing = 2usize.saturating_sub(chosen.matches('.').count());
    ["0", "99999"].iter().all(|n| {
        resolve::spec_matches(
            spec,
            &(chosen.to_string() + &format!(".{n}").repeat(missing)),
        )
    })
}

/// How folders are compared: ignoring case, a trailing separator and which separator it is.
fn key(folder: &str) -> String {
    folder
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Is `inner` the same folder as `outer`, or inside it?
fn covers(outer: &str, inner: &str) -> bool {
    let (outer, inner) = (key(outer), key(inner));
    inner
        .strip_prefix(&outer)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// `folder` without trailing separators; a drive root keeps its one.
fn tidy(folder: &str) -> &str {
    let bare = folder.trim_end_matches(['\\', '/']);
    if bare.is_empty() || bare.ends_with(':') {
        folder.get(..bare.len() + 1).unwrap_or(folder)
    } else {
        bare
    }
}

/// The list with `folder` in it; unchanged when it is already covered.
fn with_folder(mut folders: Vec<String>, folder: &str) -> Vec<String> {
    if !folders.iter().any(|f| covers(f, folder)) {
        folders.retain(|f| !covers(folder, f));
        folders.push(tidy(folder).to_string());
    }
    folders
}

pub fn add_folder(home: &Path, folder: &Path) -> Result<ProjectFolders> {
    let text = folder
        .to_str()
        .filter(|_| folder.is_absolute() && folder.is_dir())
        .ok_or_else(|| Error::Resolve(format!("{} is not a folder.", folder.display())))?;
    let file = home.join("config.toml");
    let before = config::project_folders(&file)?;
    let folders = with_folder(before.clone(), text);
    if folders != before {
        config::set_project_folders(&file, &folders)?;
    }
    Ok(ProjectFolders { folders })
}

/// Takes `folder` off the list. Nothing in the folder is touched.
pub fn remove_folder(home: &Path, folder: &str) -> Result<ProjectFolders> {
    let file = home.join("config.toml");
    let mut folders = config::project_folders(&file)?;
    let count = folders.len();
    folders.retain(|f| key(f) != key(folder));
    if folders.len() != count {
        config::set_project_folders(&file, &folders)?;
    }
    Ok(ProjectFolders { folders })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn folder_comparison_holds_for_any_text(a in any::<String>(), b in any::<String>()) {
            prop_assert!(covers(&a, &a));
            let (slash, child) = (format!("{a}\\"), format!("{a}\\{b}"));
            prop_assert!(covers(&a, &slash));
            prop_assert!(covers(&a, &child));
            let _ = (covers(&a, &b), tidy(&a));
        }

        #[test]
        fn the_folder_list_never_holds_one_folder_inside_another(
            adds in prop::collection::vec("[cC]:(\\\\[aAb]{1,2}){0,3}\\\\?", 1..8),
        ) {
            let mut list = Vec::new();
            for add in &adds {
                list = with_folder(list, add);
                prop_assert!(list.iter().any(|f| covers(f, add)));
                prop_assert_eq!(&with_folder(list.clone(), add), &list);
            }
            for (i, a) in list.iter().enumerate() {
                for (j, b) in list.iter().enumerate() {
                    prop_assert!(i == j || !covers(a, b), "{:?}", list);
                }
            }
        }

        #[test]
        fn classifying_a_spec_never_panics(spec in any::<String>()) {
            let _ = kind(&spec);
        }

        #[test]
        fn a_version_is_always_understood(a in any::<u32>(), b in any::<u32>(), c in any::<u32>()) {
            prop_assert_eq!(kind(&format!("{a}.{b}.{c}")), Some(Kind::Exact));
            prop_assert_eq!(kind(&format!("{a}.{b}")), Some(Kind::Partial));
            prop_assert_eq!(kind(&format!(">={a}")), Some(Kind::Range));
        }
    }
}
