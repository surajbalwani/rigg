//! Java: `java.exe` on PATH, `JAVA_HOME` and the usual JDK install directories.
//!
//! `java -version` prints to **stderr**, which the host captures separately.

use std::path::{Path, PathBuf};

use super::common::{Candidate, Detection, Env, SimpleProbe, detect_simple, is_under};
use super::host::Host;
use super::types::{InstallKind, ToolchainId};

/// Version from `java -version` output: `21.0.5` for `openjdk version "21.0.5" 2024-10-15`,
/// `1.8.0_421` for `java version "1.8.0_421"` (kept as printed).
pub fn parse_version(out: &str) -> Option<String> {
    for line in out.lines() {
        let Some(i) = line.find(" version \"") else {
            continue;
        };
        let rest = &line[i + " version \"".len()..];
        let v = rest.split('"').next()?.trim();
        if v.starts_with(|c: char| c.is_ascii_digit()) {
            return Some(v.to_string());
        }
    }
    None
}

fn is_oracle_stub(p: &Path) -> bool {
    is_under(
        p,
        Path::new(r"C:\Program Files\Common Files\Oracle\Java\javapath"),
    ) || is_under(
        p,
        Path::new(r"C:\Program Files (x86)\Common Files\Oracle\Java\javapath"),
    ) || crate::detect::source::norm(&p.to_string_lossy()).contains("\\oracle\\java\\javapath")
}

/// Directories whose children are JDK homes.
fn jdk_parents(env: &Env) -> Vec<(PathBuf, Option<&'static str>)> {
    let mut v = Vec::new();
    let mut pfs = vec![env.program_files_dir()];
    if let Some(x86) = &env.program_files_x86 {
        pfs.push(PathBuf::from(x86));
    }
    for pf in pfs {
        for name in [
            "Eclipse Adoptium",
            "Java",
            "Zulu",
            "Amazon Corretto",
            "BellSoft",
        ] {
            v.push((pf.join(name), None));
        }
        v.push((pf.join("Microsoft"), Some("jdk-")));
    }
    if let Some(l) = &env.local_app_data {
        for name in ["Java", "Eclipse Adoptium"] {
            v.push((Path::new(l).join("Programs").join(name), None));
        }
    }
    if let Some(u) = &env.userprofile {
        v.push((Path::new(u).join(".jdks"), None));
    }
    v
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    let path_hits = super::host::which_all(host, "java");
    let mut extra = Vec::new();
    if let Some(home) = &env.java_home {
        let exe = Path::new(home).join("bin").join("java.exe");
        if host.is_file(&exe) {
            extra.push(Candidate {
                path: exe,
                stub: false,
                eligible: path_hits.is_empty(),
            });
        }
    }
    for (parent, prefix) in jdk_parents(env) {
        for dir in host.list_dirs(&parent) {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if prefix.is_some_and(|p| !name.to_lowercase().starts_with(p)) {
                continue;
            }
            let exe = dir.join("bin").join("java.exe");
            if host.is_file(&exe) {
                extra.push(Candidate {
                    path: exe,
                    stub: false,
                    eligible: false,
                });
            }
        }
    }
    let kind = |p: &Path| {
        if p.parent()
            .is_some_and(|d| host.is_file(&d.join("javac.exe")))
        {
            InstallKind::Sdk
        } else {
            InstallKind::Runtime
        }
    };
    let probe = SimpleProbe {
        tc: ToolchainId::Java,
        bin: "java",
        args: &["-version"],
        parse: &parse_version,
        kind: &kind,
        is_stub: &is_oracle_stub,
    };
    detect_simple(host, env, &probe, extra)
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::super::types::{InstallSource, Management};
    use super::*;
    use proptest::prelude::*;

    const OPENJDK21: &str = "openjdk version \"21.0.5\" 2024-10-15 LTS\r\nOpenJDK Runtime Environment Temurin-21.0.5+11 (build 21.0.5+11-LTS)\r\nOpenJDK 64-Bit Server VM Temurin-21.0.5+11 (build 21.0.5+11-LTS, mixed mode, sharing)\r\n";
    const JAVA8: &str = "java version \"1.8.0_421\"\r\nJava(TM) SE Runtime Environment (build 1.8.0_421-b09)\r\nJava HotSpot(TM) 64-Bit Server VM (build 25.421-b09, mixed mode)\r\n";

    #[test]
    fn parses_openjdk_and_java_8_formats() {
        assert_eq!(parse_version(OPENJDK21).as_deref(), Some("21.0.5"));
        assert_eq!(parse_version(JAVA8).as_deref(), Some("1.8.0_421"));
        assert_eq!(
            parse_version("openjdk version \"1.8.0_432\" 2024-10-15\n").as_deref(),
            Some("1.8.0_432")
        );
        assert_eq!(
            parse_version("openjdk version \"17.0.13\" 2024-10-15 LTS").as_deref(),
            Some("17.0.13")
        );
    }

    #[test]
    fn skips_noise_lines_and_bad_output() {
        let noisy = "Picked up JAVA_TOOL_OPTIONS: -Xmx1g\r\nopenjdk version \"22\" 2024-03-19\r\n";
        assert_eq!(parse_version(noisy).as_deref(), Some("22"));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("'java' is not recognized"), None);
        assert_eq!(parse_version("openjdk version \"\""), None);
        assert_eq!(parse_version("openjdk version \"abc\""), None);
        assert_eq!(parse_version("openjdk version \"21"), Some("21".into()));
    }

    #[test]
    fn finds_jdks_in_common_dirs_and_marks_sdk_vs_runtime() {
        let h = FakeHost::new()
            .with_env(
                "PATH",
                r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot\bin",
            )
            .with_env("ProgramFiles", r"C:\Program Files")
            .dir(
                r"C:\Program Files\Eclipse Adoptium",
                &["jdk-21.0.5.11-hotspot"],
            )
            .dir(
                r"C:\Program Files\Microsoft",
                &["jdk-17.0.13.11-hotspot", "dotnet"],
            )
            .dir(r"C:\Program Files\Java", &["jre-1.8"])
            .file(
                r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot\bin\java.exe",
                1,
            )
            .file(
                r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot\bin\javac.exe",
                1,
            )
            .file(
                r"C:\Program Files\Microsoft\jdk-17.0.13.11-hotspot\bin\java.exe",
                1,
            )
            .file(r"C:\Program Files\Microsoft\dotnet\bin\java.exe", 1) // not a jdk-* dir
            .file(r"C:\Program Files\Java\jre-1.8\bin\java.exe", 1)
            .err(
                r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot\bin\java.exe",
                &["-version"],
                OPENJDK21,
            )
            .err(
                r"C:\Program Files\Microsoft\jdk-17.0.13.11-hotspot\bin\java.exe",
                &["-version"],
                "openjdk version \"17.0.13\" 2024-10-15 LTS",
            )
            .err(
                r"C:\Program Files\Java\jre-1.8\bin\java.exe",
                &["-version"],
                JAVA8,
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        assert_eq!(d.installed.len(), 3, "{:?}", d.installed);
        let by = |v: &str| d.installed.iter().find(|i| i.version == v).unwrap();
        assert_eq!(by("21.0.5").kind, InstallKind::Sdk);
        assert_eq!(by("17.0.13").kind, InstallKind::Runtime);
        assert_eq!(by("1.8.0_421").source, InstallSource::Other);
        assert_eq!(
            d.active_path.as_deref(),
            Some(r"C:\Program Files\Eclipse Adoptium\jdk-21.0.5.11-hotspot\bin\java.exe")
        );
    }

    #[test]
    fn java_home_is_active_only_when_nothing_is_on_path() {
        let home = r"C:\Users\me\AppData\Local\Programs\Java\jdk-17";
        let exe = format!(r"{home}\bin\java.exe");
        let h = FakeHost::new()
            .with_env("JAVA_HOME", home)
            .file(&exe, 1)
            .err(&exe, &["-version"], "openjdk version \"17.0.1\" 2021-10-19");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.active_path.as_deref(), Some(exe.as_str()));

        let other = r"C:\other\java.exe";
        let h = FakeHost::new()
            .with_env("JAVA_HOME", home)
            .with_env("PATH", r"C:\other")
            .file(&exe, 1)
            .file(other, 1)
            .err(&exe, &["-version"], "openjdk version \"17.0.1\" 2021-10-19")
            .err(
                other,
                &["-version"],
                "openjdk version \"11.0.2\" 2019-01-15",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 2);
        assert_eq!(d.active_path.as_deref(), Some(other));
    }

    #[test]
    fn the_oracle_javapath_stub_is_not_listed_twice() {
        let stub = r"C:\Program Files\Common Files\Oracle\Java\javapath\java.exe";
        let real = r"C:\Program Files\Java\jdk-21\bin\java.exe";
        let h = FakeHost::new()
            .with_env(
                "PATH",
                r"C:\Program Files\Common Files\Oracle\Java\javapath",
            )
            .dir(r"C:\Program Files\Java", &["jdk-21"])
            .file(stub, 1)
            .file(real, 1)
            .err(stub, &["-version"], "java version \"21.0.1\"")
            .err(real, &["-version"], "java version \"21.0.1\"");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 1);
        assert_eq!(d.active_path.as_deref(), Some(real));
    }

    #[test]
    fn absent_and_failed() {
        let d = detect(&FakeHost::new(), &Env::default());
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.is_none());
        let h = FakeHost::new()
            .with_env("PATH", r"C:\j")
            .file(r"C:\j\java.exe", 1);
        let d = detect(&h, &Env::load(&h));
        assert!(d.failure.unwrap().contains("java -version"));
    }

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,120}") {
            let _ = parse_version(&s);
        }
    }
}
