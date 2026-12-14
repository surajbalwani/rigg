//! `uv tool list`: `name vX.Y.Z` lines, each followed by `- binary` lines.

use super::EcoTool;

fn strip_exe(app: &str) -> String {
    app.strip_suffix(".exe").unwrap_or(app).to_string()
}

pub fn parse(out: &str) -> Vec<EcoTool> {
    let mut v: Vec<EcoTool> = Vec::new();
    for raw in out.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(bin) = line.strip_prefix("- ") {
            if let Some(last) = v.last_mut() {
                last.bins.push(strip_exe(bin.trim()));
            }
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(name), Some(ver)) = (words.next(), words.next()) else {
            continue;
        };
        let Some(version) = ver.strip_prefix('v') else {
            continue;
        };
        if !version.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        v.push(EcoTool {
            name: name.to_string(),
            version: version.to_string(),
            bins: Vec::new(),
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const REAL: &str = include_str!("../fixtures/dev-pc-2026-11-21/uv-tool-list.txt");

    #[test]
    fn no_tools_installed() {
        assert!(parse(REAL).is_empty());
        assert!(parse("").is_empty());
    }

    #[test]
    fn parses_tools_and_their_binaries() {
        let out = "black v24.1.0\r\n- black.exe\r\n- blackd.exe\r\nruff v0.5.0\r\n- ruff.exe\r\n";
        let v = parse(out);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "black");
        assert_eq!(v[0].version, "24.1.0");
        assert_eq!(v[0].bins, ["black", "blackd"]);
        assert_eq!(v[1].bins, ["ruff"]);
    }

    #[test]
    fn ignores_warnings_and_orphan_binaries() {
        let out = "- orphan\r\nwarning: something odd\r\nsingle\r\nthing vNext\r\nok v1.0\r\n";
        let v = parse(out);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "ok");
        assert!(v[0].bins.is_empty());
    }

    proptest! {
        #[test]
        fn never_panics(s in "\\PC{0,200}") {
            let _ = parse(&s);
        }
    }
}
