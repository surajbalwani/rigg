//! Pieces shared by the detectors: environment, candidate probing, parallel helpers.

use std::path::{Path, PathBuf};

use super::host::Host;
use super::sources::{SourceCtx, classify_install};
use super::types::{
    InstallKind, InstallSource, InstalledVersion, Issue, Management, Phase, Severity, ToolchainId,
};
use crate::detect::source::norm;

/// Well-known locations and variables, read once through the host.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub rigg_home: Option<String>,
    pub nvm_home: Option<String>,
    pub nvm_symlink: Option<String>,
    pub userprofile: Option<String>,
    pub program_files: Option<String>,
    pub program_files_x86: Option<String>,
    pub local_app_data: Option<String>,
    pub java_home: Option<String>,
    pub goroot: Option<String>,
}

impl Env {
    pub fn load(host: &dyn Host) -> Env {
        let local_app_data = host.env("LOCALAPPDATA");
        let rigg_home = host.env("RIGG_HOME").or_else(|| {
            local_app_data
                .as_ref()
                .map(|d| Path::new(d).join("rigg").to_string_lossy().into_owned())
        });
        Env {
            rigg_home,
            nvm_home: host.env("NVM_HOME"),
            nvm_symlink: host.env("NVM_SYMLINK"),
            userprofile: host.env("USERPROFILE"),
            program_files: host.env("ProgramFiles"),
            program_files_x86: host.env("ProgramFiles(x86)"),
            local_app_data,
            java_home: host.env("JAVA_HOME"),
            goroot: host.env("GOROOT"),
        }
    }

    pub fn source_ctx(&self) -> SourceCtx<'_> {
        SourceCtx {
            rigg_home: self.rigg_home.as_deref(),
            nvm_home: self.nvm_home.as_deref(),
            nvm_symlink: self.nvm_symlink.as_deref(),
        }
    }

    pub fn rigg_path(&self, rel: &str) -> Option<PathBuf> {
        self.rigg_home.as_deref().map(|h| Path::new(h).join(rel))
    }

    /// `%ProgramFiles%` or its usual default.
    pub fn program_files_dir(&self) -> PathBuf {
        PathBuf::from(self.program_files.as_deref().unwrap_or(r"C:\Program Files"))
    }
}

/// What one detector found, before lifecycle data and issues are applied.
#[derive(Debug, Clone)]
pub struct Detection {
    pub management: Management,
    pub manager: Option<String>,
    pub installed: Vec<InstalledVersion>,
    /// Path of the install that runs in the scan directory (compared case-insensitively).
    pub active_path: Option<String>,
    /// Install that runs with no project pin, when that differs from `active_path` (rustup
    /// directory overrides). `None` means "same as active".
    pub default_path: Option<String>,
    /// Set when the tool was found but could not be queried.
    pub failure: Option<String>,
    pub issues: Vec<Issue>,
}

impl Detection {
    pub fn absent() -> Detection {
        Detection {
            management: Management::Absent,
            manager: None,
            installed: Vec::new(),
            active_path: None,
            default_path: None,
            failure: None,
            issues: Vec::new(),
        }
    }

    pub fn failed(msg: String) -> Detection {
        Detection {
            failure: Some(msg),
            ..Detection::absent()
        }
    }
}

pub fn make_install(
    kind: InstallKind,
    version: &str,
    path: &Path,
    source: InstallSource,
) -> InstalledVersion {
    InstalledVersion {
        version: version.to_string(),
        kind,
        path: path.to_string_lossy().into_owned(),
        source,
        is_default: false,
        phase: Phase::Unknown,
        eol_date: None,
        size_bytes: None,
    }
}

pub fn info_issue(tc: ToolchainId, id: &str, title: String, detail: String) -> Issue {
    Issue {
        id: id.to_string(),
        severity: Severity::Info,
        toolchain: tc,
        title,
        detail,
        fix: None,
    }
}

/// True when `path` is `dir` or lies under it.
pub fn is_under(path: &Path, dir: &Path) -> bool {
    let p = norm(&path.to_string_lossy());
    let d = norm(&dir.to_string_lossy());
    let d = d.trim_end_matches('\\');
    !d.is_empty() && p.starts_with(d) && p[d.len()..].starts_with('\\')
}

pub fn same_path(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

/// Run `f` over every item on its own thread. A panicking worker yields `None`.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<Option<R>> {
    let f = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = items.iter().map(|i| s.spawn(move || f(i))).collect();
        handles.into_iter().map(|h| h.join().ok()).collect()
    })
}

/// One executable that may be an install of the toolchain.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: PathBuf,
    /// A launcher that forwards to a real install (rigg shim, Oracle `javapath`): never listed
    /// when a real install with the same version exists.
    pub stub: bool,
    /// May be the active one (on PATH or named by `JAVA_HOME`).
    pub eligible: bool,
}

pub struct Gathered {
    pub installed: Vec<InstalledVersion>,
    pub active: Option<String>,
    /// Candidates that exist but could not be queried.
    pub failed: Vec<String>,
}

/// Query every candidate with `args`, turn the answers into installs and pick the active one
/// (the first eligible candidate that answered, resolved through stubs).
#[allow(clippy::too_many_arguments)]
pub fn gather(
    host: &dyn Host,
    env: &Env,
    tc: ToolchainId,
    kind: &(dyn Fn(&Path) -> InstallKind + Sync),
    base: Vec<InstalledVersion>,
    cands: Vec<Candidate>,
    args: &[&str],
    parse: &(dyn Fn(&str) -> Option<String> + Sync),
) -> Gathered {
    let mut seen = std::collections::HashSet::new();
    let cands: Vec<Candidate> = cands
        .into_iter()
        .filter(|c| seen.insert(norm(&c.path.to_string_lossy())))
        .collect();
    let answers = par_map(&cands, |c| {
        host.run(&c.path, args).and_then(|o| parse(o.text()))
    });

    let sctx = env.source_ctx();
    let mut installed = base;
    let mut failed = Vec::new();
    let mut stubs: Vec<(usize, String)> = Vec::new();
    let mut winner: Option<(usize, String)> = None;
    for (i, (c, ans)) in cands.iter().zip(answers).enumerate() {
        let Some(version) = ans.flatten() else {
            failed.push(c.path.to_string_lossy().into_owned());
            continue;
        };
        if winner.is_none() && c.eligible {
            winner = Some((i, version.clone()));
        }
        if c.stub {
            stubs.push((i, version));
            continue;
        }
        let path = c.path.to_string_lossy().into_owned();
        if installed.iter().any(|v| same_path(&v.path, &path)) {
            continue;
        }
        let source = classify_install(tc, &path, &sctx);
        installed.push(make_install(kind(&c.path), &version, &c.path, source));
    }
    for (i, version) in &stubs {
        if !installed.iter().any(|v| v.version == *version) {
            let c = &cands[*i];
            let source = classify_install(tc, &c.path.to_string_lossy(), &sctx);
            installed.push(make_install(kind(&c.path), version, &c.path, source));
        }
    }

    let active = winner.and_then(|(i, version)| {
        let c = &cands[i];
        if c.stub {
            installed
                .iter()
                .find(|v| v.version == version && !same_path(&v.path, &c.path.to_string_lossy()))
                .or_else(|| installed.iter().find(|v| v.version == version))
                .map(|v| v.path.clone())
        } else {
            Some(c.path.to_string_lossy().into_owned())
        }
    });
    Gathered {
        installed,
        active,
        failed,
    }
}

/// How a simple PATH-based toolchain (go, bun, deno, java) is probed.
pub struct SimpleProbe<'a> {
    pub tc: ToolchainId,
    /// Executable name looked up on PATH (`go`, `java`).
    pub bin: &'a str,
    pub args: &'a [&'a str],
    pub parse: &'a (dyn Fn(&str) -> Option<String> + Sync),
    pub kind: &'a (dyn Fn(&Path) -> InstallKind + Sync),
    /// Launchers that forward to a real install (see [`Candidate::stub`]).
    pub is_stub: &'a (dyn Fn(&Path) -> bool + Sync),
}

/// PATH hits plus `extra` candidates, queried with `probe.args`; the result is `detected`
/// when anything answered, a failure when something exists but nothing answered, else absent.
pub fn detect_simple(
    host: &dyn Host,
    env: &Env,
    probe: &SimpleProbe,
    extra: Vec<Candidate>,
) -> Detection {
    let hits = super::host::which_all(host, probe.bin);
    let mut cands: Vec<Candidate> = hits
        .into_iter()
        .map(|path| Candidate {
            stub: (probe.is_stub)(&path),
            path,
            eligible: true,
        })
        .collect();
    cands.extend(extra);
    let g = gather(
        host,
        env,
        probe.tc,
        probe.kind,
        Vec::new(),
        cands,
        probe.args,
        probe.parse,
    );
    if g.installed.is_empty() {
        return if !g.failed.is_empty() {
            Detection::failed(format!(
                "{} was found at {} but `{} {}` failed or timed out",
                probe.bin,
                g.failed[0],
                probe.bin,
                probe.args.join(" ")
            ))
        } else {
            Detection::absent()
        };
    }
    Detection {
        management: Management::Detected,
        manager: None,
        installed: g.installed,
        active_path: g.active,
        default_path: None,
        failure: None,
        issues: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::*;
    use crate::detect::npm::parse_version_output;

    fn parse(s: &str) -> Option<String> {
        parse_version_output("x", s)
    }

    fn cand(p: &str, stub: bool, eligible: bool) -> Candidate {
        Candidate {
            path: PathBuf::from(p),
            stub,
            eligible,
        }
    }

    #[test]
    fn env_loads_from_the_host_with_rigg_home_fallback() {
        let h = FakeHost::new()
            .with_env("LOCALAPPDATA", r"C:\Users\me\AppData\Local")
            .with_env("ProgramFiles", r"D:\PF")
            .with_env("JAVA_HOME", r"C:\jdk");
        let e = Env::load(&h);
        assert_eq!(
            e.rigg_home.as_deref(),
            Some(r"C:\Users\me\AppData\Local\rigg")
        );
        assert_eq!(e.program_files_dir(), PathBuf::from(r"D:\PF"));
        assert_eq!(e.java_home.as_deref(), Some(r"C:\jdk"));
        assert_eq!(
            e.rigg_path("shims"),
            Some(PathBuf::from(r"C:\Users\me\AppData\Local\rigg").join("shims"))
        );
        let h = FakeHost::new().with_env("RIGG_HOME", r"E:\r");
        assert_eq!(Env::load(&h).rigg_home.as_deref(), Some(r"E:\r"));
        let none = Env::load(&FakeHost::new());
        assert!(none.rigg_home.is_none() && none.rigg_path("x").is_none());
        assert_eq!(none.program_files_dir(), PathBuf::from(r"C:\Program Files"));
        assert!(none.source_ctx().rigg_home.is_none());
    }

    #[test]
    fn is_under_matches_whole_components() {
        assert!(is_under(Path::new(r"C:\a\b\c.exe"), Path::new(r"c:\A\B")));
        assert!(!is_under(Path::new(r"C:\a\bc\c.exe"), Path::new(r"C:\a\b")));
        assert!(!is_under(Path::new(r"C:\a"), Path::new("")));
    }

    #[test]
    fn par_map_keeps_order() {
        let r = par_map(&[1, 2, 3], |n| n * 2);
        assert_eq!(r, vec![Some(2), Some(4), Some(6)]);
        let r = par_map(&[1, 2], |n| {
            if *n == 2 {
                panic!("boom")
            }
            *n
        });
        assert_eq!(r, vec![Some(1), None]);
    }

    #[test]
    fn gather_lists_answers_and_reports_failures() {
        let h = FakeHost::new()
            .out(r"C:\a\x.exe", &["--version"], "1.2.3\n")
            .out(r"C:\b\x.exe", &["--version"], "1.0.0\n");
        let g = gather(
            &h,
            &Env::default(),
            ToolchainId::Go,
            &|_| InstallKind::Sdk,
            vec![],
            vec![
                cand(r"C:\a\x.exe", false, true),
                cand(r"C:\b\x.exe", false, true),
                cand(r"C:\c\x.exe", false, true),
                cand(r"C:\A\X.EXE", false, true), // duplicate spelling
            ],
            &["--version"],
            &parse,
        );
        assert_eq!(g.installed.len(), 2);
        assert_eq!(g.active.as_deref(), Some(r"C:\a\x.exe"));
        assert_eq!(g.failed, vec![r"C:\c\x.exe".to_string()]);
        assert_eq!(h.called().len(), 3, "duplicates are probed once");
    }

    #[test]
    fn a_stub_resolves_to_the_real_install_and_is_not_listed() {
        let h = FakeHost::new()
            .out(r"C:\stub\java.exe", &["-v"], "21.0.5")
            .out(r"C:\jdk\bin\java.exe", &["-v"], "21.0.5");
        let g = gather(
            &h,
            &Env::default(),
            ToolchainId::Java,
            &|_| InstallKind::Sdk,
            vec![],
            vec![
                cand(r"C:\stub\java.exe", true, true),
                cand(r"C:\jdk\bin\java.exe", false, false),
            ],
            &["-v"],
            &parse,
        );
        assert_eq!(g.installed.len(), 1);
        assert_eq!(g.active.as_deref(), Some(r"C:\jdk\bin\java.exe"));
    }

    #[test]
    fn a_stub_without_a_real_twin_is_listed_and_active() {
        let h = FakeHost::new().out(r"C:\stub\java.exe", &["-v"], "17.0.1");
        let g = gather(
            &h,
            &Env::default(),
            ToolchainId::Java,
            &|_| InstallKind::Runtime,
            vec![],
            vec![cand(r"C:\stub\java.exe", true, true)],
            &["-v"],
            &parse,
        );
        assert_eq!(g.installed.len(), 1);
        assert_eq!(g.active.as_deref(), Some(r"C:\stub\java.exe"));
    }

    #[test]
    fn a_stub_resolves_against_base_installs() {
        let base = vec![make_install(
            InstallKind::Runtime,
            "24.1.0",
            Path::new(r"C:\rigg\versions\node\24.1.0\node.exe"),
            InstallSource::Rigg,
        )];
        let h = FakeHost::new().out(r"C:\rigg\shims\node.exe", &["-v"], "24.1.0");
        let g = gather(
            &h,
            &Env::default(),
            ToolchainId::Node,
            &|_| InstallKind::Runtime,
            base,
            vec![cand(r"C:\rigg\shims\node.exe", true, true)],
            &["-v"],
            &parse,
        );
        assert_eq!(g.installed.len(), 1);
        assert_eq!(
            g.active.as_deref(),
            Some(r"C:\rigg\versions\node\24.1.0\node.exe")
        );
    }

    #[test]
    fn a_non_eligible_candidate_is_never_active_and_base_paths_are_not_duplicated() {
        let base = vec![make_install(
            InstallKind::Sdk,
            "1.0.0",
            Path::new(r"C:\a\x.exe"),
            InstallSource::Other,
        )];
        let h = FakeHost::new().out(r"C:\a\x.exe", &["-v"], "1.0.0");
        let g = gather(
            &h,
            &Env::default(),
            ToolchainId::Go,
            &|_| InstallKind::Sdk,
            base,
            vec![cand(r"C:\a\x.exe", false, false)],
            &["-v"],
            &parse,
        );
        assert_eq!(g.installed.len(), 1);
        assert!(g.active.is_none());
    }

    fn probe<'a>(
        parse: &'a (dyn Fn(&str) -> Option<String> + Sync),
        kind: &'a (dyn Fn(&Path) -> InstallKind + Sync),
    ) -> SimpleProbe<'a> {
        SimpleProbe {
            tc: ToolchainId::Go,
            bin: "go",
            args: &["version"],
            parse,
            kind,
            is_stub: &|_| false,
        }
    }

    #[test]
    fn detect_simple_found_failed_and_absent() {
        let kind = |_: &Path| InstallKind::Sdk;
        let env = Env::default();
        let p = probe(&parse, &kind);

        let h = FakeHost::new()
            .with_env("PATH", r"C:\go\bin")
            .file(r"C:\go\bin\go.exe", 1)
            .out(r"C:\go\bin\go.exe", &["version"], "1.25.4");
        let d = detect_simple(&h, &env, &p, vec![]);
        assert_eq!(d.management, Management::Detected);
        assert_eq!(d.active_path.as_deref(), Some(r"C:\go\bin\go.exe"));

        // Found on PATH but the probe fails: a failure, not an install.
        let h = FakeHost::new()
            .with_env("PATH", r"C:\go\bin")
            .file(r"C:\go\bin\go.exe", 1);
        let d = detect_simple(&h, &env, &p, vec![]);
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.unwrap().contains("go version"));

        // Nothing at all: plain absent.
        let d = detect_simple(&FakeHost::new(), &env, &p, vec![]);
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.is_none());

        // Extra candidates that are not on PATH are listed but never active.
        let h = FakeHost::new().out(r"D:\goroot\bin\go.exe", &["version"], "1.24.0");
        let extra = vec![cand(r"D:\goroot\bin\go.exe", false, false)];
        let d = detect_simple(&h, &env, &p, extra);
        assert_eq!(d.installed.len(), 1);
        assert!(d.active_path.is_none());
    }

    #[test]
    fn detection_helpers() {
        assert_eq!(Detection::absent().management, Management::Absent);
        let f = Detection::failed("x".into());
        assert_eq!(f.failure.as_deref(), Some("x"));
        let i = info_issue(ToolchainId::Go, "go.x", "t".into(), "d".into());
        assert_eq!(i.severity, Severity::Info);
        assert!(i.fix.is_none());
        assert!(same_path(r"C:\A\b", "c:/a/B"));
    }
}
