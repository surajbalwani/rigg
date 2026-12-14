//! M0 benchmark harness for the rigg shim and junction mode (dev only).
//!
//! Usage: rigg-bench <setup|startup|ctrlc|compat|junction|all|cleanup> [options]
//!   setup    [--shim PATH] [--node-dir DIR]
//!   startup  [--runs N] [--shim PATH] [--out FILE] [--label TEXT]   (default out: target\bench\startup.json)
//!   ctrlc
//!   compat   [--no-native]
//!   junction
//!   all      [--runs N] [--no-native]
//!   cleanup  (junction-safe removal of %TEMP%\rigg-bench)

mod common;
mod compat;
mod ctrlc;
mod junction;
mod startup;
mod win;

use common::*;
use std::path::PathBuf;

struct Args(Vec<String>);

impl Args {
    fn flag(&self, name: &str) -> bool {
        self.0.iter().any(|a| a == name)
    }
    fn value(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .position(|a| a == name)
            .and_then(|i| self.0.get(i + 1))
            .cloned()
    }
}

/// Where `startup` writes when no `--out` is given: the ignored `target\bench` folder, so a
/// routine run never rewrites the published results in `docs\bench` (save there on purpose
/// with `--out docs/bench/<name>.json`).
fn default_out() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("bench")
        .join("startup.json")
}

fn startup_opts(a: &Args) -> Result<startup::Opts, String> {
    let runs = match a.value("--runs") {
        Some(v) => v.parse().map_err(|_| format!("bad --runs value '{v}'"))?,
        None => 1000,
    };
    Ok(startup::Opts {
        runs,
        out: a
            .value("--out")
            .map(PathBuf::from)
            .unwrap_or_else(default_out),
        label: a.value("--label").unwrap_or_else(|| "current shim".into()),
    })
}

fn section(title: &str) {
    println!("\n== {title} ==");
}

fn report(checks: &[Check]) {
    for c in checks {
        print_check(c);
    }
}

fn do_setup(l: &Layout, a: &Args) -> Result<(), String> {
    let mut opts = SetupOpts {
        shim: a.value("--shim").map(PathBuf::from),
        ..SetupOpts::default()
    };
    if let Some(d) = a.value("--node-dir") {
        opts.node_dir = PathBuf::from(d);
    }
    let v = setup(l, &opts)?;
    println!("setup ok: node {v}");
    println!("  RIGG_HOME (real node via junction): {}", l.home.display());
    println!(
        "  RIGG_HOME (noop):                   {}",
        l.home_noop.display()
    );
    Ok(())
}

fn real_main() -> Result<bool, String> {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        return Err("usage: rigg-bench <setup|startup|ctrlc|compat|junction|all|cleanup>".into());
    }
    let cmd = argv.remove(0);
    let a = Args(argv);
    let l = layout();

    let mut all: Vec<Check> = Vec::new();
    match cmd.as_str() {
        "setup" => do_setup(&l, &a)?,
        "cleanup" => {
            cleanup(&l)?;
            println!("removed {}", l.root.display());
        }
        "startup" => {
            if let Some(shim) = a.value("--shim") {
                reinstall_shims(&l, std::path::Path::new(&shim))?;
            }
            all.extend(startup::run_startup(&l, &startup_opts(&a)?)?);
        }
        "ctrlc" => all.extend(ctrlc::run_ctrlc(&l)?),
        "compat" => all.extend(compat::run_compat(&l, !a.flag("--no-native"))?),
        "junction" => all.extend(junction::run_junction(&l)?),
        "all" => {
            do_setup(&l, &a)?;
            section("startup");
            all.extend(startup::run_startup(&l, &startup_opts(&a)?)?);
            section("ctrlc / process lifetime");
            let c = ctrlc::run_ctrlc(&l)?;
            report(&c);
            all.extend(c);
            section("compat");
            let c = compat::run_compat(&l, !a.flag("--no-native"))?;
            report(&c);
            all.extend(c);
            section("junction");
            let c = junction::run_junction(&l)?;
            report(&c);
            all.extend(c);
        }
        other => return Err(format!("unknown subcommand '{other}'")),
    }

    if cmd != "all" {
        report(&all);
    }
    if !all.is_empty() {
        println!("\n== summary ==");
        let width = all.iter().map(|c| c.name.len()).max().unwrap_or(0);
        for c in &all {
            println!(
                "  {:<4}  {:<width$}",
                if c.pass { "PASS" } else { "FAIL" },
                c.name
            );
        }
        let failed = all.iter().filter(|c| !c.pass).count();
        println!("\n  {} passed, {} failed", all.len() - failed, failed);
        return Ok(failed == 0);
    }
    Ok(true)
}

fn main() {
    match real_main() {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("rigg-bench: {e}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Args {
        Args(v.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn flags_and_values() {
        let a = args(&["--runs", "5", "--no-native", "--out", "x.json"]);
        assert!(a.flag("--no-native"));
        assert!(!a.flag("--shim"));
        assert_eq!(a.value("--runs").as_deref(), Some("5"));
        assert_eq!(a.value("--out").as_deref(), Some("x.json"));
        assert_eq!(a.value("--label"), None);
    }

    #[test]
    fn a_trailing_option_has_no_value() {
        assert_eq!(args(&["--runs"]).value("--runs"), None);
        assert_eq!(args(&[]).value("--runs"), None);
        assert!(!args(&[]).flag("--x"));
    }

    #[test]
    fn the_first_occurrence_wins() {
        assert_eq!(
            args(&["--a", "1", "--a", "2"]).value("--a").as_deref(),
            Some("1")
        );
    }

    #[test]
    fn startup_options_defaults_and_overrides() {
        let o = startup_opts(&args(&[])).unwrap();
        assert_eq!(o.runs, 1000);
        assert_eq!(o.label, "current shim");
        assert!(o.out.ends_with("startup.json"));
        let o = startup_opts(&args(&["--runs", "7", "--out", "o.json", "--label", "L"])).unwrap();
        assert_eq!((o.runs, o.label.as_str()), (7, "L"));
        assert_eq!(o.out, PathBuf::from("o.json"));
    }

    #[test]
    fn bad_run_counts_are_errors() {
        for bad in ["abc", "-1", "1.5", ""] {
            let e = startup_opts(&args(&["--runs", bad])).err().expect("error");
            assert_eq!(e, format!("bad --runs value '{bad}'"));
        }
    }

    #[test]
    fn default_output_goes_to_the_ignored_target_folder_not_docs() {
        // Routine runs must never rewrite the published results in docs/bench;
        // saving there is deliberate (`--out docs/bench/...`).
        let p = default_out();
        assert!(
            p.ends_with(
                std::path::Path::new("target")
                    .join("bench")
                    .join("startup.json")
            )
        );
        assert!(!p.components().any(|c| c.as_os_str() == "docs"));
    }
}
