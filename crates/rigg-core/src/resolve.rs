//! Version resolution.
//!
//! Order: env override `RIGG_<TOOL>_VERSION`, then the nearest project file
//! walking up from the start directory, then the global default from
//! `config.toml` (`[defaults]` table, e.g. `node = "22.11.0"`).
//!
//! The result keeps the raw version *spec* (e.g. `22`, `22.11.0`, `lts/*`)
//! together with where it came from.

use crate::install::{self, NodeRelease};
use crate::{Error, Result, Tool, paths};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Kinds of project files that can pin a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Nvmrc,
    NodeVersion,
    ToolVersions,
    PackageJson,
    GlobalJson,
}

impl FileKind {
    pub fn file_name(self) -> &'static str {
        match self {
            FileKind::Nvmrc => ".nvmrc",
            FileKind::NodeVersion => ".node-version",
            FileKind::ToolVersions => ".tool-versions",
            FileKind::PackageJson => "package.json",
            FileKind::GlobalJson => "global.json",
        }
    }
}

/// Where a resolved version came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Source {
    /// An environment variable such as `RIGG_NODE_VERSION`.
    Env { var: String },
    /// A project file; `path` is the full path of the file.
    File { kind: FileKind, path: PathBuf },
    /// The global default in `config.toml`.
    Global { path: PathBuf },
}

impl Source {
    /// Human readable description, e.g. `from .nvmrc in C:\code\api`.
    pub fn describe(&self) -> String {
        match self {
            Source::Env { var } => format!("from env {var}"),
            Source::File { kind, path } => match path.parent() {
                Some(dir) => format!("from {} in {}", kind.file_name(), dir.display()),
                None => format!("from {}", path.display()),
            },
            Source::Global { path } => format!("from global default ({})", path.display()),
        }
    }
}

/// A resolved version spec and its origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    pub tool: Tool,
    /// The version spec as written, normalized (trimmed, leading `v` removed).
    /// May be a partial version (`22`) or an alias (`lts/*`).
    pub spec: String,
    pub source: Source,
}

/// Resolve using the real environment and the real global config.
pub fn resolve(tool: Tool, start: &Path) -> Result<Option<Resolved>> {
    let config = paths::config_file().ok();
    resolve_with(
        tool,
        start,
        &|name| std::env::var(name).ok(),
        config.as_deref(),
    )
}

/// Resolve with an injectable environment lookup and global config path.
pub fn resolve_with(
    tool: Tool,
    start: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    global_config: Option<&Path>,
) -> Result<Option<Resolved>> {
    // 1. Environment override.
    let var = tool.env_var();
    if let Some(spec) = env(&var).and_then(|v| normalize_spec(&v)) {
        return Ok(Some(Resolved {
            tool,
            spec,
            source: Source::Env { var },
        }));
    }

    // 2. Nearest project file.
    if let Some(r) = find_project_version(tool, start)? {
        return Ok(Some(r));
    }

    // 3. Global default.
    if let Some(cfg) = global_config
        && let Some(spec) = read_global_default(tool, cfg)?
    {
        return Ok(Some(Resolved {
            tool,
            spec,
            source: Source::Global {
                path: cfg.to_path_buf(),
            },
        }));
    }
    Ok(None)
}

/// Walk up from `start` and return the first project file that pins a version.
pub fn find_project_version(tool: Tool, start: &Path) -> Result<Option<Resolved>> {
    let kinds = candidate_files(tool);
    if kinds.is_empty() {
        return Ok(None);
    }
    for dir in start.ancestors() {
        for &kind in kinds {
            let path = dir.join(kind.file_name());
            if !path.is_file() {
                continue;
            }
            let content = match std::fs::read(&path) {
                Ok(bytes) => match decode_text(&bytes) {
                    Some(c) => c,
                    // TODO: surface a warning for undecodable pin files (no logging crate yet).
                    None => continue,
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(source) => return Err(Error::Io { path, source }),
            };
            if let Some(spec) = parse_file(kind, &content) {
                return Ok(Some(Resolved {
                    tool,
                    spec,
                    source: Source::File { kind, path },
                }));
            }
        }
    }
    Ok(None)
}

/// Project files consulted for a tool, in priority order within one directory.
fn candidate_files(tool: Tool) -> &'static [FileKind] {
    match tool.version_tool() {
        Tool::Node => &[
            FileKind::Nvmrc,
            FileKind::NodeVersion,
            FileKind::ToolVersions,
            FileKind::PackageJson,
        ],
        Tool::Dotnet => &[FileKind::GlobalJson],
        _ => &[],
    }
}

fn parse_file(kind: FileKind, content: &str) -> Option<String> {
    match kind {
        FileKind::Nvmrc | FileKind::NodeVersion => parse_plain_version_file(content),
        FileKind::ToolVersions => parse_tool_versions(content),
        FileKind::PackageJson => parse_package_json(content),
        FileKind::GlobalJson => parse_global_json(content),
    }
}

/// Trim, drop a leading `v`/`V` before a digit; `None` if empty.
pub fn normalize_spec(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let mut chars = s.chars();
    let first = chars.next()?;
    if (first == 'v' || first == 'V') && chars.next().is_some_and(|c| c.is_ascii_digit()) {
        return Some(s[1..].to_string());
    }
    Some(s.to_string())
}

/// `.nvmrc` / `.node-version`: first non-empty, non-comment line.
fn parse_plain_version_file(content: &str) -> Option<String> {
    content
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .and_then(normalize_spec)
}

/// asdf `.tool-versions`: `nodejs 20.11.0 18.0.0`, first version wins.
fn parse_tool_versions(content: &str) -> Option<String> {
    for line in content.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut parts = line.split_whitespace();
        if let Some(key) = parts.next()
            && (key == "nodejs" || key == "node")
            && let Some(spec) = parts.next().and_then(normalize_spec)
        {
            return Some(spec);
        }
    }
    None
}

/// `package.json`: `volta.node`, then `devEngines.runtime`, then `engines.node`.
fn parse_package_json(content: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(content).ok()?;

    if let Some(s) = json
        .pointer("/volta/node")
        .and_then(|v| v.as_str())
        .and_then(normalize_spec)
    {
        return Some(s);
    }

    if let Some(rt) = json.pointer("/devEngines/runtime") {
        let is_node =
            |v: &serde_json::Value| v.get("name").and_then(|n| n.as_str()) == Some("node");
        let version_of = |v: &serde_json::Value| {
            v.get("version")
                .and_then(|n| n.as_str())
                .and_then(normalize_spec)
        };
        let found = match rt {
            serde_json::Value::Array(items) => {
                items.iter().find(|i| is_node(i)).and_then(version_of)
            }
            obj if is_node(obj) => version_of(obj),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }

    json.pointer("/engines/node")
        .and_then(|v| v.as_str())
        .and_then(normalize_spec)
}

/// .NET `global.json`: `sdk.version`.
fn parse_global_json(content: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(content).ok()?;
    json.pointer("/sdk/version")
        .and_then(|v| v.as_str())
        .and_then(normalize_spec)
}

fn read_global_default(tool: Tool, config: &Path) -> Result<Option<String>> {
    let text = match std::fs::read(config) {
        Ok(bytes) => decode_text(&bytes).ok_or_else(|| Error::Config {
            path: config.to_path_buf(),
            message: "not valid UTF-8 or UTF-16 text".to_string(),
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(Error::Io {
                path: config.to_path_buf(),
                source,
            });
        }
    };
    let table: toml::Table = toml::from_str(&text).map_err(|e| Error::Config {
        path: config.to_path_buf(),
        message: e.to_string(),
    })?;
    Ok(table
        .get("defaults")
        .and_then(|d| d.get(tool.version_tool().id()))
        .and_then(|v| v.as_str())
        .and_then(normalize_spec))
}

/// Decode the bytes of a text file: strips a UTF-8 BOM and decodes UTF-16 LE/BE that starts
/// with a BOM (what PowerShell 5 `echo 20 > .nvmrc` writes). Anything else that is not valid
/// UTF-8 gives `None`.
pub(crate) fn decode_text(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return decode_utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return decode_utf16(rest, u16::from_be_bytes);
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

fn decode_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes.as_chunks::<2>().0.iter().map(|c| unit(*c));
    char::decode_utf16(units)
        .collect::<std::result::Result<String, _>>()
        .ok()
}

/// An npm-style semver range (`>=20`, `^22.1`, `~24.11`, `20.x`, `20 || 22`, `>=18 <21`,
/// `18 - 20`, `*`): `||` separates alternatives, whitespace separated comparators are ANDed.
pub(crate) struct Range(Vec<semver::VersionReq>);

impl Range {
    pub(crate) fn parse(spec: &str) -> Option<Range> {
        let alternatives: Option<Vec<_>> = spec.split("||").map(parse_and_set).collect();
        Some(Range(alternatives?))
    }

    pub(crate) fn matches(&self, v: &semver::Version) -> bool {
        self.0.iter().any(|r| r.matches(v))
    }
}

/// One whitespace separated AND-set, translated into a `semver::VersionReq`.
fn parse_and_set(set: &str) -> Option<semver::VersionReq> {
    // Glue a lone operator to the version after it (`>= 20`) and expand `A - B`.
    let mut tokens: Vec<String> = Vec::new();
    let mut words = set.split_whitespace();
    while let Some(w) = words.next() {
        if w == "-" {
            let lo = tokens.pop()?;
            let hi = words.next()?;
            tokens.push(format!(">={lo}"));
            tokens.push(format!("<={hi}"));
        } else if w.chars().all(|c| "<>=^~".contains(c)) {
            tokens.push(format!("{w}{}", words.next()?));
        } else {
            tokens.push(w.to_string());
        }
    }
    if tokens.is_empty() {
        return None;
    }
    let comparators: Option<Vec<String>> = tokens.iter().map(|t| translate_comparator(t)).collect();
    semver::VersionReq::parse(&comparators?.join(", ")).ok()
}

fn translate_comparator(token: &str) -> Option<String> {
    let op_len = token
        .find(|c: char| !"<>=^~".contains(c))
        .unwrap_or(token.len());
    let (op, ver) = token.split_at(op_len);
    if !matches!(op, "" | ">=" | "<=" | ">" | "<" | "=" | "^" | "~") {
        return None;
    }
    let ver = ver.strip_prefix(['v', 'V']).unwrap_or(ver);
    if ver.is_empty() {
        return None;
    }
    // Prerelease / build metadata: only valid on a full version, passed through.
    if ver.contains(['-', '+']) {
        let full = semver::Version::parse(ver).ok()?;
        return Some(format!("{}{full}", if op.is_empty() { "=" } else { op }));
    }
    let mut parts: Vec<String> = Vec::new();
    for p in ver.split('.') {
        if matches!(p, "x" | "X" | "*") {
            break; // everything after a wildcard is a wildcard too
        }
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse::<u64>().ok()?;
        parts.push(p.to_string());
    }
    if parts.len() > 3 {
        return None;
    }
    if parts.is_empty() {
        return Some("*".to_string());
    }
    let op = if op.is_empty() { "=" } else { op };
    Some(format!("{op}{}", parts.join(".")))
}

fn is_partial(spec: &str) -> bool {
    !spec.is_empty() && spec.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Does `version` (e.g. `22.11.0`) satisfy `spec`? `spec` may be an exact version, a partial
/// (`22`, `22.11`) or an npm-style range (`>=20`, `^22.1`, `20 || 22`, ...). Aliases such as
/// `lts/*` need the release index and never match here. Garbage never matches.
pub fn spec_matches(spec: &str, version: &str) -> bool {
    let Some(spec) = normalize_spec(spec) else {
        return false;
    };
    let version = version.trim();
    let version = version.strip_prefix('v').unwrap_or(version);
    if spec == version {
        return true;
    }
    if is_partial(&spec) {
        return version.starts_with(&format!("{}.", spec.trim_end_matches('.')));
    }
    if is_alias(&spec) {
        return false;
    }
    match (Range::parse(&spec), semver::Version::parse(version)) {
        (Some(range), Ok(v)) => range.matches(&v),
        _ => false,
    }
}

/// Pick the installed version that satisfies `spec`: an exact match, or for a
/// partial spec like `22` / `22.11` the highest installed version with that
/// prefix, or for an npm-style range (`>=20`, `^22.1`, `20 || 22`) the highest installed
/// version satisfying it. Aliases such as `lts/*` cannot be matched locally and give `None`;
/// use [`match_installed_with_index`] for those.
pub fn match_installed(spec: &str, installed: &[String]) -> Option<String> {
    let spec = normalize_spec(spec)?;
    if installed.contains(&spec) {
        return Some(spec);
    }
    if is_partial(&spec) {
        let prefix = format!("{}.", spec.trim_end_matches('.'));
        return newest(installed.iter().filter(|v| v.starts_with(&prefix)));
    }
    if is_alias(&spec) {
        return None;
    }
    let range = Range::parse(&spec)?;
    newest(
        installed
            .iter()
            .filter(|v| semver::Version::parse(v).is_ok_and(|ver| range.matches(&ver))),
    )
}

/// True for the alias specs (`lts`, `lts/*`, `lts/<codename>`, `latest`, `current`,
/// `node`) that need the release index to be matched precisely.
pub fn is_alias(spec: &str) -> bool {
    let s = spec.trim().to_ascii_lowercase();
    s.starts_with("lts") || matches!(s.as_str(), "latest" | "current" | "node")
}

fn newest<'a>(it: impl Iterator<Item = &'a String>) -> Option<String> {
    it.max_by(
        |a, b| match (semver::Version::parse(a), semver::Version::parse(b)) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            _ => a.cmp(b),
        },
    )
    .cloned()
}

/// Like [`match_installed`], but also understands the aliases `lts/*`, `lts/<codename>`,
/// `latest` and `current` by consulting a release `index`.
///
/// With an index: the alias is resolved among the *installed* releases listed in it.
/// Without one (`None`): `lts/*`, `lts`, `latest`, `current` and `node` pick the newest
/// installed version (best effort: we cannot tell which installed versions are LTS), and
/// `lts/<codename>` is reported as not installed.
pub fn match_installed_with_index(
    spec: &str,
    installed: &[String],
    index: Option<&[NodeRelease]>,
) -> Option<String> {
    if let Some(v) = match_installed(spec, installed) {
        return Some(v);
    }
    if !is_alias(spec) {
        return None;
    }
    let Some(index) = index else {
        let s = spec.trim().to_ascii_lowercase();
        return match s.as_str() {
            "lts" | "lts/*" | "latest" | "current" | "node" => newest(installed.iter()),
            _ => None,
        };
    };
    let have: Vec<NodeRelease> = index
        .iter()
        .filter(|r| installed.iter().any(|i| i == r.bare_version()))
        .cloned()
        .collect();
    install::resolve_spec(spec, &have)
        .ok()
        .map(|r| r.bare_version().to_string())
}

/// The release index cached under `<RIGG_HOME>\cache`, of any age, never touching the
/// network: `index.json` (written by the CLI), else `node-index.json` (written by the
/// installer).
pub fn load_cached_index() -> Option<Vec<NodeRelease>> {
    load_cached_index_in(&paths::cache_dir().ok()?)
}

/// [`load_cached_index`] for an explicit cache directory (`<home>\cache`).
pub fn load_cached_index_in(cache_dir: &Path) -> Option<Vec<NodeRelease>> {
    ["index.json", "node-index.json"].iter().find_map(|n| {
        let body = std::fs::read(cache_dir.join(n)).ok()?;
        install::index::parse_index(&body).ok()
    })
}

/// [`match_installed_with_index`] using the cached index. The index is only read when
/// `spec` is an alias that numeric matching could not resolve.
pub fn match_installed_cached(spec: &str, installed: &[String]) -> Option<String> {
    match_installed_cached_in(paths::cache_dir().ok().as_deref(), spec, installed)
}

/// [`match_installed_cached`] with an explicit cache directory (`None`: no index).
pub fn match_installed_cached_in(
    cache_dir: Option<&Path>,
    spec: &str,
    installed: &[String],
) -> Option<String> {
    if let Some(v) = match_installed(spec, installed) {
        return Some(v);
    }
    if !is_alias(spec) {
        return None;
    }
    let index = cache_dir.and_then(load_cached_index_in);
    match_installed_with_index(spec, installed, index.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn resolve_node(dir: &Path) -> Option<Resolved> {
        resolve_with(Tool::Node, dir, &no_env, None).unwrap()
    }

    fn file_kind(r: &Resolved) -> FileKind {
        match &r.source {
            Source::File { kind, .. } => *kind,
            other => panic!("expected file source, got {other:?}"),
        }
    }

    #[test]
    fn nvmrc_with_v_prefix_and_trailing_newline() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "v20.11.1 \r\n\n").unwrap();
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "20.11.1");
        assert_eq!(file_kind(&r), FileKind::Nvmrc);
        assert_eq!(
            r.source,
            Source::File {
                kind: FileKind::Nvmrc,
                path: t.path().join(".nvmrc")
            }
        );
    }

    #[test]
    fn nvmrc_lts_alias_is_kept_as_spec() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "lts/*\n").unwrap();
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "lts/*");
        let t2 = TempDir::new().unwrap();
        fs::write(t2.path().join(".nvmrc"), "lts/iron").unwrap();
        assert_eq!(resolve_node(t2.path()).unwrap().spec, "lts/iron");
    }

    #[test]
    fn node_version_file() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".node-version"), "18\n").unwrap();
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "18");
        assert_eq!(file_kind(&r), FileKind::NodeVersion);
    }

    #[test]
    fn tool_versions_nodejs_key() {
        let t = TempDir::new().unwrap();
        fs::write(
            t.path().join(".tool-versions"),
            "# comment\npython 3.12.0\nnodejs 20.9.0 18.0.0 # trailing\n",
        )
        .unwrap();
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "20.9.0");
        assert_eq!(file_kind(&r), FileKind::ToolVersions);
    }

    #[test]
    fn tool_versions_without_node_is_skipped() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".tool-versions"), "python 3.12.0\n").unwrap();
        fs::write(t.path().join(".nvmrc"), "22\n").unwrap();
        // .nvmrc wins anyway in the same dir; check parse directly too.
        assert_eq!(parse_tool_versions("python 3.12.0\n"), None);
        assert_eq!(resolve_node(t.path()).unwrap().spec, "22");
    }

    #[test]
    fn package_json_volta() {
        let t = TempDir::new().unwrap();
        fs::write(
            t.path().join("package.json"),
            r#"{"volta":{"node":"20.10.0"},"engines":{"node":">=18"}}"#,
        )
        .unwrap();
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "20.10.0");
        assert_eq!(file_kind(&r), FileKind::PackageJson);
    }

    #[test]
    fn package_json_dev_engines_object_and_array() {
        let t = TempDir::new().unwrap();
        fs::write(
            t.path().join("package.json"),
            r#"{"devEngines":{"runtime":{"name":"node","version":"^22.0.0"}},"engines":{"node":">=18"}}"#,
        )
        .unwrap();
        assert_eq!(resolve_node(t.path()).unwrap().spec, "^22.0.0");

        let t2 = TempDir::new().unwrap();
        fs::write(
            t2.path().join("package.json"),
            r#"{"devEngines":{"runtime":[{"name":"bun","version":"1"},{"name":"node","version":"22.1.0"}]}}"#,
        )
        .unwrap();
        assert_eq!(resolve_node(t2.path()).unwrap().spec, "22.1.0");
    }

    #[test]
    fn package_json_engines_node() {
        let t = TempDir::new().unwrap();
        fs::write(
            t.path().join("package.json"),
            r#"{"name":"x","engines":{"node":">=18.0.0"}}"#,
        )
        .unwrap();
        assert_eq!(resolve_node(t.path()).unwrap().spec, ">=18.0.0");
    }

    #[test]
    fn package_json_without_node_pin_keeps_walking_up() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "20\n").unwrap();
        let sub = t.path().join("pkg");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("package.json"), r#"{"name":"x"}"#).unwrap();
        let r = resolve_node(&sub).unwrap();
        assert_eq!(r.spec, "20");
        assert_eq!(file_kind(&r), FileKind::Nvmrc);
    }

    #[test]
    fn nearer_file_beats_farther() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "18\n").unwrap();
        let sub = t.path().join("a").join("b");
        fs::create_dir_all(&sub).unwrap();
        fs::write(t.path().join("a").join(".node-version"), "20\n").unwrap();
        let r = resolve_node(&sub).unwrap();
        assert_eq!(r.spec, "20");
        assert_eq!(file_kind(&r), FileKind::NodeVersion);
    }

    #[test]
    fn finds_file_in_ancestor() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "16\n").unwrap();
        let sub = t.path().join("x").join("y").join("z");
        fs::create_dir_all(&sub).unwrap();
        assert_eq!(resolve_node(&sub).unwrap().spec, "16");
    }

    #[test]
    fn env_beats_file() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "18\n").unwrap();
        let env = |name: &str| (name == "RIGG_NODE_VERSION").then(|| " v22.0.0\n".to_string());
        let r = resolve_with(Tool::Node, t.path(), &env, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "22.0.0");
        assert_eq!(
            r.source,
            Source::Env {
                var: "RIGG_NODE_VERSION".into()
            }
        );
    }

    #[test]
    fn npm_resolves_through_node_env_var() {
        let t = TempDir::new().unwrap();
        let env = |name: &str| (name == "RIGG_NODE_VERSION").then(|| "20.1.0".to_string());
        let r = resolve_with(Tool::Npm, t.path(), &env, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "20.1.0");
        assert_eq!(r.tool, Tool::Npm);
    }

    #[test]
    fn empty_env_value_is_ignored() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "18\n").unwrap();
        let env = |name: &str| (name == "RIGG_NODE_VERSION").then(|| "  ".to_string());
        let r = resolve_with(Tool::Node, t.path(), &env, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "18");
    }

    #[test]
    fn global_default_is_last_resort() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        fs::write(&cfg, "[defaults]\nnode = \"22.11.0\"\n").unwrap();
        let project = t.path().join("project");
        fs::create_dir(&project).unwrap();

        // Without a project file the global default applies (assuming no
        // stray version files exist in the system temp ancestors).
        let r = resolve_with(Tool::Node, &project, &no_env, Some(&cfg)).unwrap();
        if let Some(r) = r
            && let Source::Global { path } = &r.source
        {
            assert_eq!(path, &cfg);
            assert_eq!(r.spec, "22.11.0");
        }

        // A project file beats the global default.
        fs::write(project.join(".nvmrc"), "20\n").unwrap();
        let r = resolve_with(Tool::Node, &project, &no_env, Some(&cfg))
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "20");
    }

    #[test]
    fn dotnet_reads_global_json() {
        let t = TempDir::new().unwrap();
        fs::write(
            t.path().join("global.json"),
            r#"{"sdk":{"version":"8.0.100"}}"#,
        )
        .unwrap();
        let r = resolve_with(Tool::Dotnet, t.path(), &no_env, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "8.0.100");
    }

    #[test]
    fn describe_mentions_file_and_dir() {
        let t = TempDir::new().unwrap();
        fs::write(t.path().join(".nvmrc"), "20\n").unwrap();
        let d = resolve_node(t.path()).unwrap().source.describe();
        assert!(d.starts_with("from .nvmrc in "), "{d}");
    }

    #[test]
    fn match_installed_exact_and_partial() {
        let inst: Vec<String> = ["20.9.0", "22.1.0", "22.11.0", "22.2.0"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(match_installed("22.1.0", &inst).as_deref(), Some("22.1.0"));
        assert_eq!(match_installed("v22", &inst).as_deref(), Some("22.11.0"));
        assert_eq!(match_installed("22.1", &inst).as_deref(), Some("22.1.0"));
        assert_eq!(match_installed("18", &inst), None);
        assert_eq!(match_installed("lts/*", &inst), None);
    }

    fn fixture_index() -> Vec<NodeRelease> {
        install::index::parse_index(include_bytes!("install/fixtures/index.json")).unwrap()
    }

    fn inst(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn aliases_with_index() {
        let idx = fixture_index();
        // 24.12.0 Krypton, 22.12.0 Jod, 25.0.0 (not LTS), 26.13.1 (not LTS), 20.19.6 Iron
        let have = inst(&["24.12.0", "22.12.0", "25.0.0", "20.19.6"]);
        let m = |s: &str| match_installed_with_index(s, &have, Some(&idx));
        assert_eq!(m("lts/*").as_deref(), Some("24.12.0"));
        assert_eq!(m("lts").as_deref(), Some("24.12.0"));
        assert_eq!(m("LTS/Jod").as_deref(), Some("22.12.0"));
        assert_eq!(m("lts/krypton").as_deref(), Some("24.12.0"));
        assert_eq!(m("lts/iron").as_deref(), Some("20.19.6"));
        assert_eq!(m("lts/nope"), None);
        assert_eq!(m("latest").as_deref(), Some("25.0.0"));
        assert_eq!(m("current").as_deref(), Some("25.0.0"));
        // numeric specs still work and non-aliases are unaffected
        assert_eq!(m("22").as_deref(), Some("22.12.0"));
        assert_eq!(m("18"), None);
        assert_eq!(m("^22").as_deref(), Some("22.12.0"));
        // an installed version missing from the index is ignored for aliases
        let odd = inst(&["99.0.0"]);
        assert_eq!(match_installed_with_index("lts/*", &odd, Some(&idx)), None);
    }

    #[test]
    fn aliases_without_index() {
        let have = inst(&["20.9.0", "22.12.0", "22.2.0"]);
        let m = |s: &str| match_installed_with_index(s, &have, None);
        assert_eq!(m("lts/*").as_deref(), Some("22.12.0"));
        assert_eq!(m("lts").as_deref(), Some("22.12.0"));
        assert_eq!(m("latest").as_deref(), Some("22.12.0"));
        assert_eq!(m("current").as_deref(), Some("22.12.0"));
        assert_eq!(m("lts/jod"), None);
        assert_eq!(m("lts/*").is_some(), !have.is_empty());
        assert_eq!(match_installed_with_index("lts/*", &[], None), None);
        assert_eq!(match_installed_with_index("latest", &[], None), None);
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use proptest::prelude::*;

    const PIN_FILES: [&str; 5] = [
        ".nvmrc",
        ".node-version",
        ".tool-versions",
        "package.json",
        "global.json",
    ];

    /// True when an ancestor of `dir` holds a version pin file, which would leak into tests that
    /// expect "no project file" (e.g. a stray `.nvmrc` in the user's temp folder).
    fn ancestors_have_pin_files(dir: &Path) -> bool {
        dir.ancestors()
            .skip(1)
            .any(|a| PIN_FILES.iter().any(|f| a.join(f).is_file()))
    }

    fn write(dir: &Path, name: &str, content: impl AsRef<[u8]>) {
        fs::write(dir.join(name), content).unwrap();
    }

    fn resolve_dotnet(dir: &Path) -> Option<Resolved> {
        resolve_with(Tool::Dotnet, dir, &no_env, None).unwrap()
    }

    fn rel(version: &str, lts: Option<&str>) -> NodeRelease {
        NodeRelease {
            version: format!("v{version}"),
            date: "2024-01-01".into(),
            lts: lts.map(str::to_string),
            files: vec![],
            security: false,
        }
    }

    // --- FileKind / Source --------------------------------------------------------------

    #[test]
    fn file_kind_names_and_serde() {
        let all = [
            (FileKind::Nvmrc, ".nvmrc", "nvmrc"),
            (FileKind::NodeVersion, ".node-version", "node_version"),
            (FileKind::ToolVersions, ".tool-versions", "tool_versions"),
            (FileKind::PackageJson, "package.json", "package_json"),
            (FileKind::GlobalJson, "global.json", "global_json"),
        ];
        for (k, name, wire) in all {
            assert_eq!(k.file_name(), name);
            assert_eq!(serde_json::to_string(&k).unwrap(), format!("\"{wire}\""));
            assert_eq!(
                serde_json::from_str::<FileKind>(&format!("\"{wire}\"")).unwrap(),
                k
            );
        }
    }

    #[test]
    fn source_describe_every_variant() {
        let env = Source::Env {
            var: "RIGG_NODE_VERSION".into(),
        };
        assert_eq!(env.describe(), "from env RIGG_NODE_VERSION");

        let dir = Path::new("proj").join("api");
        let file = Source::File {
            kind: FileKind::ToolVersions,
            path: dir.join(".tool-versions"),
        };
        assert_eq!(
            file.describe(),
            format!("from .tool-versions in {}", dir.display())
        );

        // A path with no parent falls back to the bare path.
        let orphan = Source::File {
            kind: FileKind::Nvmrc,
            path: PathBuf::new(),
        };
        assert_eq!(orphan.describe(), "from ");

        let global = Source::Global {
            path: PathBuf::from("cfg").join("config.toml"),
        };
        assert_eq!(
            global.describe(),
            format!(
                "from global default ({})",
                Path::new("cfg").join("config.toml").display()
            )
        );
    }

    #[test]
    fn source_serializes_with_a_type_tag() {
        let v = serde_json::to_value(Source::Env { var: "X".into() }).unwrap();
        assert_eq!(v["type"], "env");
        assert_eq!(v["var"], "X");
        let v = serde_json::to_value(Source::File {
            kind: FileKind::Nvmrc,
            path: PathBuf::from("a"),
        })
        .unwrap();
        assert_eq!(v["type"], "file");
        assert_eq!(v["kind"], "nvmrc");
        let v = serde_json::to_value(Source::Global {
            path: PathBuf::from("a"),
        })
        .unwrap();
        assert_eq!(v["type"], "global");
        // Round trip.
        let r = Resolved {
            tool: Tool::Node,
            spec: "22".into(),
            source: Source::Env { var: "V".into() },
        };
        let back: Resolved = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }

    // --- normalize_spec -------------------------------------------------------------------

    #[test]
    fn normalize_spec_table() {
        let cases: [(&str, Option<&str>); 18] = [
            ("", None),
            ("   ", None),
            ("\t\r\n", None),
            ("22", Some("22")),
            ("v22", Some("22")),
            ("V22.1.0", Some("22.1.0")),
            ("  v22.1.0 \r\n", Some("22.1.0")),
            ("v", Some("v")),
            ("V", Some("V")),
            ("vx", Some("vx")),
            ("vv1", Some("vv1")),
            ("v lts", Some("v lts")),
            ("lts/*", Some("lts/*")),
            ("LTS/Iron", Some("LTS/Iron")),
            ("latest", Some("latest")),
            (">=18 <21", Some(">=18 <21")),
            ("v1\u{e9}", Some("1\u{e9}")),
            ("\u{65e5}\u{672c}", Some("\u{65e5}\u{672c}")),
        ];
        for (raw, want) in cases {
            assert_eq!(normalize_spec(raw).as_deref(), want, "{raw:?}");
        }
    }

    // --- project files: parsing edge cases -----------------------------------------------

    #[test]
    fn nvmrc_crlf_comments_and_blank_lines() {
        let t = TempDir::new().unwrap();
        write(
            t.path(),
            ".nvmrc",
            "# pinned by ci\r\n\r\n   \r\nv20.11.1\r\n# end\r\n",
        );
        assert_eq!(resolve_node(t.path()).unwrap().spec, "20.11.1");
    }

    #[test]
    fn nvmrc_takes_only_the_first_real_line() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "18\n20\n");
        assert_eq!(resolve_node(t.path()).unwrap().spec, "18");
    }

    #[test]
    fn empty_or_comment_only_pin_file_falls_through_to_the_next_candidate() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "");
        write(t.path(), ".node-version", "# nothing here\n\n");
        write(t.path(), ".tool-versions", "python 3.12\n");
        write(t.path(), "package.json", r#"{"engines":{"node":"^20"}}"#);
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "^20");
        assert_eq!(file_kind(&r), FileKind::PackageJson);
    }

    #[test]
    fn candidate_priority_inside_one_directory() {
        let t = TempDir::new().unwrap();
        write(t.path(), "package.json", r#"{"engines":{"node":"4"}}"#);
        assert_eq!(
            file_kind(&resolve_node(t.path()).unwrap()),
            FileKind::PackageJson
        );
        write(t.path(), ".tool-versions", "nodejs 3\n");
        assert_eq!(
            file_kind(&resolve_node(t.path()).unwrap()),
            FileKind::ToolVersions
        );
        write(t.path(), ".node-version", "2\n");
        assert_eq!(
            file_kind(&resolve_node(t.path()).unwrap()),
            FileKind::NodeVersion
        );
        write(t.path(), ".nvmrc", "1\n");
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(file_kind(&r), FileKind::Nvmrc);
        assert_eq!(r.spec, "1");
    }

    #[test]
    fn a_directory_named_like_a_pin_file_is_ignored() {
        let t = TempDir::new().unwrap();
        fs::create_dir(t.path().join(".nvmrc")).unwrap();
        write(t.path(), ".node-version", "19\n");
        let r = resolve_node(t.path()).unwrap();
        assert_eq!(r.spec, "19");
        assert_eq!(file_kind(&r), FileKind::NodeVersion);
    }

    #[test]
    fn utf16_le_with_bom_pin_file_is_decoded() {
        // `echo 20 > .nvmrc` in Windows PowerShell 5 writes UTF-16 LE with a BOM (B6).
        let t = TempDir::new().unwrap();
        let utf16: Vec<u8> = "\u{feff}20\r\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        write(t.path(), ".nvmrc", utf16);
        let r = resolve_with(Tool::Node, t.path(), &no_env, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "20");
    }

    #[test]
    fn an_undecodable_project_file_is_skipped_not_an_error() {
        // B6: skip, then keep walking / fall through to the global default.
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", [0xff, 0x00, 0xfd]);
        let cfg = t.path().join("config.toml");
        write(t.path(), "config.toml", "[defaults]\nnode = \"22\"\n");
        let r = resolve_with(Tool::Node, t.path(), &no_env, Some(&cfg))
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "22");
        assert!(matches!(r.source, Source::Global { .. }));
    }

    fn utf16(s: &str, le: bool) -> Vec<u8> {
        let mut out = if le {
            vec![0xff, 0xfe]
        } else {
            vec![0xfe, 0xff]
        };
        for u in s.encode_utf16() {
            out.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
        }
        out
    }

    #[test]
    fn utf16_pin_files_with_a_bom_are_decoded() {
        for le in [true, false] {
            let t = TempDir::new().unwrap();
            write(t.path(), ".nvmrc", utf16("20\r\n", le));
            assert_eq!(resolve_node(t.path()).unwrap().spec, "20");
            let t2 = TempDir::new().unwrap();
            write(
                t2.path(),
                "package.json",
                utf16("{\"engines\":{\"node\":\">=18\"}}", le),
            );
            assert_eq!(resolve_node(t2.path()).unwrap().spec, ">=18");
        }
    }

    #[test]
    fn utf16_with_an_odd_byte_count_or_lone_surrogate_is_skipped() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", [0xff, 0xfe, b'2', 0x00, b'0']);
        assert!(resolve_node(t.path()).is_none());
        let t2 = TempDir::new().unwrap();
        write(t2.path(), ".nvmrc", [0xff, 0xfe, 0x00, 0xd8]);
        assert!(resolve_node(t2.path()).is_none());
    }

    #[test]
    fn global_default_with_a_utf8_bom() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        write(
            t.path(),
            "config.toml",
            "\u{feff}[defaults]\nnode = \"22\"\n",
        );
        let r = resolve_with(Tool::Node, t.path(), &no_env, Some(&cfg))
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "22");
    }

    #[test]
    fn nvmrc_with_utf8_bom() {
        // Repro: Notepad "UTF-8 with BOM" / PowerShell 7 `Set-Content -Encoding utf8BOM`.
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "\u{feff}v20.11.1\r\n");
        assert_eq!(resolve_node(t.path()).unwrap().spec, "20.11.1");
        let t2 = TempDir::new().unwrap();
        write(t2.path(), ".node-version", "\u{feff}18\n");
        assert_eq!(resolve_node(t2.path()).unwrap().spec, "18");
    }

    #[test]
    fn package_json_with_utf8_bom() {
        let t = TempDir::new().unwrap();
        write(
            t.path(),
            "package.json",
            "\u{feff}{\"engines\":{\"node\":\">=18\"}}",
        );
        assert_eq!(resolve_node(t.path()).unwrap().spec, ">=18");
    }

    #[test]
    fn tool_versions_and_global_json_with_utf8_bom() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".tool-versions", "\u{feff}nodejs 20.9.0\n");
        assert_eq!(resolve_node(t.path()).unwrap().spec, "20.9.0");
        let t2 = TempDir::new().unwrap();
        write(
            t2.path(),
            "global.json",
            "\u{feff}{\"sdk\":{\"version\":\"8.0.100\"}}",
        );
        assert_eq!(resolve_dotnet(t2.path()).unwrap().spec, "8.0.100");
    }

    #[test]
    fn tool_versions_forms() {
        let cases: [(&str, Option<&str>); 12] = [
            ("nodejs 20.9.0\n", Some("20.9.0")),
            ("node 20.9.0\n", Some("20.9.0")),
            ("nodejs\tv18.1.0\n", Some("18.1.0")),
            ("nodejs 20.9.0 18.0.0 16.0.0\n", Some("20.9.0")),
            ("python 3\r\nnodejs 22.1.0\r\n", Some("22.1.0")),
            ("# nodejs 99\nnodejs 22\n", Some("22")),
            ("nodejs 22 # the LTS\n", Some("22")),
            ("  nodejs   lts/*  \n", Some("lts/*")),
            ("nodejs\n", None),
            ("nodejs # only a comment\n", None),
            ("#nodejs 20\npython 3\n", None),
            ("", None),
        ];
        for (content, want) in cases {
            assert_eq!(parse_tool_versions(content).as_deref(), want, "{content:?}");
        }
    }

    #[test]
    fn tool_versions_skips_a_node_line_without_version_and_keeps_looking() {
        assert_eq!(
            parse_tool_versions("nodejs\nnode 18.0.0\n").as_deref(),
            Some("18.0.0")
        );
    }

    #[test]
    fn package_json_priority_and_fallbacks() {
        let cases: [(&str, Option<&str>); 17] = [
            (
                r#"{"volta":{"node":"20.1.0"},"devEngines":{"runtime":{"name":"node","version":"22"}},"engines":{"node":"18"}}"#,
                Some("20.1.0"),
            ),
            (
                r#"{"devEngines":{"runtime":{"name":"node","version":"22"}},"engines":{"node":"18"}}"#,
                Some("22"),
            ),
            (
                r#"{"devEngines":{"runtime":{"name":"deno","version":"2"}},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (
                r#"{"devEngines":{"runtime":[{"name":"deno","version":"2"}]},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (
                r#"{"devEngines":{"runtime":[{"name":"node"}]},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (
                r#"{"devEngines":{"runtime":"node"},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (
                r#"{"devEngines":{"runtime":{"name":"node","version":""}},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (
                r#"{"devEngines":{"runtime":[{"name":"node","version":" v21 "}]}}"#,
                Some("21"),
            ),
            (
                r#"{"volta":{"node":20},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (
                r#"{"volta":{"node":"  "},"engines":{"node":"18"}}"#,
                Some("18"),
            ),
            (r#"{"engines":{"node":18}}"#, None),
            (r#"{"engines":{"npm":"10"}}"#, None),
            (r#"{"engines":"node"}"#, None),
            (r#"[]"#, None),
            (r#"null"#, None),
            ("", None),
            ("{ not json", None),
        ];
        for (content, want) in cases {
            assert_eq!(parse_package_json(content).as_deref(), want, "{content}");
        }
    }

    #[test]
    fn package_json_unicode_and_crlf() {
        let json = "{\r\n  \"name\": \"caf\\u00e9-\u{65e5}\u{672c}\",\r\n  \"engines\": { \"node\": \"^22\" }\r\n}\r\n";
        assert_eq!(parse_package_json(json).as_deref(), Some("^22"));
    }

    #[test]
    fn invalid_package_json_keeps_walking_up() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "17\n");
        let sub = t.path().join("pkg");
        fs::create_dir(&sub).unwrap();
        write(&sub, "package.json", "{ broken");
        assert_eq!(resolve_node(&sub).unwrap().spec, "17");
    }

    #[test]
    fn global_json_forms() {
        let cases: [(&str, Option<&str>); 6] = [
            (
                r#"{"sdk":{"version":"8.0.100","rollForward":"latestMinor"}}"#,
                Some("8.0.100"),
            ),
            (r#"{"sdk":{"version":" 9.0.0 "}}"#, Some("9.0.0")),
            (r#"{"sdk":{}}"#, None),
            (r#"{"sdk":{"version":8}}"#, None),
            (r#"{}"#, None),
            ("garbage", None),
        ];
        for (content, want) in cases {
            assert_eq!(parse_global_json(content).as_deref(), want, "{content}");
        }
    }

    #[test]
    fn dotnet_walks_up_and_ignores_node_files() {
        let t = TempDir::new().unwrap();
        write(t.path(), "global.json", r#"{"sdk":{"version":"8.0.100"}}"#);
        let sub = t.path().join("src").join("app");
        fs::create_dir_all(&sub).unwrap();
        write(&sub, ".nvmrc", "22\n");
        let r = resolve_dotnet(&sub).unwrap();
        assert_eq!(r.spec, "8.0.100");
        assert_eq!(file_kind(&r), FileKind::GlobalJson);
    }

    #[test]
    fn tools_without_project_files_never_look_at_the_disk() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "22\n");
        write(t.path(), "package.json", r#"{"engines":{"node":"18"}}"#);
        for tool in [Tool::Bun, Tool::Pnpm, Tool::Yarn] {
            assert!(find_project_version(tool, t.path()).unwrap().is_none());
        }
        // Even a nonexistent start directory is fine.
        assert!(
            find_project_version(Tool::Bun, &t.path().join("missing"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn nonexistent_start_directory_still_finds_files_in_existing_ancestors() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "16\n");
        let ghost = t.path().join("does").join("not").join("exist");
        assert_eq!(resolve_node(&ghost).unwrap().spec, "16");
    }

    #[test]
    fn unicode_and_spaces_in_directory_names() {
        let t = TempDir::new().unwrap();
        let dir = t
            .path()
            .join("Jos\u{e9} \u{dc}ser")
            .join("\u{65e5}\u{672c}\u{8a9e} project");
        fs::create_dir_all(&dir).unwrap();
        write(&dir, ".nvmrc", "20\n");
        let r = resolve_node(&dir).unwrap();
        assert_eq!(r.spec, "20");
        assert!(
            r.source
                .describe()
                .contains("\u{65e5}\u{672c}\u{8a9e} project")
        );
    }

    #[test]
    fn very_long_directory_chain() {
        let t = TempDir::new().unwrap();
        write(t.path(), ".nvmrc", "14\n");
        let mut deep = t.path().to_path_buf();
        for i in 0..14 {
            deep = deep.join(format!("segment-number-{i:02}-{}", "x".repeat(20)));
        }
        assert!(deep.as_os_str().len() > 400, "path must exceed MAX_PATH");
        fs::create_dir_all(&deep).unwrap();
        assert_eq!(resolve_node(&deep).unwrap().spec, "14");
        write(&deep, ".node-version", "15\n");
        assert_eq!(resolve_node(&deep).unwrap().spec, "15");
    }

    // --- env / global config --------------------------------------------------------------

    #[test]
    fn env_var_per_tool_and_garbage_values_are_passed_through() {
        let t = TempDir::new().unwrap();
        let env = |name: &str| match name {
            "RIGG_BUN_VERSION" => Some("v1.2.3".to_string()),
            "RIGG_DOTNET_VERSION" => Some("lts/*".to_string()),
            "RIGG_PNPM_VERSION" => Some("v".to_string()),
            _ => None,
        };
        let get = |tool| {
            resolve_with(tool, t.path(), &env, None)
                .unwrap()
                .unwrap_or_else(|| panic!("{tool}"))
        };
        assert_eq!(get(Tool::Bun).spec, "1.2.3");
        assert_eq!(
            get(Tool::Bun).source,
            Source::Env {
                var: "RIGG_BUN_VERSION".into()
            }
        );
        assert_eq!(get(Tool::Dotnet).spec, "lts/*");
        assert_eq!(get(Tool::Pnpm).spec, "v");
    }

    #[test]
    fn env_beats_global_and_global_is_not_even_read() {
        let t = TempDir::new().unwrap();
        // A broken config would be an error if it were consulted.
        write(t.path(), "config.toml", "= = broken");
        let cfg = t.path().join("config.toml");
        let env = |name: &str| (name == "RIGG_BUN_VERSION").then(|| "1.0.0".to_string());
        let r = resolve_with(Tool::Bun, t.path(), &env, Some(&cfg))
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "1.0.0");
    }

    #[test]
    fn global_default_for_tools_without_project_files() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        write(
            t.path(),
            "config.toml",
            "[defaults]\nnode = \"v22.11.0\"\nbun = \" 1.2 \"\npnpm = \"10\"\n",
        );
        let get = |tool| resolve_with(tool, t.path(), &no_env, Some(&cfg)).unwrap();
        let bun = get(Tool::Bun).unwrap();
        assert_eq!(bun.spec, "1.2");
        assert_eq!(bun.source, Source::Global { path: cfg.clone() });
        assert_eq!(get(Tool::Pnpm).unwrap().spec, "10");
        assert!(get(Tool::Yarn).is_none(), "no entry for yarn");
        assert!(get(Tool::Dotnet).is_none() || ancestors_have_pin_files(t.path()));
    }

    #[test]
    fn global_default_node_and_npm_share_the_node_entry() {
        let t = TempDir::new().unwrap();
        if ancestors_have_pin_files(t.path()) {
            eprintln!("skipped: a pin file exists above the temp dir");
            return;
        }
        let cfg = t.path().join("config.toml");
        write(t.path(), "config.toml", "[defaults]\nnode = \"v22.11.0\"\n");
        for tool in [Tool::Node, Tool::Npm, Tool::Npx] {
            let r = resolve_with(tool, t.path(), &no_env, Some(&cfg))
                .unwrap()
                .unwrap();
            assert_eq!(r.spec, "22.11.0");
            assert_eq!(r.tool, tool);
            assert_eq!(r.source, Source::Global { path: cfg.clone() });
        }
    }

    #[test]
    fn project_file_beats_global_default() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        write(t.path(), "config.toml", "[defaults]\nnode = \"22\"\n");
        write(t.path(), ".nvmrc", "18\n");
        let r = resolve_with(Tool::Node, t.path(), &no_env, Some(&cfg))
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "18");
        assert_eq!(file_kind(&r), FileKind::Nvmrc);
    }

    #[test]
    fn missing_or_odd_global_config_yields_none() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        let get = || resolve_with(Tool::Bun, t.path(), &no_env, Some(&cfg)).unwrap();
        // Missing file.
        assert!(get().is_none());
        // Empty file, no [defaults], defaults of the wrong type, entry of the wrong type or empty.
        for body in [
            "",
            "theme = \"dark\"\n",
            "defaults = \"bun\"\n",
            "defaults = 3\n",
            "[defaults]\nnode = \"22\"\n",
            "[defaults]\nbun = 1\n",
            "[defaults]\nbun = [\"1\"]\n",
            "[defaults]\nbun = \"\"\n",
            "[defaults]\nbun = \"   \"\n",
            "[defaults.bun]\nversion = \"1\"\n",
        ] {
            write(t.path(), "config.toml", body);
            assert!(get().is_none(), "{body:?}");
        }
    }

    #[test]
    fn global_config_with_utf8_content_and_crlf() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        write(
            t.path(),
            "config.toml",
            "# caf\u{e9} \u{65e5}\u{672c}\r\n[defaults]\r\nbun = \"1.1.0\"\r\n",
        );
        let r = resolve_with(Tool::Bun, t.path(), &no_env, Some(&cfg))
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "1.1.0");
    }

    #[test]
    fn malformed_global_config_is_a_config_error_with_the_path() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        write(t.path(), "config.toml", "[defaults\nbun = ");
        match resolve_with(Tool::Bun, t.path(), &no_env, Some(&cfg)) {
            Err(Error::Config { path, message }) => {
                assert_eq!(path, cfg);
                assert!(!message.is_empty());
            }
            other => panic!("expected Config error, got {other:?}"),
        }
    }

    #[test]
    fn global_config_path_that_is_a_directory_is_an_io_error() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.toml");
        fs::create_dir(&cfg).unwrap();
        match resolve_with(Tool::Bun, t.path(), &no_env, Some(&cfg)) {
            Err(Error::Io { path, .. }) => assert_eq!(path, cfg),
            other => panic!("expected Io error, got {other:?}"),
        }
    }

    #[test]
    fn resolve_without_any_source_is_none() {
        let t = TempDir::new().unwrap();
        assert!(
            resolve_with(Tool::Bun, t.path(), &no_env, None)
                .unwrap()
                .is_none()
        );
        if !ancestors_have_pin_files(t.path()) {
            assert!(resolve_node(t.path()).is_none());
        }
    }

    // --- match_installed / is_alias -------------------------------------------------------

    #[test]
    fn match_installed_edge_cases() {
        let have = inst(&["22.9.0", "22.11.0", "22.10.1", "20.0.0"]);
        // Numeric (not lexicographic) ordering.
        assert_eq!(match_installed("22", &have).as_deref(), Some("22.11.0"));
        assert_eq!(
            match_installed("22.1", &have),
            None,
            "22.1 is not 22.10 or 22.11"
        );
        assert_eq!(match_installed("22.10", &have).as_deref(), Some("22.10.1"));
        // `v` prefix and whitespace are normalized before matching.
        assert_eq!(
            match_installed(" v22.9.0 ", &have).as_deref(),
            Some("22.9.0")
        );
        // Empty spec, empty installed list, non-partial specs.
        assert_eq!(match_installed("", &have), None);
        assert_eq!(match_installed("  ", &have), None);
        assert_eq!(match_installed("22", &[]), None);
        assert_eq!(match_installed("^22", &have).as_deref(), Some("22.11.0"));
        assert_eq!(match_installed(">=20", &have).as_deref(), Some("22.11.0"));
        assert_eq!(match_installed("latest", &have), None);
        // A major that is a prefix of another major must not match.
        assert_eq!(match_installed("2", &have), None);
        // A fully specified version that is not installed.
        assert_eq!(match_installed("22.11.1", &have), None);
        assert_eq!(match_installed("20.0.0", &have).as_deref(), Some("20.0.0"));
    }

    #[test]
    fn match_installed_prefers_release_over_prerelease_and_tolerates_odd_names() {
        let have = inst(&["22.0.0-rc.1", "22.0.0", "22.0.0-nightly"]);
        assert_eq!(match_installed("22", &have).as_deref(), Some("22.0.0"));
        // Directory names that are not semver fall back to text ordering and never panic.
        let odd = inst(&["22.1", "22.x", "22.1.0", "22.10", "22.2.0"]);
        let got = match_installed("22", &odd).unwrap();
        assert!(odd.contains(&got));
        assert_eq!(match_installed("22.1", &odd).as_deref(), Some("22.1"));
    }

    #[test]
    fn match_installed_with_duplicates_in_the_list() {
        let have = inst(&["22.1.0", "22.1.0", "22.2.0", "22.2.0"]);
        assert_eq!(match_installed("22", &have).as_deref(), Some("22.2.0"));
    }

    #[test]
    fn is_alias_table() {
        for yes in [
            "lts", "LTS", "lts/*", "lts/iron", "LTS/Iron", " latest ", "Latest", "current", "node",
            "NODE", "ltsfoo",
        ] {
            assert!(is_alias(yes), "{yes:?}");
        }
        for no in [
            "", " ", "22", "v22", "22.11.0", "^22", "stable", "iron", "latest-1", "nodejs", "xlts",
        ] {
            assert!(!is_alias(no), "{no:?}");
        }
    }

    // --- match_installed_with_index -------------------------------------------------------

    #[test]
    fn index_matching_edge_cases() {
        let idx = vec![
            rel("27.0.0-alpha.1", None),
            rel("26.0.0", None),
            rel("24.1.0", Some("Krypton")),
            rel("24.0.0", Some("Krypton")),
            rel("22.5.0", Some("Jod")),
        ];
        let have = inst(&[
            "27.0.0-alpha.1",
            "26.0.0",
            "24.0.0",
            "24.1.0",
            "22.5.0",
            "99.9.9",
        ]);
        let m = |s: &str| match_installed_with_index(s, &have, Some(&idx));
        // Prereleases never satisfy aliases.
        assert_eq!(m("latest").as_deref(), Some("26.0.0"));
        assert_eq!(m("current").as_deref(), Some("26.0.0"));
        assert_eq!(m("node").as_deref(), Some("26.0.0"));
        // Newest LTS across codenames; codename lookups are case-insensitive.
        assert_eq!(m("lts/*").as_deref(), Some("24.1.0"));
        assert_eq!(m("  LTS  ").as_deref(), Some("24.1.0"));
        assert_eq!(m("lts/KRYPTON").as_deref(), Some("24.1.0"));
        assert_eq!(m("lts/jod").as_deref(), Some("22.5.0"));
        assert_eq!(m("lts/hydrogen"), None);
        // Numeric matching still has priority and ignores the index.
        assert_eq!(m("24").as_deref(), Some("24.1.0"));
        // An exact prerelease that is installed is an exact match.
        assert_eq!(m("27.0.0-alpha.1").as_deref(), Some("27.0.0-alpha.1"));
        // Not an alias and not numeric.
        assert_eq!(m("banana"), None);
        assert_eq!(m(""), None);
    }

    #[test]
    fn alias_with_empty_index_or_nothing_installed() {
        let idx = vec![rel("22.5.0", Some("Jod"))];
        assert_eq!(match_installed_with_index("lts/*", &[], Some(&idx)), None);
        assert_eq!(
            match_installed_with_index("lts/*", &inst(&["22.5.0"]), Some(&[])),
            None
        );
        // Only releases that are installed take part: 22.5.0 is not installed here.
        let idx = vec![rel("24.0.0", Some("Krypton")), rel("22.5.0", Some("Jod"))];
        assert_eq!(
            match_installed_with_index("lts/*", &inst(&["22.5.0"]), Some(&idx)).as_deref(),
            Some("22.5.0")
        );
    }

    #[test]
    fn aliases_without_index_use_newest_by_semver_not_text() {
        let have = inst(&["9.0.0", "10.0.0", "9.12.0"]);
        for alias in ["lts", "LTS/*", "latest", "current", "node", "  Latest "] {
            assert_eq!(
                match_installed_with_index(alias, &have, None).as_deref(),
                Some("10.0.0"),
                "{alias}"
            );
        }
        assert_eq!(match_installed_with_index("lts/iron", &have, None), None);
        assert_eq!(match_installed_with_index("ltsfoo", &have, None), None);
    }

    // --- property tests -------------------------------------------------------------------

    fn num() -> impl Strategy<Value = u64> {
        prop_oneof![Just(0u64), 1u64..400]
    }

    fn triple() -> impl Strategy<Value = (u64, u64, u64)> {
        (num(), num(), num())
    }

    fn ws() -> impl Strategy<Value = String> {
        "[ \t\r\n]{0,3}"
    }

    /// Every spec form users write, with the canonical spec it normalizes to.
    fn spec_form() -> impl Strategy<Value = (String, String)> {
        let vprefix = prop_oneof![Just(""), Just("v"), Just("V")];
        prop_oneof![
            // exact
            (ws(), vprefix.clone(), triple(), ws()).prop_map(|(a, v, (x, y, z), b)| (
                format!("{a}{v}{x}.{y}.{z}{b}"),
                format!("{x}.{y}.{z}")
            )),
            // partial: major, major.minor
            (ws(), vprefix.clone(), num(), ws())
                .prop_map(|(a, v, x, b)| (format!("{a}{v}{x}{b}"), format!("{x}"))),
            (ws(), vprefix, num(), num(), ws())
                .prop_map(|(a, v, x, y, b)| (format!("{a}{v}{x}.{y}{b}"), format!("{x}.{y}"))),
            // aliases keep their spelling
            (ws(), Just("lts/*".to_string()), ws()).prop_map(|(a, s, b)| (format!("{a}{s}{b}"), s)),
            (ws(), "[A-Za-z]{1,10}", ws())
                .prop_map(|(a, name, b)| (format!("{a}lts/{name}{b}"), format!("lts/{name}"))),
            (ws(), "[lL][aA][tT][eE][sS][tT]", ws())
                .prop_map(|(a, s, b)| (format!("{a}{s}{b}"), s)),
        ]
    }

    /// Independent model of `match_installed` for numeric specs over `M.m.p` versions.
    fn model_match(spec: &str, installed: &[(u64, u64, u64)]) -> Option<(u64, u64, u64)> {
        let parts: Vec<u64> = spec.split('.').map(|p| p.parse().unwrap()).collect();
        installed
            .iter()
            .copied()
            .filter(|&(a, b, c)| match parts.as_slice() {
                [x] => a == *x,
                [x, y] => a == *x && b == *y,
                [x, y, z] => (a, b, c) == (*x, *y, *z),
                _ => false,
            })
            .max()
    }

    fn fmt3(t: (u64, u64, u64)) -> String {
        format!("{}.{}.{}", t.0, t.1, t.2)
    }

    proptest! {
        #[test]
        fn normalize_never_panics_and_is_trimmed(raw in any::<String>()) {
            if let Some(s) = normalize_spec(&raw) {
                prop_assert!(!s.is_empty());
                prop_assert_eq!(s.trim(), s.as_str());
            } else {
                prop_assert!(raw.trim().is_empty());
            }
        }

        #[test]
        fn normalize_is_idempotent(raw in any::<String>()) {
            if let Some(once) = normalize_spec(&raw) {
                prop_assert_eq!(normalize_spec(&once), Some(once.clone()));
            }
        }

        #[test]
        fn normalize_only_ever_removes_a_leading_v_before_a_digit(raw in any::<String>()) {
            if let Some(s) = normalize_spec(&raw) {
                let t = raw.trim();
                if s == t {
                    // unchanged
                } else {
                    prop_assert_eq!(&t[1..], s.as_str());
                    prop_assert!(t.starts_with(['v', 'V']));
                    prop_assert!(s.chars().next().unwrap().is_ascii_digit());
                }
            }
        }

        #[test]
        fn every_spec_form_normalizes_to_its_canonical_text((raw, want) in spec_form()) {
            prop_assert_eq!(normalize_spec(&raw), Some(want));
        }

        #[test]
        fn garbage_specs_never_panic_anywhere(spec in any::<String>(), have in prop::collection::vec(any::<String>(), 0..5)) {
            let _ = normalize_spec(&spec);
            let _ = is_alias(&spec);
            let a = match_installed(&spec, &have);
            if let Some(v) = &a {
                prop_assert!(have.contains(v));
            }
            let b = match_installed_with_index(&spec, &have, None);
            if let Some(v) = &b {
                prop_assert!(have.contains(v));
            }
        }

        #[test]
        fn match_installed_agrees_with_the_model(
            installed in prop::collection::vec(triple(), 0..12),
            spec in prop_oneof![
                triple().prop_map(fmt3),
                (num(), num()).prop_map(|(a, b)| format!("{a}.{b}")),
                num().prop_map(|a| a.to_string()),
            ],
            v in prop_oneof![Just(""), Just("v")],
        ) {
            let strings: Vec<String> = installed.iter().copied().map(fmt3).collect();
            let got = match_installed(&format!("{v}{spec}"), &strings);
            let want = model_match(&spec, &installed).map(fmt3);
            prop_assert_eq!(&got, &want);
            if let Some(g) = got {
                prop_assert!(strings.contains(&g), "result must be one of the inputs");
            }
        }

        #[test]
        fn match_installed_exact_hits_return_the_input(
            installed in prop::collection::vec(triple(), 1..10),
            pick in any::<prop::sample::Index>(),
        ) {
            let strings: Vec<String> = installed.iter().copied().map(fmt3).collect();
            let want = pick.get(&strings).clone();
            prop_assert_eq!(match_installed(&want, &strings), Some(want.clone()));
            prop_assert_eq!(match_installed(&format!("v{want}"), &strings), Some(want));
        }

        #[test]
        fn index_matching_returns_an_input_and_the_right_release(
            releases in prop::collection::vec((triple(), prop::option::of(prop_oneof![Just("Iron"), Just("Jod"), Just("Krypton")])), 0..10),
            mask in any::<u16>(),
            alias in prop_oneof![
                Just("lts/*".to_string()),
                Just("lts".to_string()),
                Just("latest".to_string()),
                Just("current".to_string()),
                Just("node".to_string()),
                Just("lts/iron".to_string()),
                Just("LTS/JOD".to_string()),
                Just("lts/krypton".to_string()),
                Just("lts/nope".to_string()),
            ],
        ) {
            // Unique versions, some installed, some only in the index.
            let mut seen = std::collections::BTreeSet::new();
            let releases: Vec<_> = releases.into_iter().filter(|(t, _)| seen.insert(*t)).collect();
            let index: Vec<NodeRelease> = releases.iter().map(|(t, l)| rel(&fmt3(*t), *l)).collect();
            let installed: Vec<String> = releases
                .iter()
                .enumerate()
                .filter(|(i, _)| mask >> (i % 16) & 1 == 1)
                .map(|(_, (t, _))| fmt3(*t))
                .collect();

            let got = match_installed_with_index(&alias, &installed, Some(&index));
            if let Some(g) = &got {
                prop_assert!(installed.contains(g));
            }
            // Model: newest installed release that satisfies the alias.
            let lower = alias.to_ascii_lowercase();
            let want = releases
                .iter()
                .filter(|(t, _)| installed.contains(&fmt3(*t)))
                .filter(|(_, l)| match lower.as_str() {
                    "latest" | "current" | "node" => true,
                    "lts" | "lts/*" => l.is_some(),
                    other => l
                        .map(|n| format!("lts/{}", n.to_ascii_lowercase()) == other)
                        .unwrap_or(false),
                })
                .map(|(t, _)| *t)
                .max()
                .map(fmt3);
            prop_assert_eq!(got, want);
        }

        #[test]
        fn without_an_index_aliases_pick_the_newest_installed(
            installed in prop::collection::vec(triple(), 0..10),
            alias in prop_oneof![Just("lts/*"), Just("lts"), Just("latest"), Just("current"), Just("node")],
        ) {
            let strings: Vec<String> = installed.iter().copied().map(fmt3).collect();
            let got = match_installed_with_index(alias, &strings, None);
            prop_assert_eq!(got, installed.iter().copied().max().map(fmt3));
        }

        #[test]
        fn plain_version_files_find_the_first_real_line(
            junk in prop::collection::vec(prop_oneof![
                Just("".to_string()),
                Just("   ".to_string()),
                "#[ -~]{0,20}".prop_map(|s| s),
            ], 0..5),
            ver in triple(),
            vp in prop_oneof![Just(""), Just("v")],
            tail in prop::collection::vec("[ -~]{0,10}", 0..3),
            crlf in any::<bool>(),
        ) {
            let nl = if crlf { "\r\n" } else { "\n" };
            let mut lines = junk.clone();
            lines.push(format!("{vp}{}", fmt3(ver)));
            lines.extend(tail);
            let content = lines.join(nl);
            prop_assert_eq!(parse_plain_version_file(&content), Some(fmt3(ver)));
        }

        #[test]
        fn tool_versions_first_node_line_wins(
            before in prop::collection::vec(prop_oneof![
                Just("".to_string()),
                Just("# nodejs 1.0.0".to_string()),
                Just("python 3.12.0".to_string()),
                Just("nodejsx 9.9.9".to_string()),
                Just("ruby 3.3.0 3.2.0".to_string()),
            ], 0..4),
            key in prop_oneof![Just("nodejs"), Just("node")],
            ver in triple(),
            extra in prop::collection::vec(triple(), 0..3),
            comment in prop_oneof![Just(""), Just(" # trailing")],
            after in prop::collection::vec(Just("nodejs 1.2.3".to_string()), 0..2),
            crlf in any::<bool>(),
        ) {
            let nl = if crlf { "\r\n" } else { "\n" };
            let versions: Vec<String> = std::iter::once(ver).chain(extra).map(fmt3).collect();
            let mut lines = before;
            lines.push(format!("{key} {}{comment}", versions.join(" ")));
            lines.extend(after);
            prop_assert_eq!(parse_tool_versions(&lines.join(nl)), Some(fmt3(ver)));
        }

        #[test]
        fn package_json_follows_the_documented_priority(
            volta in prop::option::of("[0-9]{1,2}\\.[0-9]{1,2}\\.[0-9]{1,2}"),
            dev in prop::option::of((any::<bool>(), any::<bool>(), "[0-9]{1,2}")),
            engines in prop::option::of(">=[0-9]{1,2}"),
        ) {
            let mut obj = serde_json::Map::new();
            if let Some(v) = &volta {
                obj.insert("volta".into(), serde_json::json!({"node": v}));
            }
            let mut dev_want = None;
            if let Some((as_array, is_node, ver)) = &dev {
                let name = if *is_node { "node" } else { "bun" };
                let entry = serde_json::json!({"name": name, "version": ver});
                let rt = if *as_array {
                    serde_json::json!([{"name": "deno", "version": "1"}, entry])
                } else {
                    entry
                };
                obj.insert("devEngines".into(), serde_json::json!({"runtime": rt}));
                if *is_node {
                    dev_want = Some(ver.clone());
                }
            }
            if let Some(e) = &engines {
                obj.insert("engines".into(), serde_json::json!({"node": e}));
            }
            let json = serde_json::Value::Object(obj).to_string();
            let want = volta.clone().or(dev_want).or(engines.clone());
            prop_assert_eq!(parse_package_json(&json), want);
        }

        #[test]
        fn file_parsers_never_panic(content in any::<String>()) {
            let _ = parse_plain_version_file(&content);
            let _ = parse_tool_versions(&content);
            let _ = parse_package_json(&content);
            let _ = parse_global_json(&content);
            for kind in [FileKind::Nvmrc, FileKind::NodeVersion, FileKind::ToolVersions, FileKind::PackageJson, FileKind::GlobalJson] {
                let _ = parse_file(kind, &content);
            }
        }

        #[test]
        fn parsers_never_panic_on_arbitrary_json_documents(
            v in {
                let leaf = prop_oneof![
                    Just(serde_json::Value::Null),
                    any::<bool>().prop_map(serde_json::Value::from),
                    any::<i64>().prop_map(serde_json::Value::from),
                    "[ -~]{0,8}".prop_map(serde_json::Value::from),
                ];
                leaf.prop_recursive(4, 32, 4, |inner| prop_oneof![
                    prop::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::Array),
                    prop::collection::vec(
                        (prop_oneof![Just("volta"), Just("node"), Just("devEngines"), Just("runtime"), Just("name"), Just("version"), Just("engines"), Just("sdk")], inner),
                        0..4
                    ).prop_map(|kv| serde_json::Value::Object(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())),
                ])
            }
        ) {
            let s = v.to_string();
            let _ = parse_package_json(&s);
            let _ = parse_global_json(&s);
        }
    }
}

#[cfg(test)]
mod range_tests {
    use super::*;
    use proptest::prelude::*;

    fn v(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    const INSTALLED: [&str; 7] = [
        "18.20.4", "20.11.1", "20.19.5", "22.1.0", "22.11.0", "22.23.5", "24.11.0",
    ];

    #[test]
    fn spec_matches_ranges() {
        let yes: [(&str, &str); 22] = [
            (">=20", "22.11.0"),
            (">=20", "20.0.0"),
            ("^22.1", "22.23.5"),
            ("^22.1", "22.1.0"),
            ("~24.11", "24.11.9"),
            ("20.x", "20.5.0"),
            ("20.X", "20.5.0"),
            ("20.*", "20.5.0"),
            ("20 || 22", "22.0.1"),
            ("20 || 22", "20.0.1"),
            (">=18 <21", "20.9.0"),
            (">=18 <21", "18.0.0"),
            ("*", "1.2.3"),
            ("x", "1.2.3"),
            (">= 20", "21.0.0"),
            (">=v20", "21.0.0"),
            ("v20.x", "20.1.0"),
            ("<21", "20.9.9"),
            (">19", "20.0.0"),
            ("22.11", "22.11.7"),
            ("18 - 20", "20.4.0"),
            ("^20 || >=22.5 <23", "22.9.0"),
        ];
        for (spec, ver) in yes {
            assert!(spec_matches(spec, ver), "{spec} should match {ver}");
        }
        let no: [(&str, &str); 14] = [
            (">=20", "18.20.4"),
            ("^22.1", "23.0.0"),
            ("^22.1", "22.0.9"),
            ("~24.11", "24.12.0"),
            ("20.x", "21.0.0"),
            ("20 || 22", "21.1.1"),
            (">=18 <21", "21.0.0"),
            (">=18 <21", "17.9.0"),
            (">19", "19.9.9"),
            ("<21", "21.0.0"),
            ("18 - 20", "21.0.0"),
            ("22.11", "22.12.0"),
            ("^20 || >=22.5 <23", "22.4.0"),
            (">=20", "not-a-version"),
        ];
        for (spec, ver) in no {
            assert!(!spec_matches(spec, ver), "{spec} should not match {ver}");
        }
    }

    #[test]
    fn spec_matches_keeps_exact_and_partial_meaning() {
        assert!(spec_matches("22", "22.4.1"));
        assert!(!spec_matches("22", "220.0.0"));
        assert!(spec_matches("22.11", "22.11.0"));
        assert!(!spec_matches("22.11", "22.1.0"));
        assert!(spec_matches("v22.11.0", "22.11.0"));
        assert!(!spec_matches("22.11.0", "22.11.1"));
        // Aliases need the index.
        assert!(!spec_matches("lts/*", "22.11.0"));
    }

    #[test]
    fn spec_matches_garbage_is_false_and_never_panics() {
        for spec in [
            "",
            " ",
            "||",
            "garbage",
            ">=",
            "^",
            ">=abc",
            "1.2.3.4",
            "1..2",
            "&&",
            "20 ||",
            "\u{feff}",
            ">=20 <",
            "99999999999999999999999",
        ] {
            assert!(!spec_matches(spec, "20.0.0"), "{spec:?}");
        }
    }

    #[test]
    fn match_installed_picks_the_highest_satisfying_version() {
        let inst = v(&INSTALLED);
        let cases: [(&str, Option<&str>); 11] = [
            (">=20", Some("24.11.0")),
            ("^22.1", Some("22.23.5")),
            ("^22.5", Some("22.23.5")),
            ("~22.1", Some("22.1.0")),
            ("20.x", Some("20.19.5")),
            ("20 || 22", Some("22.23.5")),
            (">=18 <21", Some("20.19.5")),
            ("<20", Some("18.20.4")),
            ("*", Some("24.11.0")),
            (">=25", None),
            ("^26", None),
        ];
        for (spec, want) in cases {
            assert_eq!(match_installed(spec, &inst).as_deref(), want, "spec {spec}");
        }
    }

    #[test]
    fn match_installed_with_index_and_cached_understand_ranges() {
        let inst = v(&INSTALLED);
        assert_eq!(
            match_installed_with_index(">=20 <23", &inst, None).as_deref(),
            Some("22.23.5")
        );
        assert_eq!(
            match_installed_with_index(">=20 <23", &inst, Some(&[])).as_deref(),
            Some("22.23.5")
        );
        assert_eq!(
            match_installed_cached("^20", &inst).as_deref(),
            Some("20.19.5")
        );
        assert_eq!(match_installed_cached(">=99", &inst), None);
    }

    #[test]
    fn match_installed_ignores_unparsable_installed_names() {
        let inst = v(&["junk", "20.1.0"]);
        assert_eq!(match_installed(">=20", &inst).as_deref(), Some("20.1.0"));
    }

    fn version_strategy() -> impl Strategy<Value = String> {
        (0u64..30, 0u64..30, 0u64..30).prop_map(|(a, b, c)| format!("{a}.{b}.{c}"))
    }

    fn range_strategy() -> impl Strategy<Value = String> {
        let cmp = (
            prop_oneof![
                Just(""),
                Just(">="),
                Just("<="),
                Just(">"),
                Just("<"),
                Just("^"),
                Just("~"),
                Just("=")
            ],
            0u64..30,
            prop::option::of(0u64..30),
            prop::option::of(0u64..30),
        )
            .prop_map(|(op, a, b, c)| match (b, c) {
                (Some(b), Some(c)) => format!("{op}{a}.{b}.{c}"),
                (Some(b), None) => format!("{op}{a}.{b}"),
                _ => format!("{op}{a}"),
            });
        let and = prop::collection::vec(cmp, 1..3).prop_map(|c| c.join(" "));
        prop_oneof![
            Just("*".to_string()),
            prop::collection::vec(and, 1..3).prop_map(|c| c.join(" || ")),
        ]
    }

    proptest! {
        #[test]
        fn a_match_satisfies_the_range_and_is_the_max(
            spec in range_strategy(),
            versions in prop::collection::vec(version_strategy(), 0..12),
        ) {
            let satisfying: Vec<semver::Version> = versions
                .iter()
                .filter(|x| spec_matches(&spec, x))
                .map(|x| semver::Version::parse(x).unwrap())
                .collect();
            match match_installed(&spec, &versions) {
                Some(m) => {
                    prop_assert!(spec_matches(&spec, &m));
                    prop_assert!(versions.contains(&m));
                    let max = satisfying.iter().max().unwrap();
                    prop_assert_eq!(&semver::Version::parse(&m).unwrap(), max);
                }
                None => prop_assert!(satisfying.is_empty()),
            }
        }

        #[test]
        fn spec_matches_never_panics(spec in any::<String>(), ver in any::<String>()) {
            let _ = spec_matches(&spec, &ver);
            let _ = match_installed(&spec, &[ver]);
        }
    }
}
