//! Deno: `deno.exe` on PATH.

use super::common::{Detection, Env, SimpleProbe, detect_simple};
use super::host::Host;
use super::types::{InstallKind, ToolchainId};
use crate::detect::npm::parse_version_output;

/// `deno 2.5.1 (stable, release, x86_64-pc-windows-msvc)` gives `2.5.1`.
pub fn parse_version(out: &str) -> Option<String> {
    parse_version_output("deno", out)
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    detect_simple(
        host,
        env,
        &SimpleProbe {
            tc: ToolchainId::Deno,
            bin: "deno",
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
    fn parses_the_second_word_of_the_first_line() {
        let out = "deno 2.5.1 (stable, release, x86_64-pc-windows-msvc)\r\nv8 14.0.0\r\ntypescript 5.9.2\r\n";
        assert_eq!(parse_version(out).as_deref(), Some("2.5.1"));
        assert_eq!(parse_version("deno 1.46.3").as_deref(), Some("1.46.3"));
        assert_eq!(parse_version("deno"), None);
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn detects_a_scoop_install() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Users\me\scoop\shims")
            .file(r"C:\Users\me\scoop\shims\deno.exe", 1)
            .out(
                r"C:\Users\me\scoop\shims\deno.exe",
                &["--version"],
                "deno 2.5.1 (stable)\r\n",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        assert_eq!(d.installed[0].version, "2.5.1");
        assert_eq!(d.installed[0].source, InstallSource::Scoop);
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
