//! Startup latency: shim vs running the real binary directly.

use crate::common::*;
use serde_json::json;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

pub struct Opts {
    pub runs: usize,
    pub out: PathBuf,
    pub label: String,
}

struct Series {
    name: &'static str,
    cmd: Command,
    samples: Vec<f64>,
    first: f64,
}

fn quiet(mut c: Command) -> Command {
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn time_once(c: &mut Command) -> Result<(f64, bool), String> {
    let t = Instant::now();
    let st = c.status().map_err(|e| format!("spawn failed: {e}"))?;
    Ok((ms(t.elapsed()), st.success()))
}

struct Stats {
    min: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
    mean: f64,
}

fn stats(samples: &[f64]) -> Stats {
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Stats {
        min: s[0],
        p50: pct(&s, 50.0),
        p95: pct(&s, 95.0),
        p99: pct(&s, 99.0),
        max: *s.last().unwrap(),
        mean: s.iter().sum::<f64>() / s.len() as f64,
    }
}

fn stats_json(s: &Stats) -> serde_json::Value {
    json!({"min": s.min, "p50": s.p50, "p95": s.p95, "p99": s.p99, "max": s.max, "mean": s.mean})
}

pub fn run_startup(l: &Layout, o: &Opts) -> Result<Vec<Check>, String> {
    let node_version = l.node_version()?;
    let real_node = PathBuf::from(r"C:\Program Files\nodejs\node.exe");
    let noop = l
        .home_noop
        .join("versions")
        .join("node")
        .join(NOOP_VERSION)
        .join("node.exe");

    let mut direct_node = Command::new(&real_node);
    direct_node.args(["-e", "0"]).current_dir(&l.work);
    let mut shim_node = l.shim_cmd(&l.home, "node");
    shim_node.args(["-e", "0"]);
    let mut direct_noop = Command::new(&noop);
    direct_noop.current_dir(&l.work);
    let mut shim_noop = l.shim_cmd(&l.home_noop, "node");
    let _ = &mut shim_noop;

    let probe = l.shim_cmd(&l.home_noop, "probe");
    let mut via_junction = Command::new(
        l.home
            .join("versions")
            .join("node")
            .join(&node_version)
            .join("node.exe"),
    );
    via_junction.args(["-e", "0"]).current_dir(&l.work);
    let mut series = [
        Series {
            name: "node direct",
            cmd: quiet(direct_node),
            samples: vec![],
            first: 0.0,
        },
        Series {
            name: "node via shim",
            cmd: quiet(shim_node),
            samples: vec![],
            first: 0.0,
        },
        Series {
            name: "noop direct",
            cmd: quiet(direct_noop),
            samples: vec![],
            first: 0.0,
        },
        Series {
            name: "noop via shim",
            cmd: quiet(shim_noop),
            samples: vec![],
            first: 0.0,
        },
        Series {
            name: "node via junction",
            cmd: quiet(via_junction),
            samples: vec![],
            first: 0.0,
        },
        Series {
            name: "shim exit-early",
            cmd: quiet(probe),
            samples: vec![],
            first: 0.0,
        },
    ];

    println!(
        "startup: {} runs per series (interleaved), node {node_version}",
        o.runs
    );
    // First run of each (cold-ish: nothing of this binary touched since setup).
    for s in series.iter_mut() {
        let (t, ok) = time_once(&mut s.cmd).map_err(|e| format!("{}: {e}", s.name))?;
        if !ok && s.name != "shim exit-early" {
            return Err(format!("{}: command failed on the first run", s.name));
        }
        s.first = t;
    }
    for _ in 0..20 {
        for s in series.iter_mut() {
            time_once(&mut s.cmd)?;
        }
    }
    for i in 0..o.runs {
        for s in series.iter_mut() {
            let (t, _) = time_once(&mut s.cmd).map_err(|e| format!("{}: {e}", s.name))?;
            s.samples.push(t);
        }
        if (i + 1) % 250 == 0 {
            println!("  {}/{}", i + 1, o.runs);
        }
    }

    let st: Vec<Stats> = series.iter().map(|s| stats(&s.samples)).collect();
    println!(
        "\n  {:<16}{:>9}{:>9}{:>9}{:>9}{:>9}{:>9}   (ms)",
        "series", "min", "p50", "p95", "p99", "max", "first"
    );
    for (s, x) in series.iter().zip(&st) {
        println!(
            "  {:<16}{:>9.2}{:>9.2}{:>9.2}{:>9.2}{:>9.2}{:>9.2}",
            s.name, x.min, x.p50, x.p95, x.p99, x.max, s.first
        );
    }
    let added = |direct: &Stats, shim: &Stats| {
        (
            shim.p50 - direct.p50,
            shim.p95 - direct.p95,
            shim.p99 - direct.p99,
        )
    };
    let (n50, n95, n99) = added(&st[0], &st[1]);
    let (z50, z95, z99) = added(&st[2], &st[3]);
    // Same path the shim launches (through the junction): isolates the shim itself.
    let (j50, j95, j99) = added(&st[4], &st[1]);
    println!("\n  added latency (shim - direct), ms      p50      p95      p99");
    println!("    node                              {n50:>8.2} {n95:>8.2} {n99:>8.2}");
    println!("    noop (shim's own overhead)        {z50:>8.2} {z95:>8.2} {z99:>8.2}");
    println!("    node vs node-via-junction-path    {j50:>8.2} {j95:>8.2} {j99:>8.2}");

    let series_json: Vec<_> = series
        .iter()
        .zip(&st)
        .map(|(s, x)| {
            let mut v = stats_json(x);
            v["name"] = json!(s.name);
            v["first_run_ms"] = json!(s.first);
            v
        })
        .collect();
    let doc = json!({
        "label": o.label,
        "runs": o.runs,
        "node_version": node_version,
        "unit": "ms",
        "series": series_json,
        "added_latency_ms": {
            "node": {"p50": n50, "p95": n95, "p99": n99},
            "noop": {"p50": z50, "p95": z95, "p99": z99},
            "node_vs_junction_path": {"p50": j50, "p95": j95, "p99": j99},
        },
        "criterion": "median added latency for node < 5 ms",
        "pass": n50 < 5.0,
    });
    if let Some(dir) = o.out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&o.out, serde_json::to_string_pretty(&doc).unwrap() + "\n")
        .map_err(|e| format!("{}: {e}", o.out.display()))?;
    println!("  wrote {}", o.out.display());

    Ok(vec![Check::new(
        "startup: node median added latency < 5 ms",
        n50 < 5.0,
        format!(
            "p50 +{n50:.2} ms, p95 +{n95:.2} ms, p99 +{n99:.2} ms (noop overhead p50 +{z50:.2} ms) over {} runs",
            o.runs
        ),
    )])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_a_sample() {
        let s = stats(&[5.0, 1.0, 3.0, 2.0, 4.0]);
        assert_eq!((s.min, s.max, s.mean), (1.0, 5.0, 3.0));
        assert_eq!(s.p50, 3.0);
        assert_eq!(s.p99, 5.0);
        let j = stats_json(&s);
        for k in ["min", "p50", "p95", "p99", "max", "mean"] {
            assert!(j.get(k).is_some(), "{k}");
        }
    }

    #[test]
    fn stats_of_one_sample() {
        let s = stats(&[2.5]);
        assert_eq!(
            (s.min, s.p50, s.p95, s.max, s.mean),
            (2.5, 2.5, 2.5, 2.5, 2.5)
        );
    }

    #[test]
    fn time_once_reports_success_and_failure() {
        let mut ok = Command::new("cmd");
        ok.args(["/C", "exit 0"]);
        let (t, success) = time_once(&mut ok).unwrap();
        assert!(success && t >= 0.0);
        let mut bad = Command::new("cmd");
        bad.args(["/C", "exit 1"]);
        assert!(!time_once(&mut bad).unwrap().1);
        assert!(time_once(&mut Command::new("no-such-program-xyz")).is_err());
    }

    #[test]
    fn quiet_silences_all_streams() {
        let mut c = quiet(Command::new("cmd"));
        c.args(["/C", "echo hi"]);
        assert!(c.status().unwrap().success());
    }
}
