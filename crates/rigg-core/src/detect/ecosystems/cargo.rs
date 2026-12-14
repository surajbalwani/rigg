//! `cargo install --list`: `name v1.2.3:` lines followed by indented binaries.

use super::EcoTool;

fn strip_exe(app: &str) -> String {
    app.strip_suffix(".exe").unwrap_or(app).to_string()
}

pub fn parse(out: &str) -> Vec<EcoTool> {
    let mut v: Vec<EcoTool> = Vec::new();
    for raw in out.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        if raw.starts_with(char::is_whitespace) {
            if let Some(last) = v.last_mut() {
                last.bins.push(strip_exe(raw.trim()));
            }
            continue;
        }
        // `name v1.2.3:` or `name v1.2.3 (https://github.com/x/y#abc):`
        let Some(head) = raw.trim_end().strip_suffix(':') else {
            continue;
        };
        let mut words = head.split_whitespace();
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

    const REAL: &str = include_str!("../fixtures/dev-pc-2026-11-21/cargo-install-list.txt");

    #[test]
    fn parses_the_real_output() {
        let v = parse(REAL);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "cargo-llvm-cov");
        assert_eq!(v[0].version, "0.9.2");
        assert_eq!(v[0].bins, ["cargo-llvm-cov"]);
    }

    #[test]
    fn git_and_path_sources_and_several_binaries() {
        let out = "ripgrep v14.1.0:\r\n    rg.exe\r\n\
                   mytool v0.1.0 (https://github.com/me/mytool#abc123):\r\n    mytool.exe\r\n    mytool-helper.exe\r\n\
                   local v1.0.0 (C:\\code\\local):\r\n    local.exe\r\n";
        let v = parse(out);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].name, "mytool");
        assert_eq!(v[1].bins, ["mytool", "mytool-helper"]);
        assert_eq!(v[2].version, "1.0.0");
    }

    #[test]
    fn junk_is_ignored() {
        assert!(parse("").is_empty());
        assert!(parse("    orphan.exe\r\n").is_empty());
        assert!(parse("error: something\r\nno colon v1.0.0\r\nname vX:\r\nname:\r\n").is_empty());
    }

    proptest! {
        #[test]
        fn never_panics(s in "\\PC{0,200}") {
            let _ = parse(&s);
        }
    }
}
