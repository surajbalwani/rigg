//! Go: `go.exe` on PATH plus `GOROOT`.

use std::path::Path;

use super::common::{Candidate, Detection, Env, SimpleProbe, detect_simple};
use super::host::Host;
use super::types::{InstallKind, ToolchainId};

/// Version from `go version go1.25.4 windows/amd64` (`1.25.4`). Release candidates keep their
/// suffix (`1.26rc1`); a `devel` build reports its revision tag.
pub fn parse_version(out: &str) -> Option<String> {
    let line = out.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut words = line.split_whitespace();
    if words.next()? != "go" || words.next()? != "version" {
        return None;
    }
    let mut word = words.next()?;
    if word == "devel" {
        word = words.next()?;
    }
    let v = word.strip_prefix("go").unwrap_or(word);
    (!v.is_empty() && v.starts_with(|c: char| c.is_ascii_digit())).then(|| v.to_string())
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    let mut extra = Vec::new();
    if let Some(root) = &env.goroot {
        let exe = Path::new(root).join("bin").join("go.exe");
        if host.is_file(&exe) {
            extra.push(Candidate {
                path: exe,
                stub: false,
                eligible: false,
            });
        }
    }
    detect_simple(
        host,
        env,
        &SimpleProbe {
            tc: ToolchainId::Go,
            bin: "go",
            args: &["version"],
            parse: &parse_version,
            kind: &|_| InstallKind::Sdk,
            is_stub: &|_| false,
        },
        extra,
    )
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::super::types::Management;
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn parses_release_rc_and_devel() {
        assert_eq!(
            parse_version("go version go1.25.4 windows/amd64\r\n").as_deref(),
            Some("1.25.4")
        );
        assert_eq!(
            parse_version("go version go1.26rc1 windows/amd64").as_deref(),
            Some("1.26rc1")
        );
        assert_eq!(
            parse_version("go version devel go1.27-abc123 Mon Jan 1 windows/amd64").as_deref(),
            Some("1.27-abc123")
        );
        assert_eq!(
            parse_version("\r\n\r\ngo version go1.21 linux/arm64").as_deref(),
            Some("1.21")
        );
    }

    #[test]
    fn rejects_other_output() {
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("go: command not found"), None);
        assert_eq!(parse_version("go version"), None);
        assert_eq!(parse_version("go version go"), None);
        assert_eq!(parse_version("go version devel"), None);
        assert_eq!(parse_version("hello"), None);
    }

    #[test]
    fn path_and_goroot_are_both_listed_with_path_active() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Program Files\Go\bin")
            .with_env("GOROOT", r"D:\go1.24")
            .file(r"C:\Program Files\Go\bin\go.exe", 1)
            .file(r"D:\go1.24\bin\go.exe", 1)
            .out(
                r"C:\Program Files\Go\bin\go.exe",
                &["version"],
                "go version go1.25.4 windows/amd64",
            )
            .out(
                r"D:\go1.24\bin\go.exe",
                &["version"],
                "go version go1.24.0 windows/amd64",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        assert_eq!(d.installed.len(), 2);
        assert_eq!(d.installed[0].kind, InstallKind::Sdk);
        assert_eq!(
            d.active_path.as_deref(),
            Some(r"C:\Program Files\Go\bin\go.exe")
        );
    }

    #[test]
    fn a_missing_goroot_binary_is_ignored() {
        let h = FakeHost::new().with_env("GOROOT", r"D:\gone");
        assert_eq!(detect(&h, &Env::load(&h)).management, Management::Absent);
    }

    proptest! {
        #[test]
        fn never_panics(s in "\\PC{0,80}") {
            let _ = parse_version(&s);
        }
    }
}
