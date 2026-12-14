//! Helpers shared by the commands: argument splitting, installed-version matching,
//! current-directory resolution.

use anyhow::{Context, Result, bail};
use rigg_core::ops as core_ops;
use rigg_core::{Source, Tool, paths, resolve};
use std::fmt;
use std::path::PathBuf;

/// A command-line usage mistake (exit code 2).
#[derive(Debug)]
pub struct Usage(pub String);

impl fmt::Display for Usage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

/// Split `[tool] <spec>` positionals. The tool is optional and defaults to `node`; a lone
/// argument is the tool when it names one, otherwise the spec.
pub fn split_tool_spec(args: &[String], spec_required: bool) -> Result<(Tool, Option<String>)> {
    let (tool, spec) = match args {
        [] => (Tool::Node, None),
        [a] => match Tool::from_id(a) {
            Some(t) => (t, None),
            None => (Tool::Node, Some(a.clone())),
        },
        [t, s] => (
            t.parse::<Tool>().map_err(|e| Usage(e.to_string()))?,
            Some(s.clone()),
        ),
        _ => return Err(Usage("too many arguments (expected [tool] [spec])".into()).into()),
    };
    if spec_required && spec.is_none() {
        return Err(Usage("missing version spec (e.g. 22, 24.11.0, lts/*)".into()).into());
    }
    Ok((tool, spec))
}

/// M1 manages Node only (npm/npx come with it).
pub fn require_supported(tool: Tool) -> Result<()> {
    if tool.version_tool() != Tool::Node {
        bail!("{tool} is not supported yet (planned: M3)");
    }
    Ok(())
}

/// Installed Node versions, newest first.
pub fn installed_sorted() -> Result<Vec<String>> {
    Ok(core_ops::installed_sorted(&paths::home()?)?)
}

/// Match `spec` against installed versions, aliases included (via the cached release index,
/// never the network). See `rigg_core::resolve::match_installed_with_index`.
pub fn match_installed(spec: &str, installed: &[String]) -> Option<String> {
    resolve::match_installed_cached(spec, installed)
}

/// What `rigg current` knows about a directory.
pub struct Current {
    pub spec: String,
    pub source: Source,
    /// The installed version the spec matches, if any.
    pub version: Option<String>,
}

/// The source for use inside parentheses in human output: `from .nvmrc in C:\code\api`,
/// `from env RIGG_NODE_VERSION`, `global default, C:\...\config.toml` (no nested parentheses).
pub fn describe_source(source: &Source) -> String {
    match source {
        Source::Global { path } => format!("global default, {}", path.display()),
        other => other.describe(),
    }
}

pub fn cwd() -> Result<PathBuf> {
    std::env::current_dir().context("cannot determine current directory")
}

pub fn current_for_cwd() -> Result<Option<Current>> {
    let dir = cwd()?;
    let Some(r) = resolve::resolve(Tool::Node, &dir)? else {
        return Ok(None);
    };
    let installed = paths::installed_versions(Tool::Node)?;
    let version = match_installed(&r.spec, &installed);
    Ok(Some(Current {
        spec: r.spec,
        source: r.source,
        version,
    }))
}

/// The global default: its configured spec and the installed version it matches.
pub fn global_default(installed: &[String]) -> Result<Option<(String, Option<String>)>> {
    Ok(core_ops::global_default(&paths::home()?, installed)?)
}
