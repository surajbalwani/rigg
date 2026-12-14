//! Release lifecycle data (support phases and end-of-life dates).
//!
//! Resolution order: `<RIGG_HOME>\cache\lifecycle\<toolchain>.json` when present and valid,
//! otherwise the snapshot embedded in the binary (`detect/lifecycle/*.json`).
//!
//! TODO(follow-up): refresh the cache from the upstream sources (nodejs/Release schedule.json,
//! the .NET releases-index.json) with a 24 h TTL. This milestone is offline only.

use std::path::Path;

use serde::Deserialize;

use super::host::Host;
use super::types::{Phase, ReleaseLine, ToolchainId};

const NODE: &str = include_str!("../lifecycle/node.json");
const DOTNET: &str = include_str!("../lifecycle/dotnet.json");
const PYTHON: &str = include_str!("../lifecycle/python.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifecycleData {
    pub toolchain: ToolchainId,
    /// Date the data was captured (ISO).
    pub snapshot: String,
    #[serde(default)]
    pub note: String,
    pub lines: Vec<ReleaseLine>,
}

/// Parse a lifecycle document; `None` when it is not valid or is about another toolchain.
pub fn parse(json: &str, tc: ToolchainId) -> Option<LifecycleData> {
    let d: LifecycleData = serde_json::from_str(json).ok()?;
    (d.toolchain == tc).then_some(d)
}

/// The snapshot shipped in the binary (node, dotnet and python only).
pub fn embedded(tc: ToolchainId) -> Option<LifecycleData> {
    let json = match tc {
        ToolchainId::Node => NODE,
        ToolchainId::Dotnet => DOTNET,
        ToolchainId::Python => PYTHON,
        _ => return None,
    };
    parse(json, tc)
}

/// Cache first, embedded snapshot second.
pub fn load(host: &dyn Host, tc: ToolchainId, cache_dir: Option<&Path>) -> Option<LifecycleData> {
    if let Some(dir) = cache_dir
        && let Some(text) = host.read_to_string(&dir.join(format!("{}.json", tc.id())))
        && let Some(d) = parse(&text, tc)
    {
        return Some(d);
    }
    embedded(tc)
}

/// Id of the release line a version belongs to: node `24`, dotnet `8.0`, python `3.12`.
pub fn line_id(tc: ToolchainId, version: &str) -> Option<String> {
    let v = version.trim();
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    let mut nums = v.split(['.', '-', '+', '_']);
    let major = nums.next()?;
    if major.is_empty() || !major.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    match tc {
        ToolchainId::Node => Some(major.to_string()),
        ToolchainId::Dotnet | ToolchainId::Python => {
            let minor = nums.next()?;
            if minor.is_empty() || !minor.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            Some(format!("{major}.{minor}"))
        }
        _ => None,
    }
}

/// Phase of a line on `today` (ISO date). Before the first span it is a preview.
pub fn phase_on(line: &ReleaseLine, today: &str) -> Phase {
    let Some(first) = line.phases.first() else {
        return Phase::Unknown;
    };
    if today < first.from.as_str() {
        return Phase::Preview;
    }
    line.phases
        .iter()
        .rfind(|s| s.from.as_str() <= today)
        .map(|s| s.phase)
        .unwrap_or(Phase::Unknown)
}

/// The date the line reaches end of life (start of its `eol` span), if it has one.
pub fn eol_date(line: &ReleaseLine) -> Option<String> {
    line.phases
        .iter()
        .find(|s| s.phase == Phase::Eol)
        .map(|s| s.from.clone())
}

/// ISO date (`YYYY-MM-DD`, UTC) for a Unix timestamp.
pub fn iso_date_from_unix(secs: u64) -> String {
    // Howard Hinnant's civil_from_days.
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Today's date (UTC) as an ISO string.
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso_date_from_unix(secs)
}

#[cfg(test)]
mod tests {
    use super::super::host::testutil::FakeHost;
    use super::*;
    use proptest::prelude::*;

    fn line(tc: ToolchainId, id: &str) -> ReleaseLine {
        embedded(tc)
            .unwrap()
            .lines
            .into_iter()
            .find(|l| l.id == id)
            .unwrap_or_else(|| panic!("no line {id}"))
    }

    #[test]
    fn embedded_snapshots_parse_and_record_their_date() {
        for tc in [ToolchainId::Node, ToolchainId::Dotnet, ToolchainId::Python] {
            let d = embedded(tc).unwrap();
            assert_eq!(d.toolchain, tc);
            assert_eq!(d.snapshot, "2026-11-21");
            assert!(!d.note.is_empty());
            assert!(d.lines.len() >= 7, "{tc:?}");
            for l in &d.lines {
                // Every span list is ordered and chained (each `to` is the next `from`).
                for w in l.phases.windows(2) {
                    assert_eq!(w[0].to.as_deref(), Some(w[1].from.as_str()), "{}", l.id);
                    assert!(w[0].from < w[1].from, "{}", l.id);
                }
            }
        }
        for tc in [
            ToolchainId::Java,
            ToolchainId::Go,
            ToolchainId::Rust,
            ToolchainId::Bun,
            ToolchainId::Deno,
        ] {
            assert!(embedded(tc).is_none());
        }
    }

    #[test]
    fn dotnet_8_is_eol_on_2026_11_10() {
        let l = line(ToolchainId::Dotnet, "8.0");
        assert_eq!(eol_date(&l).as_deref(), Some("2026-11-10"));
        assert_eq!(phase_on(&l, "2026-11-09"), Phase::Maintenance);
        assert_eq!(phase_on(&l, "2026-11-10"), Phase::Eol);
        assert_eq!(phase_on(&l, "2026-11-21"), Phase::Eol);
        assert_eq!(phase_on(&l, "2023-11-13"), Phase::Preview);
        assert_eq!(phase_on(&l, "2024-01-01"), Phase::Active);
        let ten = line(ToolchainId::Dotnet, "10.0");
        assert_eq!(phase_on(&ten, "2026-11-21"), Phase::Active);
        assert_eq!(eol_date(&ten).as_deref(), Some("2028-11-14"));
        let eleven = line(ToolchainId::Dotnet, "11.0");
        assert_eq!(phase_on(&eleven, "2026-11-21"), Phase::Preview);
        assert_eq!(eol_date(&eleven), None);
    }

    #[test]
    fn node_phases() {
        let l24 = line(ToolchainId::Node, "24");
        assert_eq!(phase_on(&l24, "2025-06-01"), Phase::Current);
        assert_eq!(phase_on(&l24, "2025-12-01"), Phase::Active);
        assert_eq!(phase_on(&l24, "2026-11-21"), Phase::Maintenance);
        assert_eq!(eol_date(&l24).as_deref(), Some("2028-04-30"));
        assert_eq!(l24.codename.as_deref(), Some("Krypton"));
        // An odd release never becomes an active LTS.
        let l25 = line(ToolchainId::Node, "25");
        assert!(l25.phases.iter().all(|s| s.phase != Phase::Active));
        assert_eq!(phase_on(&l25, "2026-11-21"), Phase::Eol);
        assert_eq!(
            phase_on(&line(ToolchainId::Node, "22"), "2026-11-21"),
            Phase::Maintenance
        );
    }

    #[test]
    fn python_phases() {
        let l = line(ToolchainId::Python, "3.12");
        assert_eq!(phase_on(&l, "2026-11-21"), Phase::Maintenance);
        assert_eq!(eol_date(&l).as_deref(), Some("2028-10-31"));
        assert_eq!(
            phase_on(&line(ToolchainId::Python, "3.10"), "2026-11-21"),
            Phase::Eol
        );
        assert_eq!(
            phase_on(&line(ToolchainId::Python, "3.14"), "2026-11-21"),
            Phase::Active
        );
    }

    #[test]
    fn phase_on_edge_cases() {
        let empty = ReleaseLine {
            id: "x".into(),
            label: "x".into(),
            codename: None,
            phases: vec![],
            latest: None,
        };
        assert_eq!(phase_on(&empty, "2026-01-01"), Phase::Unknown);
        assert_eq!(eol_date(&empty), None);
    }

    #[test]
    fn line_ids() {
        use ToolchainId::*;
        assert_eq!(line_id(Node, "v24.22.3").as_deref(), Some("24"));
        assert_eq!(line_id(Node, "24").as_deref(), Some("24"));
        assert_eq!(line_id(Dotnet, "8.0.21").as_deref(), Some("8.0"));
        assert_eq!(
            line_id(Dotnet, "10.0.100-preview.7.25380.108").as_deref(),
            Some("10.0")
        );
        assert_eq!(line_id(Python, "3.12.10").as_deref(), Some("3.12"));
        assert_eq!(line_id(Python, "3.14.0rc1").as_deref(), Some("3.14"));
        assert_eq!(line_id(Python, "3"), None);
        assert_eq!(line_id(Python, "x.y"), None);
        assert_eq!(line_id(Python, "3.x"), None);
        assert_eq!(line_id(Node, ""), None);
        assert_eq!(line_id(Go, "1.25.4"), None);
    }

    #[test]
    fn iso_dates_from_unix_time() {
        assert_eq!(iso_date_from_unix(0), "1970-01-01");
        assert_eq!(iso_date_from_unix(951_782_400), "2000-02-29");
        assert_eq!(iso_date_from_unix(1_700_000_000), "2023-11-14");
        assert_eq!(iso_date_from_unix(1_795_219_200), "2026-11-21");
        assert_eq!(iso_date_from_unix(4_102_444_799), "2099-12-31");
        let t = today();
        assert_eq!(t.len(), 10);
        assert!(t.as_str() >= "2026-01-01");
    }

    #[test]
    fn cache_beats_the_embedded_snapshot_and_bad_cache_falls_back() {
        let cache = Path::new(r"C:\rigg\cache\lifecycle");
        let custom = r#"{"toolchain":"node","snapshot":"2027-01-01","lines":[
            {"id":"99","label":"Node 99","codename":null,"phases":[],"latest":"99.0.0"}]}"#;
        let h = FakeHost::new().text(r"C:\rigg\cache\lifecycle\node.json", custom);
        let d = load(&h, ToolchainId::Node, Some(cache)).unwrap();
        assert_eq!(d.snapshot, "2027-01-01");
        assert_eq!(d.lines[0].id, "99");

        // Invalid JSON, wrong toolchain, and a missing file all fall back to the snapshot.
        let bad = FakeHost::new().text(r"C:\rigg\cache\lifecycle\node.json", "{nope");
        assert_eq!(
            load(&bad, ToolchainId::Node, Some(cache)).unwrap().snapshot,
            "2026-11-21"
        );
        let wrong = FakeHost::new().text(r"C:\rigg\cache\lifecycle\node.json", custom);
        assert_eq!(
            load(&wrong, ToolchainId::Python, Some(cache))
                .unwrap()
                .toolchain,
            ToolchainId::Python
        );
        assert_eq!(
            load(&FakeHost::new(), ToolchainId::Dotnet, Some(cache))
                .unwrap()
                .snapshot,
            "2026-11-21"
        );
        assert!(load(&FakeHost::new(), ToolchainId::Go, Some(cache)).is_none());
        assert!(load(&FakeHost::new(), ToolchainId::Node, None).is_some());
    }

    proptest! {
        #[test]
        fn nothing_panics_on_arbitrary_input(v in "\\PC{0,30}", d in "\\PC{0,12}", i in 0usize..8) {
            let tc = ToolchainId::ALL[i];
            let _ = line_id(tc, &v);
            for l in embedded(ToolchainId::Dotnet).unwrap().lines {
                let _ = phase_on(&l, &d);
            }
            let _ = parse(&v, tc);
        }

        #[test]
        fn iso_dates_are_well_formed(secs in 0u64..8_000_000_000) {
            let s = iso_date_from_unix(secs);
            prop_assert_eq!(s.len(), 10);
            let b = s.as_bytes();
            prop_assert!(b[4] == b'-' && b[7] == b'-');
            let m: u32 = s[5..7].parse().unwrap();
            let d: u32 = s[8..10].parse().unwrap();
            prop_assert!((1..=12).contains(&m) && (1..=31).contains(&d));
        }
    }
}
