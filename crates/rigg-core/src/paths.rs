//! Locations of rigg's data on disk.
//!
//! Layout under the rigg home (`%LOCALAPPDATA%\rigg` on Windows):
//! `versions\<tool>\<version>\`, `bin\` (the shims), `cache\`, `config.toml`.
//! Set `RIGG_HOME` to relocate everything (used by tests).

use crate::{Error, Result, Tool};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Root data directory.
pub fn home() -> Result<PathBuf> {
    if let Some(h) = std::env::var_os("RIGG_HOME")
        && !h.is_empty()
    {
        return Ok(PathBuf::from(h));
    }
    // Fast path (no shell32/COM known-folder lookup): matters for the shim.
    #[cfg(windows)]
    if let Some(d) = std::env::var_os("LOCALAPPDATA")
        && !d.is_empty()
    {
        return Ok(PathBuf::from(d).join("rigg"));
    }
    dirs::data_local_dir()
        .map(|d| d.join("rigg"))
        .ok_or(Error::NoDataDir)
}

/// The folder of the shims inside the rigg home, and the one folder rigg puts on PATH.
pub const SHIMS_DIR_NAME: &str = "bin";

pub fn shims_dir() -> Result<PathBuf> {
    Ok(shims_dir_in(&home()?))
}

/// [`shims_dir`] of an explicit rigg home.
pub fn shims_dir_in(home: &Path) -> PathBuf {
    home.join(SHIMS_DIR_NAME)
}

pub fn versions_dir() -> Result<PathBuf> {
    Ok(home()?.join("versions"))
}

pub fn cache_dir() -> Result<PathBuf> {
    Ok(home()?.join("cache"))
}

pub fn config_file() -> Result<PathBuf> {
    Ok(home()?.join("config.toml"))
}

/// Can `name` be the folder name of an installed version?
///
/// Versions come from project files, the command line and release indexes, so only a plain
/// name is allowed to become a path component: ASCII letters, digits, `.`, `-` and `+`,
/// starting and ending with a letter or digit (no separators, drive letters, `.`/`..`, stray
/// trailing dots that Windows strips, or device names such as `nul`).
pub fn is_safe_version_name(name: &str) -> bool {
    let b = name.as_bytes();
    let (Some(first), Some(last)) = (b.first(), b.last()) else {
        return false;
    };
    if b.len() > 64
        || !first.is_ascii_alphanumeric()
        || !last.is_ascii_alphanumeric()
        || !b
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    !device
}

/// `versions\<tool>\<version>` under an explicit rigg `home`. The only way a version string
/// becomes a path: anything that is not a plain name is [`Error::InvalidVersion`].
pub fn version_dir_in(home: &Path, tool: Tool, version: &str) -> Result<PathBuf> {
    if !is_safe_version_name(version) {
        return Err(Error::InvalidVersion(version.to_string()));
    }
    Ok(home
        .join("versions")
        .join(tool.version_tool().id())
        .join(version))
}

/// Directory holding one installed version, e.g. `versions\node\22.11.0`.
/// `npm`/`npx` map to the node directory.
pub fn version_dir(tool: Tool, version: &str) -> Result<PathBuf> {
    version_dir_in(&home()?, tool, version)
}

/// Full path of the real executable for `tool` at `version`.
pub fn tool_exe(tool: Tool, version: &str) -> Result<PathBuf> {
    let dir = version_dir(tool, version)?;
    Ok(dir.join(exe_relative_path(tool)))
}

#[cfg(windows)]
fn exe_relative_path(tool: Tool) -> PathBuf {
    match tool {
        Tool::Node => "node.exe".into(),
        Tool::Bun => "bun.exe".into(),
        Tool::Dotnet => "dotnet.exe".into(),
        Tool::Npm | Tool::Npx | Tool::Pnpm | Tool::Yarn => format!("{}.cmd", tool.id()).into(),
    }
}

#[cfg(not(windows))]
fn exe_relative_path(tool: Tool) -> PathBuf {
    match tool {
        Tool::Dotnet => "dotnet".into(),
        other => PathBuf::from("bin").join(other.id()),
    }
}

/// Program and leading arguments needed to run `tool` from an installed
/// version directory. On Windows `npm`/`npx` run `node.exe` on the npm CLI
/// script directly (no `.cmd` wrapper, so no `cmd.exe` in the middle and
/// no "Terminate batch job?" prompt on Ctrl+C).
pub fn launch_command_in(version_dir: &Path, tool: Tool) -> (PathBuf, Vec<OsString>) {
    #[cfg(windows)]
    {
        let script = match tool {
            Tool::Npm => Some("npm-cli.js"),
            Tool::Npx => Some("npx-cli.js"),
            _ => None,
        };
        if let Some(script) = script {
            let cli = version_dir
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join(script);
            return (version_dir.join("node.exe"), vec![cli.into_os_string()]);
        }
    }
    (version_dir.join(exe_relative_path(tool)), Vec::new())
}

/// [`launch_command_in`] for an installed version under the rigg home.
pub fn launch_command(tool: Tool, version: &str) -> Result<(PathBuf, Vec<OsString>)> {
    Ok(launch_command_in(&version_dir(tool, version)?, tool))
}

/// Directory that must be on PATH for the executable of `tool` to work
/// (the parent of [`tool_exe`]).
pub fn tool_bin_dir(tool: Tool, version: &str) -> Result<PathBuf> {
    let exe = tool_exe(tool, version)?;
    Ok(exe.parent().map(|p| p.to_path_buf()).unwrap_or_default())
}

/// Names of the installed versions of a tool (directory names), unsorted.
/// A missing versions directory yields an empty list.
pub fn installed_versions(tool: Tool) -> Result<Vec<String>> {
    installed_versions_in(&home()?, tool)
}

/// [`installed_versions`] under an explicit rigg home.
pub fn installed_versions_in(home: &Path, tool: Tool) -> Result<Vec<String>> {
    let dir = home.join("versions").join(tool.version_tool().id());
    let rd = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::Io { path: dir, source }),
    };
    let mut out = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|source| Error::Io {
            path: dir.clone(),
            source,
        })?;
        // Version dirs may be junctions/symlinks (their file type is not `is_dir`).
        let is_dir = match entry.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => entry.path().is_dir(),
            _ => false,
        };
        if is_dir {
            out.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(out)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        PathBuf::from("C:").join("v").join("node").join("22.0.0")
    }

    #[test]
    fn npm_and_npx_run_through_node() {
        let dir = dir();
        let (prog, args) = launch_command_in(&dir, Tool::Npm);
        assert_eq!(prog, dir.join("node.exe"));
        let cli = dir
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js");
        assert_eq!(args, vec![cli.into_os_string()]);
        let (_, args) = launch_command_in(&dir, Tool::Npx);
        assert!(args[0].to_string_lossy().ends_with("npx-cli.js"));
    }

    #[test]
    fn node_runs_directly() {
        let dir = dir();
        let (prog, args) = launch_command_in(&dir, Tool::Node);
        assert_eq!(prog, dir.join("node.exe"));
        assert!(args.is_empty());
    }
}
