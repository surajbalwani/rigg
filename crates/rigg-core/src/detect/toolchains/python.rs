//! Python: the `py` launcher list (`py -0p`) plus real `python.exe` entries on PATH.
//! The Microsoft Store alias (a 0-byte `python.exe` in `WindowsApps`) is never an install.

use std::path::{Path, PathBuf};

use super::common::{Detection, Env, make_install, par_map, same_path};
use super::host::{Host, which_all};
use super::sources::classify_install;
use super::types::{
    InstallKind, InstallSource, InstalledVersion, Issue, Management, Severity, ToolchainId,
};
use super::version::first_dotted_number;
use crate::detect::source::norm;

/// One line of `py -0p`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherEntry {
    /// `3.12`, `Astral/CPython3.14.7`, `3.13-32`
    pub tag: String,
    /// Marked with `*`: what `py` runs without a version.
    pub default: bool,
    pub path: String,
    /// The version spelled in the tag (may be `major.minor` only).
    pub version: Option<String>,
}

/// Parse `py -0p`: ` -V:3.12 *        C:\...\python.exe`, also the older ` -3.12-64 C:\...` form.
pub fn parse_launcher_list(out: &str) -> Vec<LauncherEntry> {
    let mut v = Vec::new();
    for raw in out.lines() {
        let Some(rest) = raw.trim().strip_prefix('-') else {
            continue;
        };
        let rest = rest.strip_prefix("V:").unwrap_or(rest);
        let mut it = rest.splitn(2, char::is_whitespace);
        let tag = it.next().unwrap_or("").trim();
        let mut rest = it.next().unwrap_or("").trim();
        if tag.is_empty() {
            continue;
        }
        let default = rest.starts_with('*');
        if default {
            rest = rest[1..].trim();
        }
        if rest.is_empty() {
            continue;
        }
        v.push(LauncherEntry {
            tag: tag.to_string(),
            default,
            path: rest.to_string(),
            version: first_dotted_number(tag),
        });
    }
    v
}

/// Version from `python --version` (`Python 3.12.10`).
pub fn parse_version(out: &str) -> Option<String> {
    let line = out.lines().map(str::trim).find(|l| !l.is_empty())?;
    let v = line.strip_prefix("Python ")?.split_whitespace().next()?;
    v.starts_with(|c: char| c.is_ascii_digit())
        .then(|| v.to_string())
}

/// True for the Microsoft Store launcher stub: `...\WindowsApps\python.exe` of size 0.
pub fn is_store_alias(path: &Path, len: Option<u64>) -> bool {
    let p = norm(&path.to_string_lossy());
    p.contains("\\windowsapps\\") && len == Some(0)
}

struct Cand {
    path: PathBuf,
    /// From `py -0p`: tag version, default marker.
    launcher: Option<LauncherEntry>,
    on_path: bool,
}

pub fn detect(host: &dyn Host, env: &Env) -> Detection {
    let py = which_all(host, "py").into_iter().next();
    let launcher: Vec<LauncherEntry> = py
        .as_deref()
        .and_then(|p| host.run(p, &["-0p"]))
        .map(|c| parse_launcher_list(c.text()))
        .unwrap_or_default();

    let mut alias_seen = false;
    let mut cands: Vec<Cand> = Vec::new();
    let mut add = |path: PathBuf, launcher: Option<LauncherEntry>, on_path: bool| {
        if let Some(c) = cands
            .iter_mut()
            .find(|c| same_path(&c.path.to_string_lossy(), &path.to_string_lossy()))
        {
            c.on_path |= on_path;
            if c.launcher.is_none() {
                c.launcher = launcher;
            }
        } else {
            cands.push(Cand {
                path,
                launcher,
                on_path,
            });
        }
    };
    let path_hits = which_all(host, "python");
    let first_real_path_hit = path_hits
        .iter()
        .find(|p| !is_store_alias(p, host.file_len(p)))
        .cloned();
    for p in &path_hits {
        if is_store_alias(p, host.file_len(p)) {
            alias_seen = true;
            continue;
        }
        add(p.clone(), None, true);
    }
    for e in &launcher {
        let on_path = first_real_path_hit
            .as_deref()
            .is_some_and(|f| same_path(&f.to_string_lossy(), &e.path));
        add(PathBuf::from(&e.path), Some(e.clone()), on_path);
    }

    let answers = par_map(&cands, |c| {
        host.run(&c.path, &["--version"])
            .and_then(|o| parse_version(o.text()))
    });

    let sctx = env.source_ctx();
    let mut installed: Vec<InstalledVersion> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    for (c, ans) in cands.iter().zip(answers) {
        let version = ans
            .flatten()
            .or_else(|| c.launcher.as_ref().and_then(|l| l.version.clone()));
        let Some(version) = version else {
            failed.push(c.path.to_string_lossy().into_owned());
            continue;
        };
        let path = c.path.to_string_lossy();
        let mut source = classify_install(ToolchainId::Python, &path, &sctx);
        if source == InstallSource::Other && c.launcher.is_some() {
            source = InstallSource::PyLauncher;
        }
        installed.push(make_install(
            InstallKind::Interpreter,
            &version,
            &c.path,
            source,
        ));
    }

    // Active: what `python` resolves to on PATH, else the launcher's default (`*`).
    let active_path = first_real_path_hit
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| installed.iter().any(|i| same_path(&i.path, p)))
        .or_else(|| {
            launcher
                .iter()
                .find(|e| e.default)
                .map(|e| e.path.clone())
                .filter(|p| installed.iter().any(|i| same_path(&i.path, p)))
        });

    let mut issues = Vec::new();
    if alias_seen && installed.is_empty() {
        issues.push(store_alias_issue());
    }
    if installed.is_empty() {
        let mut d = match (failed.first(), py.is_some() || !path_hits.is_empty()) {
            (Some(f), true) => Detection::failed(format!(
                "python was found at {f} but `--version` failed or timed out"
            )),
            _ => Detection::absent(),
        };
        d.issues = issues;
        return d;
    }
    Detection {
        management: Management::Detected,
        manager: None,
        installed,
        active_path,
        default_path: None,
        failure: None,
        issues,
    }
}

fn store_alias_issue() -> Issue {
    Issue {
        id: "python.store-alias".into(),
        severity: Severity::Warn,
        toolchain: ToolchainId::Python,
        title: "`python` is the Microsoft Store shortcut, not a real Python".into(),
        detail: "The WindowsApps python.exe is an empty launcher that opens the Store. No Python \
                 is installed."
            .into(),
        fix: Some("Install Python, then turn off the Store alias in Settings > Apps > Advanced app settings > App execution aliases".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::*;
    use proptest::prelude::*;

    const PY0P: &str = include_str!("../fixtures/dev-pc-2026-11-21/py-0p.txt");
    const PY312: &str = include_str!("../fixtures/dev-pc-2026-11-21/python312-version.txt");
    const PY312_EXE: &str = r"C:\Users\dev\AppData\Local\Programs\Python\Python312\python.exe";
    const UV_EXE: &str =
        r"C:\Users\dev\AppData\Roaming\uv\python\cpython-3.14.7-windows-x86_64-none\python.exe";

    #[test]
    fn parses_the_real_launcher_list() {
        let v = parse_launcher_list(PY0P);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].tag, "3.12");
        assert!(v[0].default);
        assert_eq!(v[0].path, PY312_EXE);
        assert_eq!(v[0].version.as_deref(), Some("3.12"));
        assert_eq!(v[1].tag, "Astral/CPython3.14.7");
        assert!(!v[1].default);
        assert_eq!(v[1].path, UV_EXE);
        assert_eq!(v[1].version.as_deref(), Some("3.14.7"));
    }

    #[test]
    fn parses_old_and_odd_launcher_forms() {
        let out = " -3.13-32 *   C:\\Py\\Python313-32\\python.exe\r\n\
                    -V:PythonCore/3.11   C:\\Program Files\\Python311\\python.exe\r\n\
                    -V:3.9 *\r\n\
                    -V:\r\n\
                    garbage line\r\n\
                    No installed Pythons found!\r\n";
        let v = parse_launcher_list(out);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].tag, "3.13-32");
        assert_eq!(v[0].version.as_deref(), Some("3.13"));
        assert!(v[0].default);
        assert_eq!(v[1].path, r"C:\Program Files\Python311\python.exe");
        assert!(parse_launcher_list("").is_empty());
    }

    #[test]
    fn parses_python_version_output() {
        assert_eq!(parse_version(PY312).as_deref(), Some("3.12.10"));
        assert_eq!(
            parse_version("Python 3.14.0rc1").as_deref(),
            Some("3.14.0rc1")
        );
        assert_eq!(
            parse_version("\r\nPython 2.7.18\r\n").as_deref(),
            Some("2.7.18")
        );
        assert_eq!(parse_version("Python"), None);
        assert_eq!(parse_version("Python x"), None);
        assert_eq!(parse_version("python 3.12"), None);
        assert_eq!(parse_version(""), None);
        assert_eq!(
            parse_version(
                "Python was not found; run without arguments to install from the Microsoft Store"
            ),
            None
        );
    }

    #[test]
    fn store_alias_is_a_zero_byte_windowsapps_exe() {
        let alias = Path::new(r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\python.exe");
        assert!(is_store_alias(alias, Some(0)));
        assert!(
            !is_store_alias(alias, Some(100)),
            "a non-empty file is real"
        );
        assert!(!is_store_alias(alias, None));
        assert!(!is_store_alias(Path::new(r"C:\tools\python.exe"), Some(0)));
    }

    fn this_pc() -> FakeHost {
        FakeHost::new()
            .with_env(
                "PATH",
                r"C:\Users\dev\AppData\Local\Programs\Python\Python312;C:\Windows",
            )
            .file(r"C:\Windows\py.exe", 1)
            .file(PY312_EXE, 1)
            .file(UV_EXE, 1)
            .out(r"C:\Windows\py.exe", &["-0p"], PY0P)
            .out(PY312_EXE, &["--version"], PY312)
            .out(UV_EXE, &["--version"], "Python 3.14.7\r\n")
    }

    #[test]
    fn this_pc_has_python_org_and_uv() {
        let h = this_pc();
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Detected);
        assert_eq!(
            d.installed.len(),
            2,
            "PATH python and the launcher entry merge"
        );
        let by = |v: &str| d.installed.iter().find(|i| i.version == v).unwrap();
        assert_eq!(by("3.12.10").source, InstallSource::PythonOrg);
        assert_eq!(by("3.14.7").source, InstallSource::Uv);
        assert_eq!(by("3.12.10").kind, InstallKind::Interpreter);
        assert_eq!(d.active_path.as_deref(), Some(PY312_EXE));
        assert!(d.issues.is_empty());
    }

    #[test]
    fn launcher_default_is_active_when_python_is_not_on_path() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Windows")
            .file(r"C:\Windows\py.exe", 1)
            .out(r"C:\Windows\py.exe", &["-0p"], PY0P)
            .out(PY312_EXE, &["--version"], PY312);
        let d = detect(&h, &Env::load(&h));
        // The uv python does not answer `--version`, so the tag version is used.
        assert_eq!(d.installed.len(), 2);
        assert_eq!(
            d.installed
                .iter()
                .find(|i| i.path == UV_EXE)
                .unwrap()
                .version,
            "3.14.7"
        );
        assert_eq!(d.active_path.as_deref(), Some(PY312_EXE));
    }

    #[test]
    fn unknown_launcher_paths_are_py_launcher_sourced() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Windows")
            .file(r"C:\Windows\py.exe", 1)
            .out(
                r"C:\Windows\py.exe",
                &["-0p"],
                " -V:3.10 * D:\\weird\\python.exe\r\n",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed[0].source, InstallSource::PyLauncher);
        assert_eq!(d.installed[0].version, "3.10");
    }

    #[test]
    fn the_store_alias_alone_is_absent_with_an_issue() {
        let alias = r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\python.exe";
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Users\me\AppData\Local\Microsoft\WindowsApps")
            .file(alias, 0);
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.installed.is_empty());
        assert!(d.failure.is_none(), "the alias is ignored, not probed");
        assert_eq!(d.issues.len(), 1);
        assert_eq!(d.issues[0].id, "python.store-alias");
        assert!(h.called().is_empty(), "the alias must never be executed");
    }

    #[test]
    fn the_store_alias_next_to_a_real_python_raises_nothing() {
        let alias = r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\python.exe";
        let h = FakeHost::new()
            .with_env(
                "PATH",
                r"C:\Users\me\AppData\Local\Microsoft\WindowsApps;C:\Py",
            )
            .file(alias, 0)
            .file(r"C:\Py\python.exe", 1)
            .out(r"C:\Py\python.exe", &["--version"], "Python 3.13.1");
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.installed.len(), 1);
        assert!(d.issues.is_empty());
        assert_eq!(d.active_path.as_deref(), Some(r"C:\Py\python.exe"));
    }

    #[test]
    fn a_path_python_that_will_not_answer_is_a_failure() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Py")
            .file(r"C:\Py\python.exe", 1);
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.unwrap().contains("--version"));
        assert_eq!(
            detect(&FakeHost::new(), &Env::default()).management,
            Management::Absent
        );
    }

    #[test]
    fn an_empty_launcher_list_is_absent() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\Windows")
            .file(r"C:\Windows\py.exe", 1)
            .out(
                r"C:\Windows\py.exe",
                &["-0p"],
                "No installed Pythons found!\r\n",
            );
        let d = detect(&h, &Env::load(&h));
        assert_eq!(d.management, Management::Absent);
        assert!(d.failure.is_none());
    }

    proptest! {
        #[test]
        fn parsers_never_panic(s in "\\PC{0,200}") {
            let _ = parse_launcher_list(&s);
            let _ = parse_version(&s);
        }

        #[test]
        fn launcher_entries_always_have_a_tag_and_path(s in "[ -~\r\n]{0,200}") {
            for e in parse_launcher_list(&s) {
                prop_assert!(!e.tag.is_empty() && !e.path.is_empty());
            }
        }
    }
}
