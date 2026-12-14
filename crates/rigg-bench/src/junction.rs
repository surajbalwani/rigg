//! No-admin junction creation and switching.

use crate::common::*;
use crate::win;
use rigg_core::platform::{create_junction, read_junction_target, remove_junction};
use std::time::Instant;

pub fn run_junction(l: &Layout) -> Result<Vec<Check>, String> {
    let dir = l.root.join("junction-test");
    safe_remove_tree(&dir)?;
    let a = dir.join("a");
    let b = dir.join("b");
    for d in [&a, &b] {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        std::fs::write(
            d.join("id.txt"),
            d.file_name().unwrap().to_string_lossy().as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    }
    let link = dir.join("current");

    let t0 = Instant::now();
    create_junction(&link, &a).map_err(|e| e.to_string())?;
    let create_ms = ms(t0.elapsed());

    let mut times = Vec::new();
    let mut wrong = 0;
    for i in 0..100 {
        let (target, id) = if i % 2 == 0 { (&b, "b") } else { (&a, "a") };
        let t = Instant::now();
        create_junction(&link, target).map_err(|e| e.to_string())?;
        times.push(ms(t.elapsed()));
        let seen = std::fs::read_to_string(link.join("id.txt")).unwrap_or_default();
        let back = read_junction_target(&link).map_err(|e| e.to_string())?;
        if seen != id || !back.ends_with(id) {
            wrong += 1;
        }
    }
    remove_junction(&link).map_err(|e| e.to_string())?;
    let targets_intact = a.join("id.txt").is_file() && b.join("id.txt").is_file();
    safe_remove_tree(&dir)?;

    times.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let elevated = win::is_elevated();
    let detail = format!(
        "create {create_ms:.2} ms; 100 switches: mean {mean:.2} ms, p50 {:.2}, p95 {:.2}, max {:.2}; wrong targets: {wrong}; elevated: {}",
        pct(&times, 50.0),
        pct(&times, 95.0),
        times.last().unwrap(),
        match elevated {
            Some(true) => "YES (not conclusive)".to_string(),
            Some(false) => "no".to_string(),
            None => "unknown".to_string(),
        }
    );
    Ok(vec![Check::new(
        "junction: create + 100 switches without elevation",
        wrong == 0 && targets_intact && elevated != Some(true),
        detail,
    )])
}
