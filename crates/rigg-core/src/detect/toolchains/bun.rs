//! Bun: `bun.exe` on PATH.

use super::common::{Detection, Env, SimpleProbe, detect_simple};
use super::host::Host;
use super::types::{InstallKind, ToolchainId};
use crate::detect::npm::parse_version_output;

/// First line of `bun --version` (`1.3.5`).
pub fn parse_version(out: &str) -> Option<String> {
    parse_version_output("bun", out)
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    detect_simple(
        host,
        env,
        &SimpleProbe {
            tc: ToolchainId::Bun,
            bin: "bun",
            args: &["--version"],
            parse: &parse_version,
            kind: &|_| InstallKind::Runtime,
            is_stub: &|_| false,
        },
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::super::types::{InstallSource, Management};
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn parses_the_first_line() {
        assert_eq!(parse_version("1.3.5\r\n").as_deref(), Some("1.3.5"));
        assert_eq!(parse_version("\n1.2.0\n").as_deref(), Some("1.2.0"));
        assert_eq!(parse_version("v1.0.0").as_deref(), Some("1.0.0"));
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn detects_a_user_install() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Users\me\.bun\bin")
            .file(r"C:\Users\me\.bun\bin\bun.exe", 1)
            .out(r"C:\Users\me\.bun\bin\bun.exe", &["--version"], "1.3.5\r\n");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        assert_eq!(d.installed[0].source, InstallSource::Other);
        assert_eq!(d.installed[0].kind, InstallKind::Runtime);
        assert!(d.active_path.is_some());
        assert_eq!(
            detect(&FakeHost::new(), &Env::default()).management,
            Management::Absent
        );
    }

    proptest! {
        #[test]
        fn never_panics(s in "\\PC{0,80}") {
            let _ = parse_version(&s);
        }
    }
}
