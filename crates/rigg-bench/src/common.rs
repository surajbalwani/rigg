//! Shared helpers: layout, setup, junction-safe cleanup, process running, stats.

use rigg_core::paths::shims_dir_in;
use rigg_core::platform::{create_junction, remove_junction};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const NOOP_VERSION: &str = "0.0.1";
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Result of one check, for the summary table.
pub struct Check {
    pub name: String,
    pub pass: bool,
    pub detail: String,
}

impl Check {
    pub fn new(name: impl Into<String>, pass: bool, detail: impl Into<String>) -> Self {
        Check {
            name: name.into(),
            pass,
            detail: detail.into(),
        }
    }
}

pub fn print_check(c: &Check) {
    println!(
        "  [{}] {}: {}",
        if c.pass { "PASS" } else { "FAIL" },
        c.name,
        c.detail
    );
}

pub struct Layout {
    /// `%TEMP%\rigg-bench`
    pub root: PathBuf,
    /// RIGG_HOME with the real Node (via junction).
    pub home: PathBuf,
    /// RIGG_HOME whose "node" is the no-op binary.
    pub home_noop: PathBuf,
    /// Working directory for all runs (no project files above it that pin Node).
    pub work: PathBuf,
    pub bin_dir: PathBuf,
}

pub fn layout() -> Layout {
    let root = std::env::temp_dir().join("rigg-bench");
    let bin_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    Layout {
        home: root.join("home"),
        home_noop: root.join("home-noop"),
        work: root.join("work"),
        root,
        bin_dir,
    }
}

impl Layout {
    pub fn default_shim(&self) -> PathBuf {
        self.bin_dir.join("rigg-shim.exe")
    }
    pub fn noop_exe(&self) -> PathBuf {
        self.bin_dir.join("rigg-bench-noop.exe")
    }
    pub fn shim(&self, home: &Path, tool: &str) -> PathBuf {
        shims_dir_in(home).join(format!("{tool}.exe"))
    }
    /// A command running a shim with RIGG_HOME set, in the work dir.
    pub fn shim_cmd(&self, home: &Path, tool: &str) -> Command {
        let mut c = Command::new(self.shim(home, tool));
        c.env("RIGG_HOME", home)
            .env_remove("RIGG_NODE_VERSION")
            .current_dir(&self.work);
        c
    }
    /// Node version configured in the bench home (written by `setup`).
    pub fn node_version(&self) -> Result<String, String> {
        let cfg = std::fs::read_to_string(self.home.join("config.toml"))
            .map_err(|_| "bench home not set up: run `rigg-bench setup` first".to_string())?;
        cfg.lines()
            .find_map(|l| l.trim().strip_prefix("node = \""))
            .and_then(|r| r.split('"').next())
            .map(str::to_string)
            .ok_or_else(|| "config.toml has no node default".to_string())
    }
}

pub struct SetupOpts {
    pub shim: Option<PathBuf>,
    pub node_dir: PathBuf,
}

impl Default for SetupOpts {
    fn default() -> Self {
        SetupOpts {
            shim: None,
            node_dir: PathBuf::from(r"C:\Program Files\nodejs"),
        }
    }
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// Remove a tree WITHOUT ever following reparse points (junctions/symlinks):
/// those are unlinked, never traversed.
pub fn safe_remove_tree(dir: &Path) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io(dir, e)),
    };
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        // Junction (or symlink): remove only the link itself.
        if remove_junction(dir).is_err() {
            std::fs::remove_dir(dir)
                .or_else(|_| std::fs::remove_file(dir))
                .map_err(|e| io(dir, e))?;
        }
        return Ok(());
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(dir).map_err(|e| io(dir, e))? {
            let entry = entry.map_err(|e| io(dir, e))?;
            safe_remove_tree(&entry.path())?;
        }
        std::fs::remove_dir(dir).map_err(|e| io(dir, e))
    } else {
        let _ = std::fs::remove_file(dir);
        Ok(())
    }
}

pub fn cleanup(l: &Layout) -> Result<(), String> {
    safe_remove_tree(&l.root)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to).map(|_| ()).map_err(|e| {
        format!(
            "copy {} -> {}: {e} (build first: cargo build --release -p rigg-shim -p rigg-bench)",
            from.display(),
            to.display()
        )
    })
}

/// (Re)create the bench homes. Returns the detected node version.
pub fn setup(l: &Layout, opts: &SetupOpts) -> Result<String, String> {
    safe_remove_tree(&l.home)?;
    safe_remove_tree(&l.home_noop)?;
    let node_exe = opts.node_dir.join("node.exe");
    if !node_exe.is_file() {
        return Err(format!("{} not found (use --node-dir)", node_exe.display()));
    }
    let out = run(Command::new(&node_exe).arg("-v"), Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    let version = out.stdout.trim().trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("could not detect the node version".into());
    }

    let shim_src = opts.shim.clone().unwrap_or_else(|| l.default_shim());
    for d in [
        &l.work,
        &shims_dir_in(&l.home),
        &l.home.join("versions").join("node"),
    ] {
        std::fs::create_dir_all(d).map_err(|e| io(d, e))?;
    }
    create_junction(
        &l.home.join("versions").join("node").join(&version),
        &opts.node_dir,
    )
    .map_err(|e| e.to_string())?;
    let cfg = l.home.join("config.toml");
    std::fs::write(&cfg, format!("[defaults]\nnode = \"{version}\"\n")).map_err(|e| io(&cfg, e))?;
    for tool in ["node", "npm", "npx"] {
        copy(&shim_src, &l.shim(&l.home, tool))?;
    }

    // No-op "node" for measuring the shim's own overhead.
    let noop_dir = l.home_noop.join("versions").join("node").join(NOOP_VERSION);
    std::fs::create_dir_all(&noop_dir).map_err(|e| io(&noop_dir, e))?;
    std::fs::create_dir_all(shims_dir_in(&l.home_noop)).map_err(|e| io(&l.home_noop, e))?;
    copy(&l.noop_exe(), &noop_dir.join("node.exe"))?;
    let cfg = l.home_noop.join("config.toml");
    std::fs::write(&cfg, format!("[defaults]\nnode = \"{NOOP_VERSION}\"\n"))
        .map_err(|e| io(&cfg, e))?;
    copy(&shim_src, &l.shim(&l.home_noop, "node"))?;
    // Not a known tool name: the shim exits right away (measures bare process start).
    copy(&shim_src, &l.shim(&l.home_noop, "probe"))?;
    Ok(version)
}

/// Re-copy the shim binaries (used when benchmarking an alternative shim).
pub fn reinstall_shims(l: &Layout, shim: &Path) -> Result<(), String> {
    for tool in ["node", "npm", "npx"] {
        copy(shim, &l.shim(&l.home, tool))?;
    }
    copy(shim, &l.shim(&l.home_noop, "probe"))?;
    copy(shim, &l.shim(&l.home_noop, "node"))
}

pub struct Out {
    pub code: Option<u32>,
    pub stdout: String,
    pub stderr: String,
    pub elapsed: Duration,
    pub timed_out: bool,
}

/// Run a command to completion with a timeout, capturing output.
pub fn run(cmd: &mut Command, timeout: Duration) -> std::io::Result<Out> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let start = Instant::now();
    let mut child = cmd.spawn()?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = so.read_to_end(&mut s);
        s
    });
    let t2 = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = se.read_to_end(&mut s);
        s
    });
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() > timeout {
            timed_out = true;
            let _ = child.kill();
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let elapsed = start.elapsed();
    Ok(Out {
        code: status.code().map(|c| c as u32),
        stdout: String::from_utf8_lossy(&t1.join().unwrap_or_default()).into_owned(),
        stderr: String::from_utf8_lossy(&t2.join().unwrap_or_default()).into_owned(),
        elapsed,
        timed_out,
    })
}

/// Nearest-rank percentile of a sorted slice.
pub fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sorted(v: &[f64]) -> Vec<f64> {
        let mut s = v.to_vec();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        s
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let s: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(pct(&s, 50.0), 50.0);
        assert_eq!(pct(&s, 95.0), 95.0);
        assert_eq!(pct(&s, 99.0), 99.0);
        assert_eq!(pct(&s, 100.0), 100.0);
        assert_eq!(pct(&s, 0.0), 1.0);
        let five = [10.0, 20.0, 30.0, 40.0, 50.0];
        assert_eq!(pct(&five, 50.0), 30.0);
        assert_eq!(pct(&five, 20.0), 10.0);
        assert_eq!(pct(&five, 21.0), 20.0);
    }

    #[test]
    fn percentile_edge_cases() {
        assert_eq!(pct(&[], 50.0), 0.0);
        assert_eq!(pct(&[7.0], 0.0), 7.0);
        assert_eq!(pct(&[7.0], 99.0), 7.0);
        assert_eq!(pct(&[1.0, 2.0], 1000.0), 2.0, "out-of-range p is clamped");
        assert_eq!(pct(&[1.0, 2.0], -5.0), 1.0);
    }

    #[test]
    fn percentiles_are_monotonic_and_within_the_data() {
        let s = sorted(&[5.0, 1.0, 9.0, 3.0, 3.0, 8.0, 2.0]);
        let mut last = f64::MIN;
        for p in (0..=100).step_by(5) {
            let v = pct(&s, f64::from(p));
            assert!(v >= last && s.contains(&v));
            last = v;
        }
    }

    #[test]
    fn ms_converts_durations() {
        assert_eq!(ms(Duration::from_millis(1500)), 1500.0);
        assert_eq!(ms(Duration::ZERO), 0.0);
        assert!((ms(Duration::from_micros(250)) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn check_and_layout_helpers() {
        let c = Check::new("n", true, String::from("d"));
        assert!(c.pass && c.name == "n" && c.detail == "d");
        print_check(&c);
        print_check(&Check::new("bad", false, "x"));

        let l = layout();
        assert!(l.root.ends_with("rigg-bench"));
        assert_eq!(l.home, l.root.join("home"));
        assert_eq!(l.home_noop, l.root.join("home-noop"));
        assert_eq!(l.work, l.root.join("work"));
        assert!(l.default_shim().ends_with("rigg-shim.exe"));
        assert!(l.noop_exe().ends_with("rigg-bench-noop.exe"));
        assert_eq!(
            l.shim(Path::new("H"), "node"),
            Path::new("H").join("bin").join("node.exe")
        );
        let cmd = l.shim_cmd(Path::new("H"), "npm");
        assert!(cmd.get_program().to_string_lossy().ends_with("npm.exe"));
        assert_eq!(cmd.get_current_dir(), Some(l.work.as_path()));
    }

    #[test]
    fn node_version_is_read_from_the_bench_config() {
        let t = tempfile::tempdir().unwrap();
        let mut l = layout();
        l.home = t.path().to_path_buf();
        assert!(l.node_version().unwrap_err().contains("setup"));
        fs::write(
            t.path().join("config.toml"),
            "[defaults]\nnode = \"22.12.0\"\n",
        )
        .unwrap();
        assert_eq!(l.node_version().unwrap(), "22.12.0");
        fs::write(t.path().join("config.toml"), "[defaults]\nbun = \"1\"\n").unwrap();
        assert!(l.node_version().unwrap_err().contains("no node default"));
    }

    #[test]
    fn setup_options_default_to_program_files() {
        let o = SetupOpts::default();
        assert!(o.shim.is_none());
        assert_eq!(o.node_dir, PathBuf::from(r"C:\Program Files\nodejs"));
    }

    #[test]
    fn removing_a_missing_path_is_fine() {
        let t = tempfile::tempdir().unwrap();
        safe_remove_tree(&t.path().join("nope")).unwrap();
    }

    #[test]
    fn removes_a_plain_tree_and_a_single_file() {
        let t = tempfile::tempdir().unwrap();
        let tree = t.path().join("a");
        fs::create_dir_all(tree.join("b").join("c")).unwrap();
        fs::write(tree.join("b").join("c").join("f.txt"), b"x").unwrap();
        fs::write(tree.join("top.txt"), b"x").unwrap();
        safe_remove_tree(&tree).unwrap();
        assert!(!tree.exists());
        let f = t.path().join("single.txt");
        fs::write(&f, b"x").unwrap();
        safe_remove_tree(&f).unwrap();
        assert!(!f.exists());
    }

    #[test]
    fn a_junction_is_unlinked_and_its_target_survives() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("precious");
        fs::create_dir_all(target.join("sub")).unwrap();
        fs::write(target.join("keep.txt"), b"keep").unwrap();
        fs::write(target.join("sub").join("keep2.txt"), b"keep").unwrap();

        let tree = t.path().join("tree");
        fs::create_dir_all(tree.join("versions")).unwrap();
        create_junction(&tree.join("versions").join("link"), &target).unwrap();
        fs::write(tree.join("other.txt"), b"x").unwrap();

        safe_remove_tree(&tree).unwrap();
        assert!(!tree.exists());
        assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"keep");
        assert!(target.join("sub").join("keep2.txt").is_file());
    }

    #[test]
    fn a_junction_given_directly_is_unlinked_only() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("precious");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("keep.txt"), b"keep").unwrap();
        let link = t.path().join("link");
        create_junction(&link, &target).unwrap();
        safe_remove_tree(&link).unwrap();
        assert!(!link.exists());
        assert!(target.join("keep.txt").is_file());
    }

    #[test]
    fn nested_junction_chains_do_not_escape() {
        let t = tempfile::tempdir().unwrap();
        let outside = t.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("f"), b"x").unwrap();
        let mid = t.path().join("mid");
        fs::create_dir_all(&mid).unwrap();
        create_junction(&mid.join("to_outside"), &outside).unwrap();
        let tree = t.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        create_junction(&tree.join("to_mid"), &mid).unwrap();
        safe_remove_tree(&tree).unwrap();
        assert!(!tree.exists());
        assert!(mid.join("to_outside").exists());
        assert!(outside.join("f").is_file());
    }

    #[test]
    fn cleanup_removes_the_layout_root() {
        let t = tempfile::tempdir().unwrap();
        let mut l = layout();
        l.root = t.path().join("rigg-bench");
        fs::create_dir_all(l.root.join("home")).unwrap();
        cleanup(&l).unwrap();
        assert!(!l.root.exists());
        cleanup(&l).unwrap(); // already gone
    }

    #[test]
    fn run_captures_output_and_exit_code() {
        let mut c = Command::new("cmd");
        c.args(["/C", "echo hello & echo oops 1>&2 & exit 3"]);
        let o = run(&mut c, Duration::from_secs(20)).unwrap();
        assert_eq!(o.code, Some(3));
        assert!(o.stdout.contains("hello"), "{}", o.stdout);
        assert!(o.stderr.contains("oops"), "{}", o.stderr);
        assert!(!o.timed_out);
    }

    #[test]
    fn run_kills_commands_that_exceed_the_timeout() {
        let mut c = Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        let o = run(&mut c, Duration::from_millis(300)).unwrap();
        assert!(o.timed_out);
        assert!(o.elapsed < Duration::from_secs(20));
    }

    #[test]
    fn run_reports_a_missing_program() {
        let mut c = Command::new("definitely-not-a-real-program-xyz");
        assert!(run(&mut c, Duration::from_secs(1)).is_err());
    }
}
