//! Everything detectors need from the machine, behind one trait so tests never run real tools.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::super::path_lookup::{DEFAULT_PATHEXT, find_all};
use super::super::process;
use crate::movein::roots::NvmSettings;

/// Per-command timeout (contract: 5 s).
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// Output of one command (both streams; `java -version` prints to stderr).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cmd {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
}

impl Cmd {
    /// stdout when it has text, else stderr.
    pub fn text(&self) -> &str {
        if self.stdout.trim().is_empty() {
            &self.stderr
        } else {
            &self.stdout
        }
    }
}

pub trait Host: Sync {
    fn env(&self, key: &str) -> Option<String>;
    fn is_file(&self, p: &Path) -> bool;
    /// Size in bytes of a file (`None` when it does not exist).
    fn file_len(&self, p: &Path) -> Option<u64>;
    /// Immediate subdirectories, sorted by name. A missing directory gives an empty list.
    fn list_dirs(&self, p: &Path) -> Vec<PathBuf>;
    fn read_to_string(&self, p: &Path) -> Option<String>;
    /// Run a program with a timeout and no window. `None` on spawn failure or timeout.
    fn run(&self, program: &Path, args: &[&str]) -> Option<Cmd>;
    /// The current directory (the "scan directory").
    fn cwd(&self) -> PathBuf;
    /// What nvm-windows 2 recorded.
    fn nvm_settings(&self) -> NvmSettings {
        NvmSettings::default()
    }
}

/// All matches of `bin` on PATH (PATH order, deduplicated), see [`find_all`].
pub fn which_all(host: &dyn Host, bin: &str) -> Vec<PathBuf> {
    let path = host
        .env("PATH")
        .or_else(|| host.env("Path"))
        .unwrap_or_default();
    let pathext = host
        .env("PATHEXT")
        .unwrap_or_else(|| DEFAULT_PATHEXT.to_string());
    find_all(bin, &path, &pathext, &|p: &Path| host.is_file(p))
}

/// The real machine.
pub struct RealHost;

impl Host for RealHost {
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|v| !v.is_empty())
    }

    fn is_file(&self, p: &Path) -> bool {
        p.is_file()
    }

    fn file_len(&self, p: &Path) -> Option<u64> {
        std::fs::metadata(p).ok().map(|m| m.len())
    }

    fn list_dirs(&self, p: &Path) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(p) else {
            return Vec::new();
        };
        let mut out: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        out.sort();
        out
    }

    fn read_to_string(&self, p: &Path) -> Option<String> {
        std::fs::read_to_string(p).ok()
    }

    fn run(&self, program: &Path, args: &[&str]) -> Option<Cmd> {
        process::run_full(program, args, COMMAND_TIMEOUT).map(|o| Cmd {
            stdout: o.stdout,
            stderr: o.stderr,
            code: o.code,
        })
    }

    fn cwd(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_default()
    }

    fn nvm_settings(&self) -> NvmSettings {
        crate::platform::nvm_settings()
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    use crate::detect::source::norm;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// In-memory machine: files, directories, environment and canned command output.
    #[derive(Default)]
    pub struct FakeHost {
        pub env: HashMap<String, String>,
        pub files: HashMap<String, u64>,
        pub dirs: HashMap<String, Vec<String>>,
        pub texts: HashMap<String, String>,
        pub cmds: HashMap<String, Cmd>,
        pub cwd: String,
        pub nvm: NvmSettings,
        pub calls: Mutex<Vec<String>>,
    }

    fn key(program: &Path, args: &[&str]) -> String {
        let mut k = norm(&program.to_string_lossy());
        for a in args {
            k.push(' ');
            k.push_str(a);
        }
        k
    }

    impl FakeHost {
        pub fn new() -> FakeHost {
            FakeHost {
                cwd: r"C:\work".into(),
                ..Default::default()
            }
        }
        pub fn with_env(mut self, k: &str, v: &str) -> Self {
            self.env.insert(k.to_lowercase(), v.into());
            self
        }
        pub fn file(mut self, p: &str, len: u64) -> Self {
            self.files.insert(norm(p), len);
            self
        }
        pub fn dir(mut self, p: &str, children: &[&str]) -> Self {
            self.dirs
                .insert(norm(p), children.iter().map(|s| s.to_string()).collect());
            self
        }
        pub fn text(mut self, p: &str, body: &str) -> Self {
            self.texts.insert(norm(p), body.into());
            self
        }
        /// stdout of `program args...`
        pub fn out(mut self, program: &str, args: &[&str], stdout: &str) -> Self {
            self.cmds.insert(
                key(Path::new(program), args),
                Cmd {
                    stdout: stdout.into(),
                    stderr: String::new(),
                    code: Some(0),
                },
            );
            self
        }
        pub fn err(mut self, program: &str, args: &[&str], stderr: &str) -> Self {
            self.cmds.insert(
                key(Path::new(program), args),
                Cmd {
                    stdout: String::new(),
                    stderr: stderr.into(),
                    code: Some(0),
                },
            );
            self
        }
        pub fn called(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Host for FakeHost {
        fn nvm_settings(&self) -> NvmSettings {
            self.nvm.clone()
        }
        fn env(&self, key: &str) -> Option<String> {
            self.env.get(&key.to_lowercase()).cloned()
        }
        fn is_file(&self, p: &Path) -> bool {
            self.files.contains_key(&norm(&p.to_string_lossy()))
        }
        fn file_len(&self, p: &Path) -> Option<u64> {
            self.files.get(&norm(&p.to_string_lossy())).copied()
        }
        fn list_dirs(&self, p: &Path) -> Vec<PathBuf> {
            let k = norm(&p.to_string_lossy());
            let mut v: Vec<PathBuf> = self
                .dirs
                .get(&k)
                .map(|c| c.iter().map(|n| p.join(n)).collect())
                .unwrap_or_default();
            v.sort();
            v
        }
        fn read_to_string(&self, p: &Path) -> Option<String> {
            self.texts.get(&norm(&p.to_string_lossy())).cloned()
        }
        fn run(&self, program: &Path, args: &[&str]) -> Option<Cmd> {
            let k = key(program, args);
            self.calls.lock().unwrap().push(k.clone());
            self.cmds.get(&k).cloned()
        }
        fn cwd(&self) -> PathBuf {
            PathBuf::from(&self.cwd)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::FakeHost;
    use super::*;

    #[test]
    fn cmd_text_prefers_stdout_then_stderr() {
        let c = Cmd {
            stdout: "out".into(),
            stderr: "err".into(),
            code: Some(0),
        };
        assert_eq!(c.text(), "out");
        let c = Cmd {
            stdout: "  \r\n".into(),
            stderr: "err".into(),
            code: Some(0),
        };
        assert_eq!(c.text(), "err");
    }

    #[test]
    fn which_all_uses_path_and_pathext_from_the_host() {
        let h = FakeHost::new()
            .with_env("PATH", r"C:\a;C:\b")
            .file(r"C:\a\go.exe", 5)
            .file(r"C:\b\go.cmd", 5);
        let hits = which_all(&h, "go");
        assert_eq!(
            hits,
            vec![PathBuf::from(r"C:\a\go.exe"), PathBuf::from(r"C:\b\go.cmd")]
        );
        // No PATH at all: nothing found, no panic.
        assert!(which_all(&FakeHost::new(), "go").is_empty());
    }

    #[test]
    fn fake_host_records_calls_and_missing_commands_fail() {
        let h = FakeHost::new().out(r"C:\x\a.exe", &["-v"], "1");
        assert!(h.run(Path::new(r"C:\x\a.exe"), &["-v"]).is_some());
        assert!(h.run(Path::new(r"C:\x\a.exe"), &["-w"]).is_none());
        assert_eq!(h.called().len(), 2);
    }

    #[test]
    fn real_host_reads_the_filesystem() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("b")).unwrap();
        std::fs::create_dir(t.path().join("a")).unwrap();
        std::fs::write(t.path().join("f.txt"), "hello").unwrap();
        let h = RealHost;
        let dirs = h.list_dirs(t.path());
        assert_eq!(dirs, vec![t.path().join("a"), t.path().join("b")]);
        assert!(h.is_file(&t.path().join("f.txt")));
        assert!(!h.is_file(&t.path().join("a")));
        assert_eq!(h.file_len(&t.path().join("f.txt")), Some(5));
        assert_eq!(h.file_len(&t.path().join("nope")), None);
        assert_eq!(
            h.read_to_string(&t.path().join("f.txt")).as_deref(),
            Some("hello")
        );
        assert!(h.read_to_string(&t.path().join("nope")).is_none());
        assert!(h.list_dirs(&t.path().join("nope")).is_empty());
        assert!(h.run(&t.path().join("nope.exe"), &[]).is_none());
        assert!(!h.cwd().as_os_str().is_empty());
        let _ = h.env("PATH");
    }
}
