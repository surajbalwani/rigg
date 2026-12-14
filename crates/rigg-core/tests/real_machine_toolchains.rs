//! Real-machine scan: runs the actual detectors on this PC and prints the JSON report.
//!
//! `cargo test -p rigg-core real_machine_toolchains -- --ignored --nocapture`

use rigg_core::detect::toolchains::{Management, ToolchainId};
use rigg_core::detect::{scan_global_tools, scan_toolchains};

#[test]
#[ignore = "runs the real tools on this machine"]
fn real_machine_toolchains() {
    let report = scan_toolchains().unwrap();
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    assert_eq!(report.toolchains.len(), 8);
    let ids: Vec<ToolchainId> = report.toolchains.iter().map(|t| t.id).collect();
    assert_eq!(ids, ToolchainId::ALL);
    for t in &report.toolchains {
        // Managed/detected/delegated toolchains have at least one install; absent have none.
        assert_eq!(
            t.management == Management::Absent,
            t.installed.is_empty(),
            "{:?}",
            t.id
        );
    }
    println!("scanned in {} ms", report.scanned_ms);
}

#[test]
#[ignore = "runs the real tools on this machine"]
fn real_machine_global_tools_v2() {
    let report = scan_global_tools().unwrap();
    let installed: Vec<_> = report.tools.iter().filter(|t| t.installed).collect();
    println!("{}", serde_json::to_string_pretty(&installed).unwrap());
    println!(
        "{}",
        serde_json::to_string_pretty(&report.ecosystems).unwrap()
    );
}
