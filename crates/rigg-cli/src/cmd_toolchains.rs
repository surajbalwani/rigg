//! `rigg toolchains` and `rigg tools`: everything detected on this PC.

use crate::ui;
use anyhow::Result;
use rigg_core::detect::toolchains::{Management, Severity, Toolchain};
use rigg_core::detect::{GlobalToolsReport, ToolchainsReport};
use serde::Serialize;
use std::process::ExitCode;

/// The kebab-case name serde uses (`delegated`, `dotnet-tool`, ...).
fn label<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn toolchains(as_json: bool) -> Result<ExitCode> {
    let report = rigg_core::detect::scan_toolchains()?;
    if as_json {
        outln!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_toolchains(&report);
    }
    Ok(ExitCode::SUCCESS)
}

pub fn tools(as_json: bool) -> Result<ExitCode> {
    let report = rigg_core::detect::scan_global_tools()?;
    if as_json {
        outln!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_tools(&report);
    }
    Ok(ExitCode::SUCCESS)
}

fn active_text(t: &Toolchain) -> String {
    match &t.active {
        Some(a) => a.version.clone(),
        None => "-".to_string(),
    }
}

/// Only what exists is listed: absent toolchains never appear in the human view.
fn print_toolchains(r: &ToolchainsReport) {
    let found: Vec<&Toolchain> = r
        .toolchains
        .iter()
        .filter(|t| t.management != Management::Absent)
        .collect();
    if found.is_empty() {
        outln!("No toolchains found on this PC.");
    } else {
        let rows: Vec<[String; 5]> = found
            .iter()
            .map(|t| {
                [
                    t.id.id().to_string(),
                    t.name.clone(),
                    label(&t.management),
                    active_text(t),
                    t.installed.len().to_string(),
                ]
            })
            .collect();
        let head = ["TOOLCHAIN", "NAME", "MANAGEMENT", "ACTIVE", "INSTALLED"];
        let mut w = head.map(str::len);
        for row in &rows {
            for (i, c) in row.iter().enumerate() {
                w[i] = w[i].max(c.len());
            }
        }
        let fmt = |row: &[String]| {
            format!(
                "{:<w0$}  {:<w1$}  {:<w2$}  {:<w3$}  {}",
                row[0],
                row[1],
                row[2],
                row[3],
                row[4],
                w0 = w[0],
                w1 = w[1],
                w2 = w[2],
                w3 = w[3]
            )
        };
        outln!("{}", fmt(&head.map(String::from)));
        for row in &rows {
            outln!("{}", fmt(row));
        }
    }

    let mut any = false;
    for t in &r.toolchains {
        for i in &t.issues {
            if !any {
                outln!();
                any = true;
            }
            let tag = match i.severity {
                Severity::Error => ui::red("error"),
                Severity::Warn => ui::yellow("warn "),
                Severity::Info => "info ".to_string(),
            };
            outln!("{tag} {}", i.title);
            if let Some(fix) = &i.fix {
                outln!("      fix: {fix}");
            }
        }
    }
}

fn print_tools(r: &GlobalToolsReport) {
    let installed: Vec<_> = r.tools.iter().filter(|t| t.installed).collect();
    if installed.is_empty() {
        outln!("No global tools found.");
        return;
    }
    let rows: Vec<[String; 4]> = installed
        .iter()
        .map(|t| {
            [
                label(&t.ecosystem),
                t.name.clone(),
                t.version.clone().unwrap_or_else(|| "-".into()),
                t.source.map(|s| label(&s)).unwrap_or_default(),
            ]
        })
        .collect();
    let mut w = [9usize, 4, 7, 6];
    for row in &rows {
        for (i, c) in row.iter().enumerate() {
            w[i] = w[i].max(c.len());
        }
    }
    let line = |a: &str, b: &str, c: &str, d: &str| {
        format!(
            "{a:<w0$}  {b:<w1$}  {c:<w2$}  {d}",
            w0 = w[0],
            w1 = w[1],
            w2 = w[2]
        )
        .trim_end()
        .to_string()
    };
    outln!("{}", line("ECOSYSTEM", "NAME", "VERSION", "SOURCE"));
    for row in &rows {
        outln!("{}", line(&row[0], &row[1], &row[2], &row[3]));
    }
}
