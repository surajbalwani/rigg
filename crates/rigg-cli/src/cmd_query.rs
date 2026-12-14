//! list, ls-remote, current, which, env.

use crate::index;
use crate::ops;
use crate::ui;
use anyhow::{Result, bail};
use rigg_core::install::{self, NodeRelease};
use rigg_core::{Tool, paths};
use serde_json::json;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

fn print_json(v: &serde_json::Value) {
    outln!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

pub fn list(tool: Option<Tool>, as_json: bool) -> Result<ExitCode> {
    let tool = tool.unwrap_or(Tool::Node);
    ops::require_supported(tool)?;
    let installed = ops::installed_sorted()?;
    let default = ops::global_default(&installed)?.and_then(|(_, m)| m);
    let current = ops::current_for_cwd()?.and_then(|c| c.version);
    let idx = index::cached_any().unwrap_or_default();

    if as_json {
        let versions: Vec<_> = installed
            .iter()
            .map(|v| {
                json!({
                    "version": v,
                    "lts": index::lts_name(&idx, v),
                    "isDefault": default.as_deref() == Some(v.as_str()),
                    "isCurrent": current.as_deref() == Some(v.as_str()),
                    "path": paths::version_dir(Tool::Node, v).map(|p| p.display().to_string()).unwrap_or_default(),
                })
            })
            .collect();
        print_json(&json!({ "tool": "node", "versions": versions }));
        return Ok(ExitCode::SUCCESS);
    }

    if installed.is_empty() {
        outln!("No node versions installed. Try: rigg install lts/*");
        return Ok(ExitCode::SUCCESS);
    }
    let width = installed.iter().map(|v| v.len() + 1).max().unwrap_or(0);
    for v in &installed {
        let is_default = default.as_deref() == Some(v.as_str());
        let is_current = current.as_deref() == Some(v.as_str());
        let marker = if is_current {
            ui::green("→")
        } else if is_default {
            "*".to_string()
        } else {
            " ".to_string()
        };
        let name = match index::lts_name(&idx, v) {
            Some(n) => format!("({n})"),
            None => String::new(),
        };
        let tag = if is_default { "default" } else { "" };
        let line = format!("{marker} {:<width$}  {name:<10}  {tag}", format!("v{v}"));
        outln!("{}", line.trim_end());
    }
    Ok(ExitCode::SUCCESS)
}

fn semver_of(r: &NodeRelease) -> Option<semver::Version> {
    semver::Version::parse(r.bare_version()).ok()
}

/// Today as (year, month, day), UTC.
fn today() -> (i64, u32, u32) {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

fn parse_date(s: &str) -> Option<(i64, u32, u32)> {
    let mut it = s.split('-');
    Some((
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    ))
}

fn months_between(from: (i64, u32, u32), to: (i64, u32, u32)) -> i64 {
    let mut m = (to.0 - from.0) * 12 + (to.1 as i64 - from.1 as i64);
    if to.2 < from.2 {
        m -= 1;
    }
    m
}

/// Lifecycle state of a major line, derived from the index alone: LTS lines are `active` for
/// 12 months after their first LTS release, `maintenance` until 30 months, then `eol`; a
/// non-LTS line is `current` when it is the newest major, else `eol`.
fn lifecycle(
    major: u64,
    releases: &[&NodeRelease],
    newest_major: u64,
    now: (i64, u32, u32),
) -> &'static str {
    let lts_start = releases
        .iter()
        .filter(|r| semver_of(r).is_some_and(|v| v.major == major) && r.lts.is_some())
        .filter_map(|r| parse_date(&r.date))
        .min();
    match lts_start {
        None if major == newest_major => "current",
        None => "eol",
        Some(d) => match months_between(d, now) {
            m if m < 12 => "active",
            m if m < 30 => "maintenance",
            _ => "eol",
        },
    }
}

pub struct LsRemote {
    pub tool: Option<Tool>,
    pub lts: bool,
    pub major: Option<u64>,
    pub latest_per_major: bool,
    pub pre: bool,
    pub json: bool,
}

pub fn ls_remote(o: LsRemote) -> Result<ExitCode> {
    let tool = o.tool.unwrap_or(Tool::Node);
    ops::require_supported(tool)?;
    let loaded = index::load(index::MAX_AGE)?;
    if let Some(n) = &loaded.note {
        eprintln!("rigg: {n}");
    }
    let installed = ops::installed_sorted()?;
    let artifact = format!("win-{}-zip", install::host_node_arch());

    let mut all: Vec<&NodeRelease> = loaded
        .releases
        .iter()
        .filter(|r| r.has_file(&artifact) && semver_of(r).is_some())
        .collect();
    all.sort_by_key(|r| std::cmp::Reverse(semver_of(r)));
    let newest_major = all
        .iter()
        .filter_map(|r| semver_of(r))
        .filter(|v| v.pre.is_empty())
        .map(|v| v.major)
        .max()
        .unwrap_or(0);

    let mut shown: Vec<&NodeRelease> = all
        .iter()
        .copied()
        .filter(|r| o.pre || semver_of(r).is_some_and(|v| v.pre.is_empty()))
        .filter(|r| !o.lts || r.lts.is_some())
        .filter(|r| {
            o.major
                .is_none_or(|m| semver_of(r).is_some_and(|v| v.major == m))
        })
        .collect();

    // One entry per major: the newest version of each.
    let mut majors: Vec<u64> = Vec::new();
    if o.latest_per_major {
        let mut seen = Vec::new();
        shown.retain(|r| {
            let m = semver_of(r).map(|v| v.major).unwrap_or(0);
            if seen.contains(&m) {
                false
            } else {
                seen.push(m);
                majors.push(m);
                true
            }
        });
    }

    let is_installed = |r: &NodeRelease| installed.iter().any(|i| i == r.bare_version());
    let now = today();

    if o.json {
        let versions: Vec<_> = shown
            .iter()
            .map(|r| {
                let mut v = json!({
                    "version": r.bare_version(),
                    "date": r.date,
                    "lts": r.lts,
                    "security": r.security,
                    "installed": is_installed(r),
                });
                if o.latest_per_major {
                    let major = semver_of(r).map(|v| v.major).unwrap_or(0);
                    v["lifecycle"] = json!(lifecycle(major, &all, newest_major, now));
                }
                v
            })
            .collect();
        print_json(&json!({ "tool": "node", "versions": versions }));
        return Ok(ExitCode::SUCCESS);
    }

    for r in shown {
        let name = r
            .lts
            .as_deref()
            .map(|n| format!("({n})"))
            .unwrap_or_default();
        let mut line = format!("v{:<18} {name:<12}", r.bare_version());
        if o.latest_per_major {
            let major = semver_of(r).map(|v| v.major).unwrap_or(0);
            // The codename belongs to the whole line, not just this release.
            if r.lts.is_none()
                && let Some(n) = all
                    .iter()
                    .find(|x| semver_of(x).is_some_and(|v| v.major == major) && x.lts.is_some())
                    .and_then(|x| x.lts.as_deref())
            {
                line = format!("v{:<18} {:<12}", r.bare_version(), format!("({n})"));
            }
            line.push_str(&format!(" {}", lifecycle(major, &all, newest_major, now)));
        } else {
            line.push_str(&format!(" {}", r.date));
            if r.security {
                line.push_str("  security");
            }
        }
        if is_installed(r) {
            line.push_str("  installed");
        }
        outln!("{}", line.trim_end());
    }
    Ok(ExitCode::SUCCESS)
}

pub fn current(tool: Option<Tool>, as_json: bool) -> Result<ExitCode> {
    let tool = tool.unwrap_or(Tool::Node);
    ops::require_supported(tool)?;
    let cur = ops::current_for_cwd()?;
    if as_json {
        let v = match &cur {
            Some(c) => json!({
                "tool": "node",
                "spec": c.spec,
                "version": c.version,
                "source": c.source,
                "sourceLabel": c.source.describe(),
                "installed": c.version.is_some(),
            }),
            None => json!({
                "tool": "node", "spec": null, "version": null, "source": null,
                "sourceLabel": null, "installed": false,
            }),
        };
        print_json(&v);
        return Ok(if cur.is_some() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    match cur {
        Some(c) => {
            let (shown, extra) = match &c.version {
                Some(v) => (v.clone(), ""),
                None => (c.spec.clone(), ", not installed"),
            };
            outln!("node {shown} ({}{extra})", ops::describe_source(&c.source));
            Ok(ExitCode::SUCCESS)
        }
        None => {
            eprintln!("no version of node is configured for this directory");
            Ok(ExitCode::FAILURE)
        }
    }
}

/// Resolve the version for the current directory and require it to be installed.
fn resolve_installed() -> Result<String> {
    let Some(c) = ops::current_for_cwd()? else {
        bail!("no version of node is configured for this directory");
    };
    match c.version {
        Some(v) => Ok(v),
        None => bail!(
            "node {} is not installed. Run: {}",
            c.spec,
            install::install_hint("node", &c.spec, true)
        ),
    }
}

pub fn which(tool: Option<Tool>) -> Result<ExitCode> {
    let tool = tool.unwrap_or(Tool::Node);
    ops::require_supported(tool)?;
    let version = resolve_installed()?;
    outln!("{}", paths::tool_exe(tool, &version)?.display());
    Ok(ExitCode::SUCCESS)
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Shell {
    Powershell,
    Cmd,
    Bash,
}

/// `C:\a\b` as `/c/a/b` for Git Bash / MSYS shells.
fn to_bash_path(p: &str) -> String {
    let s = p.replace('\\', "/");
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        format!("/{}{}", (b[0] as char).to_ascii_lowercase(), &s[2..])
    } else {
        s
    }
}

pub fn env_script(shell: Shell, bin_dir: &str) -> String {
    match shell {
        Shell::Powershell => {
            let q = bin_dir
                .replace('`', "``")
                .replace('"', "`\"")
                .replace('$', "`$");
            format!("$env:PATH = \"{q};\" + $env:PATH")
        }
        Shell::Cmd => format!("set \"PATH={bin_dir};%PATH%\""),
        Shell::Bash => format!("export PATH=\"{}:$PATH\"", to_bash_path(bin_dir)),
    }
}

pub fn env(tool: Option<Tool>, shell: Shell, as_json: bool) -> Result<ExitCode> {
    let tool = tool.unwrap_or(Tool::Node);
    ops::require_supported(tool)?;
    let version = resolve_installed()?;
    let bin = paths::tool_bin_dir(Tool::Node, &version)?;
    let bin = bin.display().to_string();
    if as_json {
        print_json(&json!({ "tool": "node", "version": version, "binDir": bin }));
    } else {
        outln!("{}", env_script(shell, &bin));
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells() {
        let d = r"C:\h\versions\node\24.1.0";
        assert_eq!(
            env_script(Shell::Powershell, d),
            r#"$env:PATH = "C:\h\versions\node\24.1.0;" + $env:PATH"#
        );
        assert_eq!(
            env_script(Shell::Cmd, d),
            r#"set "PATH=C:\h\versions\node\24.1.0;%PATH%""#
        );
        assert_eq!(
            env_script(Shell::Bash, d),
            r#"export PATH="/c/h/versions/node/24.1.0:$PATH""#
        );
    }

    #[test]
    fn lifecycle_states() {
        let mk = |v: &str, date: &str, lts: Option<&str>| NodeRelease {
            version: v.into(),
            date: date.into(),
            lts: lts.map(str::to_string),
            files: vec![],
            security: false,
        };
        let a = mk("v24.0.0", "2025-05-06", None);
        let b = mk("v24.12.0", "2025-12-10", Some("Krypton"));
        let c = mk("v25.0.0", "2025-10-20", None);
        let d = mk("v22.0.0", "2024-04-24", None);
        let e = mk("v22.12.0", "2024-12-03", Some("Jod"));
        let all = vec![&a, &b, &c, &d, &e];
        let now = (2026, 11, 21);
        assert_eq!(lifecycle(24, &all, 25, now), "active"); // LTS since 2025-12 (11 months)
        assert_eq!(lifecycle(22, &all, 25, now), "maintenance"); // 23 months
        assert_eq!(lifecycle(25, &all, 25, now), "current");
        assert_eq!(lifecycle(23, &all, 25, now), "eol");
        assert_eq!(lifecycle(22, &all, 25, (2027, 7, 1)), "eol");
        assert_eq!(lifecycle(24, &all, 25, (2028, 7, 1)), "eol");
    }

    #[test]
    fn civil_date_roundtrip_is_sane() {
        let (y, m, d) = today();
        assert!(y >= 2025 && (1..=12).contains(&m) && (1..=31).contains(&d));
    }
}
