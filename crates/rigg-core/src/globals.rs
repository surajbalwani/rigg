//! npm globals per rigg Node version (`docs/api/global-tools.md`, v3 / M2.6).
//!
//! Every rigg Node version `<v>` is its own npm global prefix (`versions\node\<v>`). This module
//! builds the bin index (`<v>\rigg-bins.json`) from the installed packages, keeps the bin shims
//! in `bin\` in line with the union of all versions, lists packages for the scan, and runs
//! npm (behind [`NpmRunner`], so tests never run it).

use crate::install::CancelToken;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Names no package may claim as a bin (they have their own shims or belong to rigg).
pub const RESERVED_BINS: [&str; 6] = ["node", "npm", "npx", "corepack", "rigg", "rigg-shim"];
/// Packages Node ships; never part of the index or the listings.
pub const SKIPPED_PACKAGES: [&str; 2] = ["npm", "corepack"];
/// How long one npm run may take.
pub const NPM_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BinKind {
    /// Run with that version's `node.exe`.
    Node,
    /// Run directly.
    Exe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinEntry {
    pub package: String,
    /// Relative to the version directory, with `\` separators.
    pub target: String,
    pub kind: BinKind,
}

/// The content of `<v>\rigg-bins.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinIndex {
    #[serde(default)]
    pub bins: BTreeMap<String, BinEntry>,
}

impl BinIndex {
    /// The entry for `name`, compared case-insensitively (Windows file names are).
    pub fn find(&self, name: &str) -> Option<(&String, &BinEntry)> {
        self.bins.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))
    }
}

/// One installed global package, as the scan reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalPackage {
    pub name: String,
    pub version: Option<String>,
    pub bins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeGlobals {
    pub node_version: String,
    pub packages: Vec<GlobalPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedGlobals {
    pub prefix: String,
    pub packages: Vec<GlobalPackage>,
}

/// The index built from a version's packages, plus what had to be skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Built {
    pub index: BinIndex,
    pub warnings: Vec<String>,
}

/// What a refresh did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refresh {
    pub warnings: Vec<String>,
    /// The bins of the refreshed version (empty for [`sync_shims`]).
    pub bins: Vec<String>,
}

// ---------------------------------------------------------------- validation

/// Whether `name` may be a bin shim name.
pub fn valid_bin_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && name.bytes().any(|b| b != b'.')
        && !RESERVED_BINS.iter().any(|r| r.eq_ignore_ascii_case(name))
}

/// The bin target relative to the version directory, `node_modules\<package>\<raw>`, with `\`
/// separators; `None` when `raw` is absolute or leaves the package folder.
pub fn bin_target(package: &str, raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains(['\0', ':']) {
        return None;
    }
    let norm = raw.replace('\\', "/");
    if norm.starts_with('/') {
        return None; // rooted, or a UNC path
    }
    let mut parts: Vec<&str> = Vec::new();
    for c in norm.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            c => parts.push(c),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!(
        "node_modules\\{}\\{}",
        package.replace('/', "\\"),
        parts.join("\\")
    ))
}

fn name_segment_ok(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._~-".contains(c))
}

/// npm's package name rules (plus a length limit).
pub fn validate_package(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Enter a package name".into());
    }
    if name.len() > 214 {
        return Err("A package name has at most 214 characters".into());
    }
    let ok = match name.strip_prefix('@') {
        Some(rest) => rest
            .split_once('/')
            .is_some_and(|(scope, base)| name_segment_ok(scope) && name_segment_ok(base)),
        None => name_segment_ok(name),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "\"{name}\" is not a valid npm package name (lowercase letters, digits and . _ ~ -, optionally scoped like @scope/name)"
        ))
    }
}

/// A version / tag / range given with a package.
pub fn validate_spec(spec: &str) -> Result<(), String> {
    if spec.is_empty() {
        return Err("The version is empty".into());
    }
    if spec.len() > 100 {
        return Err("The version is too long (at most 100 characters)".into());
    }
    if spec
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "&\"%;`".contains(c))
    {
        return Err(format!(
            "\"{spec}\" is not a valid version (no spaces or & \" % ; `)"
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------- index

/// Build the bin index from `<version_dir>\node_modules`.
pub fn build_index(version_dir: &Path) -> Built {
    let mut built = Built::default();
    // Lower-cased bin name -> package that claimed it first.
    let mut claimed: BTreeMap<String, String> = BTreeMap::new();
    for pkg in scan_packages(&version_dir.join("node_modules")) {
        if let Some(problem) = &pkg.problem {
            built
                .warnings
                .push(format!("{}: skipped ({problem})", pkg.name));
        }
        for (bin, raw) in &pkg.bins {
            if !valid_bin_name(bin) {
                built.warnings.push(format!(
                    "{}: skipped bin \"{bin}\" (not a usable command name)",
                    pkg.name
                ));
                continue;
            }
            let Some(target) = bin_target(&pkg.name, raw) else {
                built.warnings.push(format!(
                    "{}: skipped bin \"{bin}\" (its target \"{raw}\" is not inside the package)",
                    pkg.name
                ));
                continue;
            };
            if let Some(first) = claimed.get(&bin.to_ascii_lowercase()) {
                built.warnings.push(format!(
                    "{}: bin \"{bin}\" is already provided by {first}",
                    pkg.name
                ));
                continue;
            }
            claimed.insert(bin.to_ascii_lowercase(), pkg.name.clone());
            let kind = if target.to_ascii_lowercase().ends_with(".exe") {
                BinKind::Exe
            } else {
                BinKind::Node
            };
            built.index.bins.insert(
                bin.clone(),
                BinEntry {
                    package: pkg.name.clone(),
                    target,
                    kind,
                },
            );
        }
    }
    built
}

/// One package found in a `node_modules` folder.
struct Scanned {
    /// `name` or `@scope/name`, from the folder.
    name: String,
    version: Option<String>,
    /// `(bin name, raw target)` as the package declares them.
    bins: Vec<(String, String)>,
    /// Why the manifest could not be used.
    problem: Option<String>,
}

fn subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect()
}

fn scan_packages(node_modules: &Path) -> Vec<Scanned> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for (name, path) in subdirs(node_modules) {
        if name.starts_with('.') {
            continue;
        }
        if name.starts_with('@') {
            found.extend(
                subdirs(&path)
                    .into_iter()
                    .filter(|(n, _)| !n.starts_with('.'))
                    .map(|(n, p)| (format!("{name}/{n}"), p)),
            );
        } else {
            found.push((name, path));
        }
    }
    found.retain(|(n, _)| !SKIPPED_PACKAGES.contains(&n.as_str()));
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
        .into_iter()
        .map(|(name, path)| read_manifest(name, &path))
        .collect()
}

fn read_manifest(name: String, dir: &Path) -> Scanned {
    let mut s = Scanned {
        name,
        version: None,
        bins: Vec::new(),
        problem: None,
    };
    let text = match std::fs::read_to_string(dir.join("package.json")) {
        Ok(t) => t,
        Err(_) => {
            s.problem = Some("package.json is missing or unreadable".into());
            return s;
        }
    };
    let Some(obj) = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.as_object().cloned())
    else {
        s.problem = Some("package.json is not valid JSON".into());
        return s;
    };
    s.version = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    match obj.get("bin") {
        Some(serde_json::Value::String(t)) => {
            let bin = s.name.rsplit('/').next().unwrap_or(&s.name).to_string();
            s.bins.push((bin, t.clone()));
        }
        Some(serde_json::Value::Object(map)) => {
            for (k, v) in map {
                if let Some(t) = v.as_str() {
                    s.bins.push((k.clone(), t.to_string()));
                }
            }
        }
        _ => {}
    }
    s
}

/// The packages in a `node_modules` folder (npm and corepack excluded), sorted by name.
pub fn list_packages(node_modules: &Path) -> Vec<GlobalPackage> {
    scan_packages(node_modules)
        .into_iter()
        .map(|p| GlobalPackage {
            bins: p
                .bins
                .iter()
                .filter(|(b, raw)| valid_bin_name(b) && bin_target(&p.name, raw).is_some())
                .map(|(b, _)| b.clone())
                .collect(),
            name: p.name,
            version: p.version,
        })
        .collect()
}

fn index_path(version_dir: &Path) -> PathBuf {
    version_dir.join("rigg-bins.json")
}

/// `<version_dir>\rigg-bins.json`; missing or unreadable means no bins.
pub fn read_index(version_dir: &Path) -> BinIndex {
    std::fs::read_to_string(index_path(version_dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn io_err(path: &Path, source: std::io::Error) -> crate::Error {
    crate::Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Write `value` as JSON to `path` through a temporary file, so a reader never sees half of it.
fn write_json_atomic(path: &Path, value: &impl Serialize) -> crate::Result<()> {
    let text =
        serde_json::to_string_pretty(value).map_err(|e| crate::Error::Detect(e.to_string()))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| io_err(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| io_err(path, e))
}

pub fn write_index(version_dir: &Path, index: &BinIndex) -> crate::Result<()> {
    write_json_atomic(&index_path(version_dir), index)
}

/// Rebuild the index of `version` and bring the bin shims in line with all versions.
pub fn refresh_bins(
    home: &Path,
    version: &str,
    shim_source: Option<&Path>,
) -> crate::Result<Refresh> {
    let vdir = node_version_dir(home, version)?;
    let mut out = Refresh::default();
    if vdir.is_dir() {
        let built = build_index(&vdir);
        out.warnings = built.warnings;
        out.bins = built.index.bins.keys().cloned().collect();
        // No file for a version without bins (a fresh install or adopt stays untouched).
        if !built.index.bins.is_empty() || index_path(&vdir).exists() {
            write_index(&vdir, &built.index)?;
        }
    }
    out.warnings.extend(sync_shims(home, shim_source)?.warnings);
    Ok(out)
}

/// `versions\node\<version>`; a version that is not a plain folder name is an error.
fn node_version_dir(home: &Path, version: &str) -> crate::Result<PathBuf> {
    crate::paths::version_dir_in(home, crate::Tool::Node, version)
}

#[derive(Deserialize, Serialize, Default)]
struct ShimList {
    #[serde(default)]
    bins: Vec<String>,
}

/// Bring the bin shims in line with the indexes of all installed versions (after an uninstall).
/// Shims are only created for, and only removed if listed in, `bin\rigg-bins.json`.
pub fn sync_shims(home: &Path, shim_source: Option<&Path>) -> crate::Result<Refresh> {
    let mut out = Refresh::default();
    let dir = crate::paths::shims_dir_in(home);
    let list_path = dir.join("rigg-bins.json");

    // Every bin of every installed version (names are checked again: the index is a file).
    let mut wanted: BTreeMap<String, String> = BTreeMap::new();
    for v in crate::paths::installed_versions_in(home, crate::Tool::Node)? {
        // A folder that is not a plain version name was not made by rigg.
        let Ok(vdir) = node_version_dir(home, &v) else {
            continue;
        };
        for name in read_index(&vdir).bins.into_keys() {
            if valid_bin_name(&name) {
                wanted.entry(name.to_ascii_lowercase()).or_insert(name);
            }
        }
    }
    let previous: Vec<String> = std::fs::read_to_string(&list_path)
        .ok()
        .and_then(|t| serde_json::from_str::<ShimList>(&t).ok())
        .unwrap_or_default()
        .bins
        .into_iter()
        .filter(|n| valid_bin_name(n))
        .collect();
    // Without the binary nothing can be made, but left-over commands can still be removed.
    if wanted.is_empty() && previous.is_empty() || shim_source.is_none() && !wanted.is_empty() {
        return Ok(out);
    }
    let was_listed = |n: &str| previous.iter().any(|p| p.eq_ignore_ascii_case(n));

    let mut listed: Vec<String> = Vec::new();
    for name in wanted.values() {
        let file = dir.join(crate::shims::shim_file_name(name));
        if file.exists() && !was_listed(name) {
            out.warnings.push(format!(
                "{} already exists and was not made by rigg, so the {name} command was left alone",
                file.display()
            ));
            continue;
        }
        if let Some(source) = shim_source {
            crate::shims::install_named(source, &dir, name)?;
        }
        listed.push(name.clone());
    }
    for name in previous
        .iter()
        .filter(|p| !wanted.contains_key(&p.to_ascii_lowercase()))
    {
        let file = dir.join(crate::shims::shim_file_name(name));
        if !file.exists() {
            continue;
        }
        if std::fs::remove_file(&file).is_err()
            && std::fs::rename(&file, file.with_extension("old")).is_err()
        {
            out.warnings.push(format!(
                "could not remove the {name} command ({})",
                file.display()
            ));
            listed.push(name.clone());
        }
    }
    listed.sort();
    listed.dedup();
    std::fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
    write_json_atomic(&list_path, &ShimList { bins: listed })?;
    Ok(out)
}

// ---------------------------------------------------------------- scan

/// Globals of every rigg Node version, newest first.
pub fn node_globals(home: &Path) -> Vec<NodeGlobals> {
    crate::ops::installed_sorted(home)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| {
            let dir = node_version_dir(home, &v).ok()?;
            Some(NodeGlobals {
                packages: list_packages(&dir.join("node_modules")),
                node_version: v,
            })
        })
        .collect()
}

/// `%APPDATA%\npm\node_modules`, when `appdata` is given and the folder exists.
pub fn shared_globals(appdata: Option<&Path>) -> Option<SharedGlobals> {
    let prefix = appdata?.join("npm");
    let modules = prefix.join("node_modules");
    modules.is_dir().then(|| SharedGlobals {
        prefix: prefix.to_string_lossy().into_owned(),
        packages: list_packages(&modules),
    })
}

// ---------------------------------------------------------------- npm

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpmRun {
    pub code: Option<i32>,
    pub stdout: String,
    /// Every stderr line (the last 200 are kept).
    pub stderr: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpmRunError {
    Spawn(String),
    Timeout,
    Cancelled,
}

/// Runs npm for one Node version. `on_line` receives stderr lines as they arrive.
pub trait NpmRunner: Send + Sync {
    fn run(
        &self,
        version_dir: &Path,
        args: &[String],
        on_line: &mut dyn FnMut(&str),
        cancel: &CancelToken,
    ) -> Result<NpmRun, NpmRunError>;
}

/// A runner made from a closure (tests, and callers with their own seam).
pub struct FnRunner<F>(pub F);

impl<F> NpmRunner for FnRunner<F>
where
    F: Fn(&Path, &[String], &mut dyn FnMut(&str), &CancelToken) -> Result<NpmRun, NpmRunError>
        + Send
        + Sync,
{
    fn run(
        &self,
        version_dir: &Path,
        args: &[String],
        on_line: &mut dyn FnMut(&str),
        cancel: &CancelToken,
    ) -> Result<NpmRun, NpmRunError> {
        (self.0)(version_dir, args, on_line, cancel)
    }
}

/// The real thing: `<v>\node.exe <v>\node_modules\npm\bin\npm-cli.js ...`.
pub struct RealNpmRunner {
    pub timeout: Duration,
}

impl Default for RealNpmRunner {
    fn default() -> Self {
        RealNpmRunner {
            timeout: NPM_TIMEOUT,
        }
    }
}

impl NpmRunner for RealNpmRunner {
    fn run(
        &self,
        version_dir: &Path,
        args: &[String],
        on_line: &mut dyn FnMut(&str),
        cancel: &CancelToken,
    ) -> Result<NpmRun, NpmRunError> {
        run_process(
            npm_command(version_dir, args),
            self.timeout,
            on_line,
            cancel,
        )
    }
}

/// The command that runs npm for `version_dir` (prefix, PATH and window flags set).
pub fn npm_command(version_dir: &Path, args: &[String]) -> Command {
    npm_command_with_env(version_dir, args, std::env::vars_os())
}

/// [`npm_command`] with the parent environment given (for tests). Settings inherited from an
/// npm script are removed first, so the explicit values set below still win.
fn npm_command_with_env(
    version_dir: &Path,
    args: &[String],
    parent_env: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Command {
    let (program, lead) = crate::paths::launch_command_in(version_dir, crate::Tool::Npm);
    let mut cmd = Command::new(program);
    cmd.args(lead).args(args);
    crate::detect::process::isolate_from_npm_script(&mut cmd, parent_env);
    let mut path = std::ffi::OsString::from(version_dir);
    if let Some(existing) = std::env::var_os("PATH") {
        path.push(";");
        path.push(existing);
    }
    cmd.env("PATH", path)
        .env("NPM_CONFIG_PREFIX", version_dir)
        .env("NPM_CONFIG_COLOR", "false");
    cmd
}

/// How many stderr lines a run keeps.
const KEEP_LINES: usize = 200;
/// How much stdout a run keeps.
const KEEP_STDOUT: u64 = 1 << 20;
/// How long to keep reading stderr after the process itself has ended (a leftover child
/// holding the pipe must not hang the run).
const LINGER: Duration = Duration::from_millis(500);

/// Run `cmd` to the end: stderr lines go to `on_line`, a kill-on-close job object takes the
/// whole process tree down on timeout or cancel.
pub fn run_process(
    mut cmd: Command,
    timeout: Duration,
    on_line: &mut dyn FnMut(&str),
    cancel: &CancelToken,
) -> Result<NpmRun, NpmRunError> {
    if cancel.is_cancelled() {
        return Err(NpmRunError::Cancelled);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| NpmRunError::Spawn(e.to_string()))?;
    // Kills npm and its children if rigg dies. On other platforms `new()` is `None` and
    // `stop` below does the killing.
    let job = crate::platform::KillOnCloseJob::new();
    if let Some(j) = &job {
        j.assign(&child);
    }

    let stdout_rx = child.stdout.take().map(|mut out| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut out).take(KEEP_STDOUT).read_to_end(&mut buf);
            // Keep draining so the child never blocks on a full pipe.
            let _ = std::io::copy(&mut out, &mut std::io::sink());
            let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
        });
        rx
    });
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(err) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        if tx
                            .send(line.trim_end_matches(['\r', '\n']).to_string())
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });
    } else {
        drop(tx);
    }

    let stop = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    let start = Instant::now();
    let mut tail: VecDeque<String> = VecDeque::new();
    let mut status = None;
    let mut exited_at: Option<Instant> = None;
    let mut open = true;
    loop {
        if open {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    on_line(&line);
                    if tail.len() == KEEP_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => open = false,
            }
        } else if status.is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        // Returning drops `job` (declared after `child`, so first), which closes the job
        // object and kills whatever `stop` missed.
        if cancel.is_cancelled() {
            stop(&mut child);
            return Err(NpmRunError::Cancelled);
        }
        if status.is_none() {
            if start.elapsed() >= timeout {
                stop(&mut child);
                return Err(NpmRunError::Timeout);
            }
            if let Ok(Some(s)) = child.try_wait() {
                status = Some(s);
                exited_at = Some(Instant::now());
            }
        }
        if let Some(s) = status
            && (!open || exited_at.is_some_and(|t| t.elapsed() >= LINGER))
        {
            let stdout = stdout_rx
                .and_then(|r| r.recv_timeout(LINGER).ok())
                .unwrap_or_default();
            return Ok(NpmRun {
                code: s.code(),
                stdout,
                stderr: tail.into(),
            });
        }
    }
}

const NPM_FLAGS: [&str; 3] = ["--no-fund", "--no-audit", "--no-update-notifier"];

fn npm_args(command: &str, target: String) -> Vec<String> {
    let mut args = vec![command.to_string(), "-g".to_string(), target];
    args.extend(NPM_FLAGS.iter().map(|s| s.to_string()));
    args
}

pub fn install_args(package: &str, spec: Option<&str>) -> Vec<String> {
    npm_args(
        "install",
        match spec {
            Some(s) => format!("{package}@{s}"),
            None => package.to_string(),
        },
    )
}

pub fn update_args(package: &str) -> Vec<String> {
    install_args(package, Some("latest"))
}

pub fn uninstall_args(package: &str) -> Vec<String> {
    npm_args("uninstall", package.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpmFailureKind {
    NoMatch,
    Network,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmFailure {
    pub kind: NpmFailureKind,
    pub message: String,
}

/// Classify a failed npm run (non-zero exit) from its output.
pub fn npm_failure(code: Option<i32>, stderr: &[String], stdout: &str) -> NpmFailure {
    let has = |codes: &[&str]| {
        codes
            .iter()
            .any(|c| stderr.iter().any(|l| l.contains(c)) || stdout.contains(c))
    };
    let kind = if has(&["E404", "ETARGET"]) {
        NpmFailureKind::NoMatch
    } else if has(&["ENOTFOUND", "ECONNREFUSED", "ETIMEDOUT", "EAI_AGAIN"]) {
        NpmFailureKind::Network
    } else {
        NpmFailureKind::Other
    };
    // The last `npm error` line that says something (not the pointer to the log file).
    let npm_error = stderr
        .iter()
        .filter_map(|l| l.trim().strip_prefix("npm error"))
        .map(str::trim)
        .rfind(|t| {
            !t.is_empty()
                && !t.starts_with("A complete log of this run")
                && !t.chars().all(|c| c.is_ascii_digit())
        });
    let message = npm_error
        .map(str::to_string)
        .or_else(|| {
            stderr
                .iter()
                .rev()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| match code {
            Some(c) => format!("npm exited with code {c}"),
            None => "npm was stopped before it finished".to_string(),
        });
    NpmFailure { kind, message }
}

// ---------------------------------------------------------------- actions

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalAction {
    Install {
        package: String,
        spec: Option<String>,
    },
    Update {
        package: String,
    },
    Uninstall {
        package: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalStage {
    Npm,
    Finalize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalEvent {
    Stage(GlobalStage),
    /// A line npm wrote to stderr.
    Line(String),
    Warn(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalOutcome {
    pub package: String,
    /// The version now installed (install / update).
    pub version: Option<String>,
    /// The package's bins (install / update).
    pub bins: Vec<String>,
    /// The bins the package had (uninstall).
    pub removed_bins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalError {
    NotInstalledNode {
        version: String,
    },
    NotInstalledPackage {
        package: String,
        node_version: String,
    },
    InvalidSpec(String),
    Npm(NpmFailure),
    Cancelled,
    Io(String),
}

pub struct GlobalCtx<'a> {
    pub home: &'a Path,
    pub shim_source: Option<&'a Path>,
    pub runner: &'a dyn NpmRunner,
}

/// Run one global action for `node_version` (an exact rigg-installed version).
pub fn run_global(
    ctx: &GlobalCtx,
    node_version: &str,
    action: &GlobalAction,
    cancel: &CancelToken,
    on_event: &mut dyn FnMut(GlobalEvent),
) -> Result<GlobalOutcome, GlobalError> {
    let (package, spec) = match action {
        GlobalAction::Install { package, spec } => (package, spec.as_deref()),
        GlobalAction::Update { package } | GlobalAction::Uninstall { package } => (package, None),
    };
    validate_package(package).map_err(GlobalError::InvalidSpec)?;
    if let GlobalAction::Install {
        spec: Some(spec), ..
    } = action
    {
        validate_spec(spec).map_err(GlobalError::InvalidSpec)?;
    }
    let not_installed = || GlobalError::NotInstalledNode {
        version: node_version.to_string(),
    };
    // Only a plain version folder name: never a path.
    let Ok(vdir) = node_version_dir(ctx.home, node_version) else {
        return Err(not_installed());
    };
    if !vdir.is_dir() {
        return Err(not_installed());
    }
    let package_dir = vdir.join("node_modules").join(package);
    let present = package_dir.join("package.json").is_file() || package_dir.is_dir();
    if !matches!(action, GlobalAction::Install { .. }) && !present {
        return Err(GlobalError::NotInstalledPackage {
            package: package.clone(),
            node_version: node_version.to_string(),
        });
    }
    if cancel.is_cancelled() {
        return Err(GlobalError::Cancelled);
    }
    let bins_before: Vec<String> = build_index(&vdir)
        .index
        .bins
        .into_iter()
        .filter(|(_, e)| e.package == *package)
        .map(|(n, _)| n)
        .collect();

    let args = match action {
        GlobalAction::Install { .. } => install_args(package, spec),
        GlobalAction::Update { .. } => update_args(package),
        GlobalAction::Uninstall { .. } => uninstall_args(package),
    };
    on_event(GlobalEvent::Stage(GlobalStage::Npm));
    let run = ctx
        .runner
        .run(
            &vdir,
            &args,
            &mut |l| on_event(GlobalEvent::Line(l.to_string())),
            cancel,
        )
        .map_err(|e| match e {
            NpmRunError::Cancelled => GlobalError::Cancelled,
            NpmRunError::Timeout => {
                GlobalError::Io("npm did not finish within 10 minutes and was stopped".into())
            }
            NpmRunError::Spawn(m) => GlobalError::Io(format!("could not start npm: {m}")),
        })?;
    if run.code != Some(0) {
        return Err(GlobalError::Npm(npm_failure(
            run.code,
            &run.stderr,
            &run.stdout,
        )));
    }

    on_event(GlobalEvent::Stage(GlobalStage::Finalize));
    let refresh = refresh_bins(ctx.home, node_version, ctx.shim_source);
    let mut outcome = GlobalOutcome {
        package: package.clone(),
        ..GlobalOutcome::default()
    };
    match refresh {
        Ok(r) => {
            for w in r.warnings {
                on_event(GlobalEvent::Warn(w));
            }
        }
        Err(e) => on_event(GlobalEvent::Warn(format!(
            "could not update the commands of your global packages: {e}"
        ))),
    }
    let index = read_index(&vdir);
    let own_bins: Vec<String> = index
        .bins
        .iter()
        .filter(|(_, e)| e.package == *package)
        .map(|(n, _)| n.clone())
        .collect();
    match action {
        GlobalAction::Uninstall { .. } => outcome.removed_bins = bins_before,
        _ => {
            let manifest = package_dir.join("package.json");
            let version = std::fs::read_to_string(&manifest)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v.get("version")?.as_str().map(str::to_string));
            if !manifest.is_file() {
                return Err(GlobalError::Io(format!(
                    "npm finished but {package} is not installed for Node {node_version}"
                )));
            }
            outcome.version = version;
            outcome.bins = own_bins;
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shims;
    use proptest::prelude::*;
    use std::fs;
    use std::sync::Mutex;

    // ------------------------------------------------------------ helpers

    fn write_pkg(vdir: &Path, name: &str, json: &str) {
        let d = vdir.join("node_modules").join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("package.json"), json).unwrap();
    }

    fn pkg_json(name: &str, version: &str, bin: &str) -> String {
        format!(r#"{{"name":"{name}","version":"{version}","bin":{bin}}}"#)
    }

    struct Home {
        dir: tempfile::TempDir,
        shim_src: PathBuf,
    }

    impl Home {
        fn new() -> Home {
            let dir = tempfile::tempdir().unwrap();
            let shim_src = dir.path().join("src").join(shims::SHIM_SOURCE_NAME);
            fs::create_dir_all(shim_src.parent().unwrap()).unwrap();
            fs::write(&shim_src, b"shim-bytes").unwrap();
            Home { dir, shim_src }
        }
        fn path(&self) -> &Path {
            self.dir.path()
        }
        fn version(&self, v: &str) -> PathBuf {
            let d = self.path().join("versions").join("node").join(v);
            fs::create_dir_all(&d).unwrap();
            d
        }
        fn shims(&self) -> PathBuf {
            self.path().join("bin")
        }
        fn shim_exists(&self, bin: &str) -> bool {
            self.shims().join(shims::shim_file_name(bin)).is_file()
        }
        fn listed(&self) -> Vec<String> {
            let text = fs::read_to_string(self.shims().join("rigg-bins.json")).unwrap();
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            v["bins"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_string())
                .collect()
        }
    }

    // ------------------------------------------------------------ validation

    #[test]
    fn bin_names() {
        for ok in ["ng", "tsc", "a.b", "a_b-c", "X1", "ts-node", "vue.cmd2"] {
            assert!(valid_bin_name(ok), "{ok}");
        }
        for bad in [
            "",
            " ",
            "a b",
            "a/b",
            "a\\b",
            "a:b",
            "..",
            ".",
            "a*",
            "é",
            "a;b",
            "node",
            "NPM",
            "Npx",
            "corepack",
            "rigg",
            "rigg-shim",
            "RIGG-SHIM",
            "a\0",
        ] {
            assert!(!valid_bin_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn bin_targets() {
        let t = |p: &str, r: &str| bin_target(p, r);
        assert_eq!(
            t("@angular/cli", "./bin/ng.js").as_deref(),
            Some(r"node_modules\@angular\cli\bin\ng.js")
        );
        assert_eq!(
            t("typescript", "bin/tsc").as_deref(),
            Some(r"node_modules\typescript\bin\tsc")
        );
        assert_eq!(
            t("a", r"bin\x.js").as_deref(),
            Some(r"node_modules\a\bin\x.js")
        );
        assert_eq!(t("a", "x.js").as_deref(), Some(r"node_modules\a\x.js"));
        assert_eq!(
            t("a", "sub/../x.js").as_deref(),
            Some(r"node_modules\a\x.js")
        );
        assert_eq!(
            t("a", "./x//y.js").as_deref(),
            Some(r"node_modules\a\x\y.js")
        );
        for bad in [
            "",
            ".",
            "./",
            "/abs/x.js",
            r"\x.js",
            r"C:\x.js",
            "C:x.js",
            "../x.js",
            "a/../../x.js",
            r"..\x",
            "//server/share/x",
            r"\\server\share\x",
            "x\0y",
        ] {
            assert_eq!(t("a", bad), None, "{bad:?}");
        }
    }

    #[test]
    fn package_name_rules() {
        for ok in [
            "typescript",
            "@angular/cli",
            "a",
            "a-b.c_d~e",
            "@s/p",
            "pkg1",
        ] {
            assert!(validate_package(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(215);
        for bad in [
            "",
            " ",
            "Typescript",
            "-a",
            ".a",
            "_a",
            "a b",
            "@scope",
            "@/p",
            "@s/",
            "@s/p/q",
            "a&b",
            "a|b",
            "a/b",
            "a\\b",
            "a%b",
            "../x",
            "a@1",
            &long,
        ] {
            assert!(validate_package(bad).is_err(), "{bad:?}");
        }
        assert!(validate_package(&"a".repeat(214)).is_ok());
        assert!(validate_package("").unwrap_err().len() > 3);
    }

    #[test]
    fn spec_rules() {
        for ok in [
            "1.2.3",
            "latest",
            "~2",
            "1.2.x",
            "next",
            "1.x",
            "npm:other@1",
            "1.0.0-beta.1",
            "^5",
            ">=1.2.0",
            "<2",
            "1.2.3||2",
            "*",
            "^1.0.0",
        ] {
            assert!(validate_spec(ok).is_ok(), "{ok}");
        }
        let long = "1".repeat(101);
        for bad in [
            "", "1 2", "1\t2", "a&b", "a\"b", "a%b", "a;b", "a`b", "1\n", &long,
        ] {
            assert!(validate_spec(bad).is_err(), "{bad:?}");
        }
        assert!(validate_spec(&"1".repeat(100)).is_ok());
    }

    proptest! {
        #[test]
        fn valid_bin_names_are_safe_file_stems(name in "\\PC{0,20}") {
            if valid_bin_name(&name) {
                prop_assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
                prop_assert!(name.bytes().any(|b| b != b'.'));
                prop_assert!(!RESERVED_BINS.iter().any(|r| r.eq_ignore_ascii_case(&name)));
            }
        }

        #[test]
        fn bin_names_matching_the_rule_are_accepted(name in "[A-Za-z0-9._-]{1,20}") {
            let reserved = RESERVED_BINS.iter().any(|r| r.eq_ignore_ascii_case(&name));
            let dots = name.bytes().all(|b| b == b'.');
            prop_assert_eq!(valid_bin_name(&name), !reserved && !dots);
        }

        #[test]
        fn bin_targets_never_leave_the_package(raw in "[a-zA-Z0-9./\\\\:_-]{0,30}") {
            if let Some(t) = bin_target("@s/p", &raw) {
                prop_assert!(t.starts_with(r"node_modules\@s\p\"));
                prop_assert!(t.split('\\').all(|c| c != ".." && c != "." && !c.is_empty()));
                prop_assert!(!t.contains('/'));
                prop_assert!(!t.contains(':'));
            }
        }

        #[test]
        fn package_names_that_pass_have_no_surprises(name in "\\PC{0,40}") {
            if validate_package(&name).is_ok() {
                prop_assert!(name.len() <= 214);
                prop_assert!(!name.contains(char::is_whitespace));
                prop_assert!(!name.contains(['&', '|', '<', '>', '^', '"', '%', ';', '`', '\\', ':']));
                prop_assert!(name.matches('/').count() <= 1);
                prop_assert!(name.split('/').all(|s| !s.starts_with('.') && !s.starts_with('-')));
            }
        }

        #[test]
        fn specs_that_pass_are_shell_safe(spec in "\\PC{0,40}") {
            if validate_spec(&spec).is_ok() {
                prop_assert!(!spec.is_empty() && spec.len() <= 100);
                prop_assert!(!spec.contains(char::is_whitespace));
                prop_assert!(!spec.contains(['&', '"', '%', ';', '`']));
            }
        }

        #[test]
        fn arbitrary_package_json_never_panics(text in "\\PC{0,200}") {
            let t = tempfile::tempdir().unwrap();
            write_pkg(t.path(), "x", &text);
            let b = build_index(t.path());
            for (name, e) in &b.index.bins {
                prop_assert!(valid_bin_name(name));
                prop_assert!(e.target.starts_with(r"node_modules\x\"));
            }
            let _ = list_packages(&t.path().join("node_modules"));
        }
    }

    // ------------------------------------------------------------ build_index

    #[test]
    fn index_from_string_and_object_bins_scoped_and_plain() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "@angular/cli",
            &pkg_json("@angular/cli", "19.0.1", r#""./bin/ng.js""#),
        );
        write_pkg(
            &v,
            "typescript",
            &pkg_json(
                "typescript",
                "5.6.2",
                r#"{"tsc":"./bin/tsc","tsserver":"./bin/tsserver"}"#,
            ),
        );
        let b = build_index(&v);
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
        assert_eq!(b.index.bins.len(), 3);
        assert_eq!(
            b.index.bins["cli"],
            BinEntry {
                package: "@angular/cli".into(),
                target: r"node_modules\@angular\cli\bin\ng.js".into(),
                kind: BinKind::Node
            }
        );
        assert_eq!(
            b.index.bins["tsc"].target,
            r"node_modules\typescript\bin\tsc"
        );
        assert_eq!(b.index.bins["tsserver"].package, "typescript");
    }

    #[test]
    fn exe_targets_have_kind_exe_case_insensitively() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "esbuild",
            &pkg_json("esbuild", "0.24.0", r#"{"esbuild":"bin/esbuild.EXE"}"#),
        );
        let b = build_index(&v);
        assert_eq!(b.index.bins["esbuild"].kind, BinKind::Exe);
    }

    #[test]
    fn npm_and_corepack_are_skipped_without_a_warning() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "npm",
            &pkg_json("npm", "10.0.0", r#"{"npm":"bin/npm-cli.js"}"#),
        );
        write_pkg(
            &v,
            "corepack",
            &pkg_json("corepack", "0.30.0", r#"{"corepack":"dist/corepack.js"}"#),
        );
        let b = build_index(&v);
        assert!(b.index.bins.is_empty());
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
    }

    #[test]
    fn bad_bins_are_skipped_with_a_warning_and_the_rest_is_kept() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "evil",
            &pkg_json(
                "evil",
                "1.0.0",
                r#"{"good":"bin/good.js","a b":"x.js","node":"x.js","NPM":"x.js","abs":"C:\\Windows\\x.exe","up":"../../x.js","slash":"/etc/x","ok2":"bin/ok2.js"}"#,
            ),
        );
        let b = build_index(&v);
        let names: Vec<&String> = b.index.bins.keys().collect();
        assert_eq!(names, ["good", "ok2"], "{:?}", b.warnings);
        assert_eq!(b.warnings.len(), 6, "{:?}", b.warnings);
        assert!(
            b.warnings
                .iter()
                .any(|w| w.contains("a b") && w.contains("evil"))
        );
        assert!(b.warnings.iter().any(|w| w.contains("\"node\"")));
        assert!(b.warnings.iter().any(|w| w.contains("abs")));
    }

    #[test]
    fn broken_package_json_warns_and_does_not_fail_the_index() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(&v, "broken", "{ not json");
        write_pkg(&v, "arr", "[1,2]");
        write_pkg(&v, "fine", &pkg_json("fine", "1.0.0", r#""x.js""#));
        let nodir = v.join("node_modules").join("nomanifest");
        fs::create_dir_all(&nodir).unwrap();
        let b = build_index(&v);
        assert_eq!(b.index.bins.keys().collect::<Vec<_>>(), ["fine"]);
        assert_eq!(b.warnings.len(), 3, "{:?}", b.warnings);
        assert!(b.warnings.iter().any(|w| w.contains("broken")));
        assert!(b.warnings.iter().any(|w| w.contains("nomanifest")));
    }

    #[test]
    fn a_package_without_bin_or_with_odd_bin_types_has_no_bins() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(&v, "lib", r#"{"name":"lib","version":"1.0.0"}"#);
        write_pkg(&v, "num", r#"{"name":"num","version":"1.0.0","bin":5}"#);
        write_pkg(
            &v,
            "nobin",
            r#"{"name":"nobin","version":"1.0.0","bin":null}"#,
        );
        write_pkg(
            &v,
            "badval",
            r#"{"name":"badval","version":"1.0.0","bin":{"x":5}}"#,
        );
        let b = build_index(&v);
        assert!(b.index.bins.is_empty());
    }

    #[test]
    fn duplicate_bins_go_to_the_package_that_sorts_first() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(&v, "zeta", &pkg_json("zeta", "1.0.0", r#"{"tool":"z.js"}"#));
        write_pkg(
            &v,
            "@a/alpha",
            &pkg_json("@a/alpha", "1.0.0", r#"{"tool":"a.js"}"#),
        );
        write_pkg(&v, "mid", &pkg_json("mid", "1.0.0", r#"{"tool":"m.js"}"#));
        let b = build_index(&v);
        assert_eq!(b.index.bins["tool"].package, "@a/alpha");
        assert_eq!(b.warnings.len(), 2, "{:?}", b.warnings);
        assert!(b.warnings.iter().all(|w| w.contains("tool")));
    }

    #[test]
    fn missing_node_modules_and_stray_entries_are_fine() {
        let h = Home::new();
        let v = h.version("22.1.0");
        assert_eq!(build_index(&v), Built::default());
        let nm = v.join("node_modules");
        fs::create_dir_all(nm.join(".bin")).unwrap();
        fs::write(nm.join(".package-lock.json"), "{}").unwrap();
        fs::write(nm.join("stray.txt"), "x").unwrap();
        let b = build_index(&v);
        assert!(
            b.index.bins.is_empty() && b.warnings.is_empty(),
            "{:?}",
            b.warnings
        );
        assert_eq!(build_index(&v.join("nope")), Built::default());
    }

    #[test]
    fn packages_are_identified_by_their_folder() {
        let h = Home::new();
        let v = h.version("22.1.0");
        // package.json claims another name: the folder is what npm uninstalls by.
        write_pkg(&v, "real", &pkg_json("other", "2.0.0", r#""x.js""#));
        let b = build_index(&v);
        assert_eq!(b.index.bins["real"].package, "real");
    }

    // ------------------------------------------------------------ list_packages

    #[test]
    fn listing_is_sorted_and_skips_npm_and_corepack() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.6.2", r#"{"tsc":"b/tsc","tsserver":"b/s"}"#),
        );
        write_pkg(
            &v,
            "@angular/cli",
            &pkg_json("@angular/cli", "19.0.1", r#""bin/ng.js""#),
        );
        write_pkg(&v, "left-pad", r#"{"name":"left-pad","version":"1.3.0"}"#);
        write_pkg(&v, "npm", &pkg_json("npm", "10.0.0", r#"{"npm":"x"}"#));
        write_pkg(
            &v,
            "corepack",
            &pkg_json("corepack", "1.0.0", r#"{"corepack":"x"}"#),
        );
        write_pkg(&v, "bad", "{ nope");
        let got = list_packages(&v.join("node_modules"));
        assert_eq!(
            got,
            vec![
                GlobalPackage {
                    name: "@angular/cli".into(),
                    version: Some("19.0.1".into()),
                    bins: vec!["cli".into()]
                },
                GlobalPackage {
                    name: "bad".into(),
                    version: None,
                    bins: vec![]
                },
                GlobalPackage {
                    name: "left-pad".into(),
                    version: Some("1.3.0".into()),
                    bins: vec![]
                },
                GlobalPackage {
                    name: "typescript".into(),
                    version: Some("5.6.2".into()),
                    bins: vec!["tsc".into(), "tsserver".into()]
                },
            ]
        );
        assert!(list_packages(&v.join("missing")).is_empty());
    }

    // ------------------------------------------------------------ read / write index

    #[test]
    fn index_file_round_trips_in_the_documented_shape() {
        let h = Home::new();
        let v = h.version("22.1.0");
        assert_eq!(read_index(&v), BinIndex::default());
        let mut idx = BinIndex::default();
        idx.bins.insert(
            "ng".into(),
            BinEntry {
                package: "@angular/cli".into(),
                target: r"node_modules\@angular\cli\bin\ng.js".into(),
                kind: BinKind::Node,
            },
        );
        write_index(&v, &idx).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(v.join("rigg-bins.json")).unwrap()).unwrap();
        assert_eq!(
            raw,
            serde_json::json!({"bins": {"ng": {"package": "@angular/cli", "target": "node_modules\\@angular\\cli\\bin\\ng.js", "kind": "node"}}})
        );
        assert_eq!(read_index(&v), idx);
        assert_eq!(idx.find("NG").map(|(k, _)| k.as_str()), Some("ng"));
        assert!(idx.find("tsc").is_none());
    }

    #[test]
    fn unreadable_index_means_no_bins() {
        let h = Home::new();
        let v = h.version("22.1.0");
        fs::write(v.join("rigg-bins.json"), "{ broken").unwrap();
        assert_eq!(read_index(&v), BinIndex::default());
        fs::write(v.join("rigg-bins.json"), r#"{"nothing":1}"#).unwrap();
        assert_eq!(read_index(&v), BinIndex::default());
    }

    #[test]
    fn writing_into_a_missing_version_dir_is_an_error() {
        let h = Home::new();
        assert!(write_index(&h.path().join("nope"), &BinIndex::default()).is_err());
    }

    // ------------------------------------------------------------ refresh_bins / sync_shims

    #[test]
    fn refresh_writes_the_index_and_creates_the_shims() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.6.2", r#"{"tsc":"bin/tsc"}"#),
        );
        let r = h.shim_src.clone();
        let out = refresh_bins(h.path(), "22.1.0", Some(&r)).unwrap();
        assert_eq!(out.bins, ["tsc"]);
        assert!(out.warnings.is_empty());
        assert_eq!(read_index(&v).bins["tsc"].package, "typescript");
        assert!(h.shim_exists("tsc"));
        assert_eq!(
            fs::read(h.shims().join(shims::shim_file_name("tsc"))).unwrap(),
            b"shim-bytes"
        );
        assert_eq!(h.listed(), ["tsc"]);
        // Idempotent.
        let again = refresh_bins(h.path(), "22.1.0", Some(&r)).unwrap();
        assert_eq!(again, out);
        assert_eq!(h.listed(), ["tsc"]);
    }

    #[test]
    fn stale_bin_shims_are_updated() {
        let h = Home::new();
        let v = h.version("22.1.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.6.2", r#"{"tsc":"bin/tsc"}"#),
        );
        refresh_bins(h.path(), "22.1.0", Some(&h.shim_src)).unwrap();
        fs::write(&h.shim_src, b"a newer shim binary").unwrap();
        refresh_bins(h.path(), "22.1.0", Some(&h.shim_src)).unwrap();
        assert_eq!(
            fs::read(h.shims().join(shims::shim_file_name("tsc"))).unwrap(),
            b"a newer shim binary"
        );
    }

    #[test]
    fn the_shims_are_the_union_over_all_versions() {
        let h = Home::new();
        let v1 = h.version("20.0.0");
        let v2 = h.version("22.0.0");
        write_pkg(
            &v1,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        write_pkg(
            &v2,
            "@angular/cli",
            &pkg_json("@angular/cli", "19.0.0", r#"{"ng":"bin/ng.js"}"#),
        );
        refresh_bins(h.path(), "20.0.0", Some(&h.shim_src)).unwrap();
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert!(h.shim_exists("tsc") && h.shim_exists("ng"));
        assert_eq!(h.listed(), ["ng", "tsc"]);
    }

    #[test]
    fn a_bin_nobody_provides_any_more_is_removed_but_only_if_rigg_listed_it() {
        let h = Home::new();
        let v = h.version("22.0.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        // A file rigg did not create.
        fs::write(h.shims().join("mine.exe"), b"user file").unwrap();
        fs::remove_dir_all(v.join("node_modules").join("typescript")).unwrap();
        let out = refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert!(out.bins.is_empty());
        assert!(!h.shim_exists("tsc"));
        assert!(h.shims().join("mine.exe").is_file());
        assert!(h.listed().is_empty());
    }

    #[test]
    fn an_unlisted_file_with_a_bin_name_is_left_alone_with_a_warning() {
        let h = Home::new();
        let v = h.version("22.0.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        fs::create_dir_all(h.shims()).unwrap();
        fs::write(
            h.shims().join(shims::shim_file_name("tsc")),
            b"someone else's tsc",
        )
        .unwrap();
        let out = refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert_eq!(
            fs::read(h.shims().join(shims::shim_file_name("tsc"))).unwrap(),
            b"someone else's tsc"
        );
        assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
        assert!(out.warnings[0].contains("tsc"));
        assert!(!h.listed().contains(&"tsc".to_string()));
    }

    #[test]
    fn sync_after_an_uninstall_drops_the_bins_of_the_removed_version() {
        let h = Home::new();
        let v1 = h.version("20.0.0");
        let v2 = h.version("22.0.0");
        write_pkg(
            &v1,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        write_pkg(
            &v2,
            "@angular/cli",
            &pkg_json("@angular/cli", "19.0.0", r#"{"ng":"bin/ng.js"}"#),
        );
        refresh_bins(h.path(), "20.0.0", Some(&h.shim_src)).unwrap();
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        fs::remove_dir_all(&v1).unwrap();
        let out = sync_shims(h.path(), Some(&h.shim_src)).unwrap();
        assert!(out.bins.is_empty());
        assert!(!h.shim_exists("tsc") && h.shim_exists("ng"));
        assert_eq!(h.listed(), ["ng"]);
    }

    #[test]
    fn without_a_shim_source_only_the_index_is_written() {
        let h = Home::new();
        let v = h.version("22.0.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        let out = refresh_bins(h.path(), "22.0.0", None).unwrap();
        assert_eq!(out.bins, ["tsc"]);
        assert!(v.join("rigg-bins.json").is_file());
        assert!(!h.shims().exists());
    }

    #[test]
    fn a_missing_shim_source_is_an_error() {
        let h = Home::new();
        let v = h.version("22.0.0");
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        let err = refresh_bins(h.path(), "22.0.0", Some(&h.path().join("nope"))).unwrap_err();
        assert!(err.to_string().contains("nope"), "{err}");
        // The index was still written.
        assert!(v.join("rigg-bins.json").is_file());
    }

    #[test]
    fn a_version_without_bins_gets_no_index_file_until_it_had_one() {
        let h = Home::new();
        let v = h.version("22.0.0");
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert!(
            !v.join("rigg-bins.json").exists(),
            "adopt copies stay exact"
        );
        write_pkg(
            &v,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert!(v.join("rigg-bins.json").is_file());
        fs::remove_dir_all(v.join("node_modules")).unwrap();
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert!(read_index(&v).bins.is_empty());
        assert!(
            v.join("rigg-bins.json").is_file(),
            "an existing index is kept current"
        );
    }

    #[test]
    fn refreshing_a_version_that_is_not_installed_only_syncs_the_shims() {
        let h = Home::new();
        let out = refresh_bins(h.path(), "9.9.9", Some(&h.shim_src)).unwrap();
        assert!(out.bins.is_empty());
    }

    #[test]
    fn duplicate_names_across_versions_in_different_case_make_one_shim() {
        let h = Home::new();
        let v1 = h.version("20.0.0");
        let v2 = h.version("22.0.0");
        write_pkg(&v1, "a", &pkg_json("a", "1.0.0", r#"{"Tool":"x.js"}"#));
        write_pkg(&v2, "b", &pkg_json("b", "1.0.0", r#"{"tool":"y.js"}"#));
        refresh_bins(h.path(), "20.0.0", Some(&h.shim_src)).unwrap();
        refresh_bins(h.path(), "22.0.0", Some(&h.shim_src)).unwrap();
        assert_eq!(h.listed().len(), 1, "{:?}", h.listed());
    }

    // ------------------------------------------------------------ scan

    #[test]
    fn node_globals_lists_each_version_newest_first() {
        let h = Home::new();
        let v1 = h.version("20.9.0");
        let v2 = h.version("22.1.0");
        h.version("18.0.0");
        write_pkg(
            &v1,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        write_pkg(&v2, "npm", &pkg_json("npm", "10.0.0", r#"{"npm":"x"}"#));
        let g = node_globals(h.path());
        let versions: Vec<&str> = g.iter().map(|n| n.node_version.as_str()).collect();
        assert_eq!(versions, ["22.1.0", "20.9.0", "18.0.0"]);
        assert!(g[0].packages.is_empty());
        assert_eq!(g[1].packages[0].name, "typescript");
        assert!(g[2].packages.is_empty());
        assert!(node_globals(&h.path().join("nothing")).is_empty());
    }

    #[test]
    fn shared_globals_reads_appdata_npm() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(shared_globals(None), None);
        assert_eq!(shared_globals(Some(t.path())), None);
        let prefix = t.path().join("npm");
        let nm = prefix.join("node_modules");
        fs::create_dir_all(&nm).unwrap();
        let s = shared_globals(Some(t.path())).unwrap();
        assert_eq!(s.prefix, prefix.to_string_lossy());
        assert!(s.packages.is_empty());
        write_pkg(
            &prefix,
            "typescript",
            &pkg_json("typescript", "5.0.0", r#"{"tsc":"bin/tsc"}"#),
        );
        let s = shared_globals(Some(t.path())).unwrap();
        assert_eq!(s.packages.len(), 1);
        assert_eq!(s.packages[0].bins, ["tsc"]);
    }

    // ------------------------------------------------------------ args and failures

    #[test]
    fn npm_arguments_are_separate_and_complete() {
        let tail = ["--no-fund", "--no-audit", "--no-update-notifier"];
        let mut want = vec!["install".to_string(), "-g".into(), "typescript".into()];
        want.extend(tail.iter().map(|s| s.to_string()));
        assert_eq!(install_args("typescript", None), want);
        want[2] = "@angular/cli@19.0.1".into();
        assert_eq!(install_args("@angular/cli", Some("19.0.1")), want);
        want[2] = "typescript@latest".into();
        assert_eq!(update_args("typescript"), want);
        want[0] = "uninstall".into();
        want[2] = "typescript".into();
        assert_eq!(uninstall_args("typescript"), want);
    }

    fn lines(s: &[&str]) -> Vec<String> {
        s.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn npm_failures_are_classified() {
        let f = npm_failure(
            Some(1),
            &lines(&[
                "npm error code E404",
                "npm error 404 Not Found - GET https://registry.npmjs.org/nope - Not found",
                "npm error 404",
                "npm error A complete log of this run can be found in: C:\\x\\debug.log",
            ]),
            "",
        );
        assert_eq!(f.kind, NpmFailureKind::NoMatch);
        assert_eq!(
            f.message,
            "404 Not Found - GET https://registry.npmjs.org/nope - Not found"
        );
        let f = npm_failure(
            Some(1),
            &lines(&[
                "npm error code ETARGET",
                "npm error notarget No matching version found for x@99.",
            ]),
            "",
        );
        assert_eq!(f.kind, NpmFailureKind::NoMatch);
        assert_eq!(f.message, "notarget No matching version found for x@99.");
        for code in ["ENOTFOUND", "ECONNREFUSED", "ETIMEDOUT", "EAI_AGAIN"] {
            let f = npm_failure(
                Some(1),
                &lines(&[
                    &format!("npm error code {code}"),
                    "npm error network trouble",
                ]),
                "",
            );
            assert_eq!(f.kind, NpmFailureKind::Network, "{code}");
            assert_eq!(f.message, "network trouble");
        }
        // Codes in stdout count too.
        assert_eq!(
            npm_failure(Some(1), &[], "E404 something").kind,
            NpmFailureKind::NoMatch
        );
        // Anything else: the last stderr line, then the exit code.
        let f = npm_failure(Some(7), &lines(&["something odd", "", "last words  "]), "");
        assert_eq!(
            f,
            NpmFailure {
                kind: NpmFailureKind::Other,
                message: "last words".into()
            }
        );
        let f = npm_failure(Some(7), &[], "");
        assert_eq!(f.message, "npm exited with code 7");
        let f = npm_failure(None, &[], "");
        assert_eq!(f.message, "npm was stopped before it finished");
    }

    // ------------------------------------------------------------ run_global (fake npm)

    type Calls = Mutex<Vec<(PathBuf, Vec<String>)>>;

    fn no_calls() -> impl NpmRunner {
        FnRunner(
            |_: &Path,
             _: &[String],
             _: &mut dyn FnMut(&str),
             _: &CancelToken|
             -> Result<NpmRun, NpmRunError> { panic!("npm must not run") },
        )
    }

    fn ok_run() -> Result<NpmRun, NpmRunError> {
        Ok(NpmRun {
            code: Some(0),
            ..NpmRun::default()
        })
    }

    fn run(
        h: &Home,
        runner: &dyn NpmRunner,
        v: &str,
        action: GlobalAction,
        cancel: &CancelToken,
    ) -> (Result<GlobalOutcome, GlobalError>, Vec<GlobalEvent>) {
        let ctx = GlobalCtx {
            home: h.path(),
            shim_source: Some(&h.shim_src),
            runner,
        };
        let mut events = Vec::new();
        let r = run_global(&ctx, v, &action, cancel, &mut |e| events.push(e));
        (r, events)
    }

    fn install_ts() -> GlobalAction {
        GlobalAction::Install {
            package: "typescript".into(),
            spec: Some("5.6.2".into()),
        }
    }

    #[test]
    fn install_runs_npm_then_refreshes_and_reports_the_installed_version() {
        let h = Home::new();
        let vdir = h.version("22.1.0");
        let calls: Calls = Mutex::new(Vec::new());
        let runner = FnRunner(
            |vd: &Path, args: &[String], on_line: &mut dyn FnMut(&str), _: &CancelToken| {
                calls
                    .lock()
                    .unwrap()
                    .push((vd.to_path_buf(), args.to_vec()));
                write_pkg(
                    vd,
                    "typescript",
                    &pkg_json(
                        "typescript",
                        "5.6.2",
                        r#"{"tsc":"bin/tsc","tsserver":"bin/tsserver"}"#,
                    ),
                );
                on_line("npm info using npm@10");
                Ok(NpmRun {
                    code: Some(0),
                    ..NpmRun::default()
                })
            },
        );
        let (r, events) = run(&h, &runner, "22.1.0", install_ts(), &CancelToken::new());
        let out = r.unwrap();
        assert_eq!(out.package, "typescript");
        assert_eq!(out.version.as_deref(), Some("5.6.2"));
        assert_eq!(out.bins, ["tsc", "tsserver"]);
        assert_eq!(
            events,
            vec![
                GlobalEvent::Stage(GlobalStage::Npm),
                GlobalEvent::Line("npm info using npm@10".into()),
                GlobalEvent::Stage(GlobalStage::Finalize),
            ]
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, vdir);
        assert_eq!(calls[0].1, install_args("typescript", Some("5.6.2")));
        assert!(h.shim_exists("tsc") && h.shim_exists("tsserver"));
        assert_eq!(read_index(&vdir).bins["tsc"].package, "typescript");
    }

    #[test]
    fn install_without_a_spec_and_update_use_the_documented_arguments() {
        let h = Home::new();
        h.version("22.1.0");
        let calls: Calls = Mutex::new(Vec::new());
        let runner = FnRunner(
            |vd: &Path, args: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                calls
                    .lock()
                    .unwrap()
                    .push((vd.to_path_buf(), args.to_vec()));
                write_pkg(
                    vd,
                    "typescript",
                    &pkg_json("typescript", "5.7.0", r#"{"tsc":"bin/tsc"}"#),
                );
                ok_run()
            },
        );
        let c = CancelToken::new();
        let (r, _) = run(
            &h,
            &runner,
            "22.1.0",
            GlobalAction::Install {
                package: "typescript".into(),
                spec: None,
            },
            &c,
        );
        r.unwrap();
        let (r, _) = run(
            &h,
            &runner,
            "22.1.0",
            GlobalAction::Update {
                package: "typescript".into(),
            },
            &c,
        );
        let out = r.unwrap();
        assert_eq!(out.version.as_deref(), Some("5.7.0"));
        let calls = calls.lock().unwrap();
        assert_eq!(calls[0].1, install_args("typescript", None));
        assert_eq!(calls[1].1, update_args("typescript"));
    }

    #[test]
    fn uninstall_reports_and_removes_the_bins() {
        let h = Home::new();
        let vdir = h.version("22.1.0");
        write_pkg(
            &vdir,
            "typescript",
            &pkg_json("typescript", "5.6.2", r#"{"tsc":"bin/tsc"}"#),
        );
        refresh_bins(h.path(), "22.1.0", Some(&h.shim_src)).unwrap();
        assert!(h.shim_exists("tsc"));
        let runner = FnRunner(
            |vd: &Path, args: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                assert_eq!(args, uninstall_args("typescript"));
                fs::remove_dir_all(vd.join("node_modules").join("typescript")).unwrap();
                ok_run()
            },
        );
        let (r, events) = run(
            &h,
            &runner,
            "22.1.0",
            GlobalAction::Uninstall {
                package: "typescript".into(),
            },
            &CancelToken::new(),
        );
        let out = r.unwrap();
        assert_eq!(out.removed_bins, ["tsc"]);
        assert_eq!(out.version, None);
        assert!(!h.shim_exists("tsc"));
        assert_eq!(
            events.last(),
            Some(&GlobalEvent::Stage(GlobalStage::Finalize))
        );
    }

    #[test]
    fn invalid_input_is_refused_before_anything_runs() {
        let h = Home::new();
        h.version("22.1.0");
        let r = no_calls();
        let c = CancelToken::new();
        for bad in ["", "Bad Name", "a&b", "../x"] {
            let (res, ev) = run(
                &h,
                &r,
                "22.1.0",
                GlobalAction::Install {
                    package: bad.into(),
                    spec: None,
                },
                &c,
            );
            assert!(matches!(res, Err(GlobalError::InvalidSpec(_))), "{bad:?}");
            assert!(ev.is_empty());
        }
        for bad in ["", "1 2", "a;b"] {
            let (res, _) = run(
                &h,
                &r,
                "22.1.0",
                GlobalAction::Install {
                    package: "ok".into(),
                    spec: Some(bad.into()),
                },
                &c,
            );
            assert!(matches!(res, Err(GlobalError::InvalidSpec(_))), "{bad:?}");
        }
        for a in [
            GlobalAction::Update {
                package: "A".into(),
            },
            GlobalAction::Uninstall {
                package: "A".into(),
            },
        ] {
            let (res, _) = run(&h, &r, "22.1.0", a, &c);
            assert!(matches!(res, Err(GlobalError::InvalidSpec(_))));
        }
    }

    #[test]
    fn the_node_version_must_be_an_installed_rigg_version() {
        let h = Home::new();
        h.version("22.1.0");
        let r = no_calls();
        let c = CancelToken::new();
        for v in [
            "20.0.0",
            "",
            "22",
            r"..\22.1.0",
            "22.1.0\\..",
            "a/b",
            r"C:\x",
            // all dots and digits, but still a way out of `versions\node`
            "..",
            ".",
            "...",
        ] {
            let (res, _) = run(&h, &r, v, install_ts(), &c);
            assert_eq!(
                res,
                Err(GlobalError::NotInstalledNode { version: v.into() }),
                "{v:?}"
            );
        }
    }

    #[test]
    fn refreshing_the_bins_of_a_version_outside_the_versions_folder_is_refused() {
        let h = Home::new();
        h.version("22.1.0");
        // a folder next to `versions` that `versions\node\..\..\evil` reaches
        let evil = h.path().join("evil");
        fs::create_dir_all(evil.join("node_modules").join("pkg")).unwrap();
        fs::write(
            evil.join("node_modules").join("pkg").join("package.json"),
            r#"{"name":"pkg","version":"1.0.0","bin":{"pk":"cli.js"}}"#,
        )
        .unwrap();
        for v in [
            r"..\..\evil",
            "../../evil",
            "..",
            h.path().join("evil").to_str().unwrap(),
        ] {
            let err = refresh_bins(h.path(), v, Some(&h.shim_src)).unwrap_err();
            assert!(
                matches!(err, crate::Error::InvalidVersion(_)),
                "{v:?}: {err}"
            );
        }
        assert!(
            !evil.join("rigg-bins.json").exists(),
            "wrote outside the versions folder"
        );
        assert!(!h.shims().exists(), "nothing else touched");
    }

    #[test]
    fn update_and_uninstall_need_the_package_to_be_there() {
        let h = Home::new();
        h.version("22.1.0");
        let r = no_calls();
        let c = CancelToken::new();
        for a in [
            GlobalAction::Update {
                package: "typescript".into(),
            },
            GlobalAction::Uninstall {
                package: "typescript".into(),
            },
        ] {
            let (res, _) = run(&h, &r, "22.1.0", a, &c);
            assert_eq!(
                res,
                Err(GlobalError::NotInstalledPackage {
                    package: "typescript".into(),
                    node_version: "22.1.0".into()
                })
            );
        }
    }

    #[test]
    fn npm_failures_become_errors_and_leave_shims_alone() {
        let h = Home::new();
        h.version("22.1.0");
        let runner = FnRunner(
            |_: &Path, _: &[String], on_line: &mut dyn FnMut(&str), _: &CancelToken| {
                on_line("npm error code E404");
                Ok(NpmRun {
                    code: Some(1),
                    stdout: String::new(),
                    stderr: lines(&["npm error code E404", "npm error 404 Not Found - GET x"]),
                })
            },
        );
        let (res, events) = run(&h, &runner, "22.1.0", install_ts(), &CancelToken::new());
        assert_eq!(
            res,
            Err(GlobalError::Npm(NpmFailure {
                kind: NpmFailureKind::NoMatch,
                message: "404 Not Found - GET x".into()
            }))
        );
        assert!(!events.contains(&GlobalEvent::Stage(GlobalStage::Finalize)));
    }

    #[test]
    fn runner_errors_map_to_global_errors() {
        let h = Home::new();
        h.version("22.1.0");
        let c = CancelToken::new();
        for (err, want) in [
            (NpmRunError::Cancelled, GlobalError::Cancelled),
            (
                NpmRunError::Timeout,
                GlobalError::Io("npm did not finish within 10 minutes and was stopped".into()),
            ),
            (
                NpmRunError::Spawn("boom".into()),
                GlobalError::Io("could not start npm: boom".into()),
            ),
        ] {
            let e = err.clone();
            let runner = FnRunner(
                move |_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                    Err(e.clone())
                },
            );
            let (res, _) = run(&h, &runner, "22.1.0", install_ts(), &c);
            assert_eq!(res, Err(want), "{err:?}");
        }
        // A run without an exit code (killed from outside).
        let runner = FnRunner(
            |_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| Ok(NpmRun::default()),
        );
        let (res, _) = run(&h, &runner, "22.1.0", install_ts(), &c);
        assert!(matches!(
            res,
            Err(GlobalError::Npm(NpmFailure {
                kind: NpmFailureKind::Other,
                ..
            }))
        ));
    }

    #[test]
    fn a_cancelled_token_stops_before_npm_runs() {
        let h = Home::new();
        h.version("22.1.0");
        let c = CancelToken::new();
        c.cancel();
        let (res, ev) = run(&h, &no_calls(), "22.1.0", install_ts(), &c);
        assert_eq!(res, Err(GlobalError::Cancelled));
        assert!(ev.is_empty());
    }

    #[test]
    fn success_without_the_package_on_disk_is_an_error() {
        let h = Home::new();
        h.version("22.1.0");
        let runner =
            FnRunner(|_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| ok_run());
        let (res, _) = run(&h, &runner, "22.1.0", install_ts(), &CancelToken::new());
        match res {
            Err(GlobalError::Io(m)) => assert!(m.contains("typescript"), "{m}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_failing_refresh_is_only_a_warning() {
        let h = Home::new();
        h.version("22.1.0");
        let runner = FnRunner(
            |vd: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                write_pkg(
                    vd,
                    "typescript",
                    &pkg_json("typescript", "5.6.2", r#"{"tsc":"bin/tsc"}"#),
                );
                ok_run()
            },
        );
        let ctx = GlobalCtx {
            home: h.path(),
            shim_source: Some(&h.path().join("missing-shim")),
            runner: &runner,
        };
        let mut events = Vec::new();
        let out = run_global(
            &ctx,
            "22.1.0",
            &install_ts(),
            &CancelToken::new(),
            &mut |e| events.push(e),
        )
        .unwrap();
        assert_eq!(out.bins, ["tsc"]);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, GlobalEvent::Warn(m) if m.contains("missing-shim"))),
            "{events:?}"
        );
    }

    #[test]
    fn index_warnings_are_passed_on() {
        let h = Home::new();
        h.version("22.1.0");
        let runner = FnRunner(
            |vd: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                write_pkg(
                    vd,
                    "typescript",
                    &pkg_json("typescript", "5.6.2", r#"{"node":"bin/x","tsc":"bin/tsc"}"#),
                );
                ok_run()
            },
        );
        let (res, events) = run(&h, &runner, "22.1.0", install_ts(), &CancelToken::new());
        assert_eq!(res.unwrap().bins, ["tsc"]);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, GlobalEvent::Warn(m) if m.contains("node")))
        );
    }

    // ------------------------------------------------------------ the real runner (offline)

    #[test]
    fn npm_command_sets_prefix_path_and_script() {
        let dir = PathBuf::from(r"C:\v\node\22.1.0");
        let cmd = npm_command(&dir, &["install".into(), "-g".into(), "x".into()]);
        assert_eq!(cmd.get_program(), dir.join("node.exe").as_os_str());
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args[0],
            dir.join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js")
                .to_string_lossy()
        );
        assert_eq!(&args[1..], ["install", "-g", "x"]);
        let env: BTreeMap<String, String> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(env["NPM_CONFIG_PREFIX"], dir.to_string_lossy());
        assert!(
            env["PATH"]
                .to_ascii_lowercase()
                .starts_with(&dir.to_string_lossy().to_ascii_lowercase())
        );
    }

    #[cfg(windows)]
    #[test]
    fn npm_command_keeps_its_own_prefix_when_run_from_an_npm_script() {
        let dir = PathBuf::from(r"C:\v\node\22.1.0");
        let parent = vec![
            (
                std::ffi::OsString::from("npm_lifecycle_event"),
                std::ffi::OsString::from("tauri"),
            ),
            (
                std::ffi::OsString::from("npm_config_prefix"),
                std::ffi::OsString::from(r"C:\app"),
            ),
            (
                std::ffi::OsString::from("npm_config_cache"),
                std::ffi::OsString::from(r"C:\c"),
            ),
        ];
        let cmd = npm_command_with_env(&dir, &["ls".into()], parent);
        let envs: Vec<_> = cmd.get_envs().collect();
        let prefix: Vec<_> = envs
            .iter()
            .filter(|(k, _)| {
                k.to_string_lossy()
                    .eq_ignore_ascii_case("npm_config_prefix")
            })
            .collect();
        assert_eq!(prefix.len(), 1, "{envs:?}");
        assert_eq!(prefix[0].1, Some(dir.as_os_str()));
        // Other inherited npm settings are removed.
        assert!(envs.iter().any(|(k, v)| {
            k.to_string_lossy().eq_ignore_ascii_case("npm_config_cache") && v.is_none()
        }));
        // The explicit colour setting is still set.
        assert!(
            envs.iter()
                .any(|(k, v)| *k == "NPM_CONFIG_COLOR" && v.is_some())
        );
    }

    #[cfg(windows)]
    mod process {
        use super::*;
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        use std::time::Instant;

        fn cmd(script: &str) -> Command {
            let mut c = Command::new("cmd.exe");
            c.arg("/C").raw_arg(script);
            c
        }

        const LONG: Duration = Duration::from_secs(60);

        #[test]
        fn stderr_lines_stream_and_the_exit_code_is_returned() {
            let mut seen = Vec::new();
            let out = run_process(
                cmd(">&2 echo one& echo out& >&2 echo two& exit 3"),
                LONG,
                &mut |l| seen.push(l.to_string()),
                &CancelToken::new(),
            )
            .unwrap();
            assert_eq!(out.code, Some(3));
            assert_eq!(seen, ["one", "two"]);
            assert_eq!(out.stderr, ["one", "two"]);
            assert_eq!(out.stdout.trim(), "out");
        }

        #[test]
        fn a_missing_program_is_a_spawn_error() {
            let err = run_process(
                Command::new(r"C:\definitely\not\here.exe"),
                LONG,
                &mut |_| {},
                &CancelToken::new(),
            )
            .unwrap_err();
            assert!(matches!(err, NpmRunError::Spawn(_)), "{err:?}");
        }

        #[test]
        fn a_long_run_is_stopped_at_the_timeout() {
            let start = Instant::now();
            let mut c = Command::new("ping.exe");
            c.args(["-n", "60", "127.0.0.1"]);
            let err = run_process(
                c,
                Duration::from_millis(300),
                &mut |_| {},
                &CancelToken::new(),
            )
            .unwrap_err();
            assert_eq!(err, NpmRunError::Timeout);
            assert!(start.elapsed() < Duration::from_secs(30));
        }

        #[test]
        fn cancel_stops_the_whole_process_tree() {
            let cancel = CancelToken::new();
            let c2 = cancel.clone();
            let start = Instant::now();
            let err = run_process(
                cmd(">&2 echo go& ping -n 60 127.0.0.1 >nul"),
                LONG,
                &mut |_| c2.cancel(),
                &cancel,
            )
            .unwrap_err();
            assert_eq!(err, NpmRunError::Cancelled);
            assert!(start.elapsed() < Duration::from_secs(30));
        }

        #[test]
        fn a_token_cancelled_up_front_never_starts_the_process() {
            let cancel = CancelToken::new();
            cancel.cancel();
            let err = run_process(cmd("exit 0"), LONG, &mut |_| {}, &cancel).unwrap_err();
            assert_eq!(err, NpmRunError::Cancelled);
        }

        #[test]
        fn only_the_last_stderr_lines_are_kept() {
            let out = run_process(
                cmd("for /L %i in (1,1,300) do @>&2 echo line%i"),
                LONG,
                &mut |_| {},
                &CancelToken::new(),
            )
            .unwrap();
            assert_eq!(out.stderr.len(), 200);
            assert_eq!(out.stderr.last().unwrap(), "line300");
        }
    }
}
