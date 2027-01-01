//! Spawning child processes with a timeout and no console window.

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct Output {
    pub stdout: String,
    /// Exit code (None if terminated by a signal).
    pub code: Option<i32>,
}

fn is_batch(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// Stdout and stderr of a finished child (see [`run_full`]).
pub struct FullOutput {
    pub stdout: String,
    pub stderr: String,
    /// Exit code (None if terminated by a signal).
    pub code: Option<i32>,
}

/// Inherited variables a child must not see. When rigg was started from an npm script (the
/// parent has `npm_lifecycle_event`), npm exported its settings as `npm_config_*`; those would
/// make our own npm calls report the script's project instead of the user's setup. Without that
/// signal nothing is removed, so a user's own `NPM_CONFIG_PREFIX` still applies.
pub(crate) fn npm_script_vars_to_remove(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<OsString> {
    let keys: Vec<OsString> = vars.into_iter().map(|(k, _)| k).collect();
    let lower = |k: &OsString| k.to_string_lossy().to_ascii_lowercase();
    if !keys.iter().any(|k| lower(k) == "npm_lifecycle_event") {
        return Vec::new();
    }
    keys.into_iter()
        .filter(|k| lower(k).starts_with("npm_config_"))
        .collect()
}

/// Remove npm-script settings (see [`npm_script_vars_to_remove`]) from `cmd`'s environment.
pub(crate) fn isolate_from_npm_script(
    cmd: &mut Command,
    parent_env: impl IntoIterator<Item = (OsString, OsString)>,
) {
    for k in npm_script_vars_to_remove(parent_env) {
        cmd.env_remove(k);
    }
}

fn build(program: &Path, args: &[&str], capture_stderr: bool) -> Command {
    build_with_env(program, args, capture_stderr, std::env::vars_os())
}

fn build_with_env(
    program: &Path,
    args: &[&str],
    capture_stderr: bool,
    parent_env: impl IntoIterator<Item = (OsString, OsString)>,
) -> Command {
    let mut cmd = if cfg!(windows) && is_batch(program) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(program);
        c
    } else {
        Command::new(program)
    };
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if capture_stderr {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    isolate_from_npm_script(&mut cmd, parent_env);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn drain<R: Read + Send + 'static>(mut r: R) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    rx
}

/// Spawn, wait up to `timeout` (killing the child after that) and return stdout, stderr and
/// the exit code. `stderr` is empty unless `capture_stderr`.
fn run_inner(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    capture_stderr: bool,
) -> Option<FullOutput> {
    let mut child = build(program, args, capture_stderr).spawn().ok()?;
    let out_rx = drain(child.stdout.take()?);
    let err_rx = child.stderr.take().map(drain);

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    };
    let grace = Duration::from_secs(2);
    let out = out_rx.recv_timeout(grace).ok()?;
    let err = match err_rx {
        Some(rx) => rx.recv_timeout(grace).ok()?,
        None => Vec::new(),
    };
    Some(FullOutput {
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
        code: status.code(),
    })
}

/// Run `program args`, capture stdout. Returns `None` on spawn failure or timeout
/// (the child is killed on timeout). A non-zero exit still returns the output.
pub fn run(program: &Path, args: &[&str], timeout: Duration) -> Option<Output> {
    run_inner(program, args, timeout, false).map(|o| Output {
        stdout: o.stdout,
        code: o.code,
    })
}

/// Like [`run`] but also captures stderr (needed for `java -version`).
pub fn run_full(program: &Path, args: &[&str], timeout: Duration) -> Option<FullOutput> {
    run_inner(program, args, timeout, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_batch_recognizes_cmd_and_bat_in_any_case() {
        for yes in ["a.cmd", "a.CMD", "a.Bat", r"C:\x y\npm.cmd", "dir.d/x.bat"] {
            assert!(is_batch(Path::new(yes)), "{yes}");
        }
        for no in [
            "a.exe",
            "cmd",
            "a",
            "a.cmd.exe",
            "a.cmdx",
            "",
            ".cmd.",
            "a.ps1",
        ] {
            assert!(!is_batch(Path::new(no)), "{no}");
        }
        // A file literally named `.cmd` has no extension.
        assert!(!is_batch(Path::new(".cmd")));
    }

    #[test]
    fn spawn_failure_gives_none() {
        let t = tempfile::tempdir().unwrap();
        let t5 = Duration::from_secs(5);
        assert!(run(&t.path().join("definitely-not-a-program.exe"), &[], t5).is_none());
        assert!(run(Path::new(""), &[], t5).is_none());
        // A directory is not executable.
        assert!(run(t.path(), &[], t5).is_none());
        // A text file is not a valid executable image either.
        let txt = t.path().join("x.exe");
        std::fs::write(&txt, "not an exe").unwrap();
        assert!(run(&txt, &[], t5).is_none());
    }

    // ---------------------------------------------------- npm script isolation

    use std::ffi::OsString;

    fn env(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    fn removed(pairs: &[(&str, &str)]) -> Vec<String> {
        let mut r: Vec<String> = npm_script_vars_to_remove(env(pairs))
            .into_iter()
            .map(|k| k.to_string_lossy().into_owned())
            .collect();
        r.sort();
        r
    }

    #[test]
    fn without_the_script_signal_nothing_is_removed() {
        assert!(removed(&[("npm_config_prefix", r"C:\x"), ("PATH", "p")]).is_empty());
        assert!(removed(&[("NPM_CONFIG_PREFIX", r"C:\users\me\npm")]).is_empty());
    }

    #[test]
    fn with_the_signal_every_npm_config_var_is_removed_in_any_case() {
        let r = removed(&[
            ("npm_lifecycle_event", "tauri"),
            ("NPM_CONFIG_PREFIX", "a"),
            ("npm_config_prefix", "b"),
            ("Npm_Config_Cache", "c"),
        ]);
        assert_eq!(
            r,
            ["NPM_CONFIG_PREFIX", "Npm_Config_Cache", "npm_config_prefix"]
        );
    }

    #[test]
    fn the_signal_name_is_matched_case_insensitively() {
        assert_eq!(
            removed(&[("NPM_LIFECYCLE_EVENT", "x"), ("npm_config_prefix", "b")]),
            ["npm_config_prefix"]
        );
    }

    #[test]
    fn unrelated_variables_are_kept() {
        let r = removed(&[
            ("npm_lifecycle_event", "x"),
            ("PATH", "p"),
            ("npm_package_name", "n"),
            ("NPM_CONFIG", "y"),
            ("xnpm_config_prefix", "z"),
            ("npm_config_prefix", "gone"),
        ]);
        assert_eq!(r, ["npm_config_prefix"]);
    }

    proptest::proptest! {
        #[test]
        fn only_npm_config_prefixed_keys_are_removed(
            keys in proptest::collection::vec("[A-Za-z_]{0,12}", 0..8),
            suffix in "[A-Za-z0-9_]{0,8}",
            upper in proptest::bool::ANY,
        ) {
            let prefix = if upper { "NPM_CONFIG_" } else { "npm_config_" };
            let mut vars: Vec<(OsString, OsString)> = keys
                .iter()
                .map(|k| (OsString::from(k), OsString::from("v")))
                .collect();
            let own = format!("{prefix}{suffix}");
            vars.push((OsString::from(&own), OsString::from("v")));
            vars.push((OsString::from("npm_lifecycle_event"), OsString::from("x")));
            let r = npm_script_vars_to_remove(vars.clone());
            for (k, _) in &vars {
                let ks = k.to_string_lossy().to_ascii_lowercase();
                let should = ks.starts_with("npm_config_");
                proptest::prop_assert_eq!(r.contains(k), should, "{}", ks);
            }
            proptest::prop_assert!(r.contains(&OsString::from(&own)));
            // Without the signal nothing goes.
            let no_signal: Vec<_> = vars
                .into_iter()
                .filter(|(k, _)| k != "npm_lifecycle_event")
                .collect();
            proptest::prop_assert!(npm_script_vars_to_remove(no_signal).is_empty());
        }
    }

    #[test]
    fn build_with_env_removes_inherited_npm_config_when_run_from_an_npm_script() {
        let cmd = build_with_env(
            Path::new("npm"),
            &["prefix", "-g"],
            false,
            env(&[
                ("npm_lifecycle_event", "tauri"),
                ("npm_config_prefix", r"C:\app"),
                ("PATH", "p"),
            ]),
        );
        let envs: Vec<_> = cmd.get_envs().collect();
        assert_eq!(envs.len(), 1, "{envs:?}");
        assert_eq!(
            envs[0].0.to_string_lossy().to_ascii_lowercase(),
            "npm_config_prefix"
        );
        assert!(envs[0].1.is_none());
    }

    #[test]
    fn build_with_env_changes_nothing_outside_an_npm_script() {
        let cmd = build_with_env(
            Path::new("npm"),
            &["prefix", "-g"],
            false,
            env(&[("NPM_CONFIG_PREFIX", r"C:\mine")]),
        );
        assert_eq!(cmd.get_envs().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_removed_variable_does_not_reach_a_real_child() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("show.cmd");
        std::fs::write(&f, "@echo off\r\necho [%npm_config_prefix%]\r\n").unwrap();
        let mut cmd = build_with_env(
            &f,
            &[],
            false,
            env(&[
                ("npm_lifecycle_event", "tauri"),
                ("npm_config_prefix", "leak"),
            ]),
        );
        // Simulate the child having inherited it: the removal must still win.
        // (build_with_env already queued the removal; re-queue after an explicit set.)
        cmd.env("npm_config_prefix", "leak");
        for k in npm_script_vars_to_remove(env(&[
            ("npm_lifecycle_event", "tauri"),
            ("npm_config_prefix", "leak"),
        ])) {
            cmd.env_remove(k);
        }
        let out = cmd.output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert_eq!(s.trim(), "[]", "{s}");
    }

    #[cfg(windows)]
    mod windows {
        use super::*;

        const T: Duration = Duration::from_secs(20);

        fn cmd(args: &[&str]) -> Option<Output> {
            let mut all = vec!["/C"];
            all.extend_from_slice(args);
            run(Path::new("cmd"), &all, T)
        }

        #[test]
        fn captures_stdout_and_exit_code() {
            let o = cmd(&["echo hello"]).unwrap();
            assert_eq!(o.stdout.trim(), "hello");
            assert_eq!(o.code, Some(0));
        }

        #[test]
        fn nonzero_exit_still_returns_output() {
            let o = cmd(&["echo partial&exit 3"]).unwrap();
            assert_eq!(o.code, Some(3));
            assert_eq!(o.stdout.trim(), "partial");
        }

        #[test]
        fn large_exit_codes_are_preserved() {
            let o = cmd(&["exit 255"]).unwrap();
            assert_eq!(o.code, Some(255));
            assert_eq!(o.stdout, "");
        }

        #[test]
        fn run_full_captures_both_streams() {
            let o = run_full(
                Path::new("cmd"),
                &["/C", "(echo out)&(echo err 1>&2)&exit 4"],
                T,
            )
            .unwrap();
            assert!(o.stdout.contains("out") && !o.stdout.contains("err"));
            assert!(o.stderr.contains("err") && !o.stderr.contains("out"));
            assert_eq!(o.code, Some(4));
        }

        #[test]
        fn run_full_times_out_like_run() {
            let out = run_full(
                Path::new("ping"),
                &["-n", "60", "127.0.0.1"],
                Duration::from_millis(200),
            );
            assert!(out.is_none());
        }

        #[test]
        fn stderr_is_discarded() {
            let o = cmd(&["(echo out)&(echo err 1>&2)"]).unwrap();
            assert!(o.stdout.contains("out"));
            assert!(!o.stdout.contains("err"), "{:?}", o.stdout);
        }

        #[test]
        fn stdin_is_closed_so_readers_do_not_hang() {
            // `sort` reads stdin to EOF; with a null stdin it returns at once.
            let o = run(Path::new("sort"), &[], T).unwrap();
            assert_eq!(o.stdout, "");
            assert_eq!(o.code, Some(0));
        }

        #[test]
        fn output_larger_than_the_pipe_buffer_does_not_deadlock() {
            // Well beyond a 64 KB pipe buffer. One file, because 30,000 `echo`s take seconds.
            let t = tempfile::tempdir().unwrap();
            let f = t.path().join("big.txt");
            let text: String = (1..=30_000)
                .map(|i| format!("line-{i}-xxxxx\r\n"))
                .collect();
            std::fs::write(&f, &text).unwrap();
            let o = cmd(&["type", f.to_str().unwrap()]).unwrap();
            assert_eq!(o.code, Some(0));
            assert!(text.len() > 200_000);
            assert!(o.stdout == text, "{} of {}", o.stdout.len(), text.len());
        }

        #[test]
        fn invalid_utf8_output_is_converted_lossily() {
            let t = tempfile::tempdir().unwrap();
            let f = t.path().join("bytes.bin");
            std::fs::write(&f, [b'o', b'k', 0xff, 0xfe, b'!']).unwrap();
            let o = run(Path::new("cmd"), &["/C", "type", f.to_str().unwrap()], T).unwrap();
            assert!(o.stdout.starts_with("ok"), "{:?}", o.stdout);
            assert!(o.stdout.contains('\u{fffd}'), "{:?}", o.stdout);
            assert!(o.stdout.ends_with('!'));
        }

        #[test]
        fn a_hung_child_is_killed_at_the_timeout() {
            let start = Instant::now();
            let out = run(
                Path::new("ping"),
                &["-n", "60", "127.0.0.1"],
                Duration::from_millis(200),
            );
            assert!(out.is_none(), "timeout yields None");
            let elapsed = start.elapsed();
            assert!(elapsed >= Duration::from_millis(200), "{elapsed:?}");
            assert!(
                elapsed < Duration::from_secs(8),
                "must not wait for the child: {elapsed:?}"
            );
        }

        #[test]
        fn a_zero_timeout_kills_a_slow_child_immediately() {
            let out = run(
                Path::new("ping"),
                &["-n", "60", "127.0.0.1"],
                Duration::ZERO,
            );
            assert!(out.is_none());
        }

        #[test]
        fn a_child_that_finishes_before_the_timeout_is_not_affected() {
            let o = run(
                Path::new("cmd"),
                &["/C", "echo fast"],
                Duration::from_secs(30),
            )
            .unwrap();
            assert_eq!(o.stdout.trim(), "fast");
        }

        #[test]
        fn batch_files_run_through_cmd() {
            let t = tempfile::tempdir().unwrap();
            for name in ["tool.cmd", "TOOL2.BAT", "mixed.Cmd"] {
                let f = t.path().join(name);
                std::fs::write(&f, "@echo off\r\necho batch %1\r\nexit /b 7\r\n").unwrap();
                let o = run(&f, &["--version"], T).unwrap();
                assert_eq!(o.stdout.trim(), "batch --version", "{name}");
                assert_eq!(o.code, Some(7), "{name}");
            }
        }

        #[test]
        fn batch_files_in_directories_with_spaces_and_unicode() {
            let t = tempfile::tempdir().unwrap();
            let dir = t
                .path()
                .join("Jos\u{e9} \u{dc}ser")
                .join("Program Files (x86)");
            std::fs::create_dir_all(&dir).unwrap();
            let f = dir.join("npm.cmd");
            std::fs::write(&f, "@echo off\r\necho 10.1.0\r\n").unwrap();
            let o = run(&f, &["--version"], T).unwrap();
            assert_eq!(o.stdout.trim(), "10.1.0");
        }

        #[test]
        fn a_missing_batch_file_gives_nonzero_exit_not_a_panic() {
            let t = tempfile::tempdir().unwrap();
            // `cmd /C missing.cmd` starts fine (cmd exists) and reports failure via its exit code.
            let o = run(&t.path().join("missing.cmd"), &[], T);
            if let Some(o) = o {
                assert_ne!(o.code, Some(0));
            }
        }

        #[test]
        fn batch_file_that_hangs_is_abandoned_at_the_timeout() {
            let t = tempfile::tempdir().unwrap();
            let f = t.path().join("slow.cmd");
            std::fs::write(&f, "@echo off\r\nping -n 6 127.0.0.1 >nul\r\n").unwrap();
            assert!(run(&f, &[], Duration::from_millis(300)).is_none());
        }

        #[test]
        fn a_grandchild_holding_the_pipe_open_gives_none_after_the_read_grace_period() {
            // `cmd` exits at once but the detached ping keeps stdout open for ~3 seconds, longer
            // than the 2 s read grace period.
            let start = Instant::now();
            let out = run(Path::new("cmd"), &["/C", "start /B ping -n 5 127.0.0.1"], T);
            assert!(out.is_none());
            assert!(start.elapsed() < Duration::from_secs(10));
        }
    }
}
