//! Property tests for the parsing and matching code in `rigg_core::install`, written against
//! its public API (rigg-core's own unit tests cover the same code with fixed cases).

use proptest::prelude::*;
use rigg_core::install::extract::safe_relative;
use rigg_core::install::index::parse_index;
use rigg_core::install::verify::{expected_hash, parse_shasums, sha256_hex, verify_node_signature};
use rigg_core::install::{NodeRelease, resolve_spec};
use semver::Version;

const SUMS: &[u8] = include_bytes!("../../rigg-core/src/install/fixtures/SHASUMS256.txt");
const SIG: &[u8] = include_bytes!("../../rigg-core/src/install/fixtures/SHASUMS256.txt.sig");

#[derive(Debug, Clone)]
struct Rel {
    major: u64,
    minor: u64,
    patch: u64,
    pre: bool,
    lts: Option<String>,
}

impl Rel {
    fn version(&self) -> String {
        let pre = if self.pre { "-rc.1" } else { "" };
        format!("v{}.{}.{}{pre}", self.major, self.minor, self.patch)
    }
}

fn rel_strategy() -> impl Strategy<Value = Rel> {
    (
        1u64..30,
        0u64..6,
        0u64..6,
        any::<bool>(),
        prop::option::of(prop::sample::select(vec![
            "Argon", "Boron", "Carbon", "Dubnium",
        ])),
    )
        .prop_map(|(major, minor, patch, pre, lts)| Rel {
            major,
            minor,
            patch,
            pre,
            // Prereleases are never LTS in the real index.
            lts: if pre { None } else { lts.map(str::to_string) },
        })
}

fn index_of(rels: &[Rel]) -> Vec<NodeRelease> {
    let json: Vec<String> = rels
        .iter()
        .map(|r| {
            let lts = match &r.lts {
                Some(n) => format!("\"{n}\""),
                None => "false".to_string(),
            };
            format!(
                r#"{{"version":"{}","date":"2025-01-01","files":["win-x64-zip"],"lts":{lts}}}"#,
                r.version()
            )
        })
        .collect();
    parse_index(format!("[{}]", json.join(",")).as_bytes()).unwrap()
}

fn ver(r: &NodeRelease) -> Version {
    Version::parse(r.bare_version()).unwrap()
}

/// Mirror of the reserved-name rule, for filtering generated names.
fn is_device_name(p: &str) -> bool {
    let stem = p.split('.').next().unwrap_or(p).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

proptest! {
    #[test]
    fn major_spec_returns_the_newest_stable_of_that_major(
        rels in prop::collection::vec(rel_strategy(), 1..40),
        major in 1u64..30,
    ) {
        let idx = index_of(&rels);
        let want = idx
            .iter()
            .filter(|r| ver(r).major == major && ver(r).pre.is_empty())
            .map(ver)
            .max();
        match resolve_spec(&major.to_string(), &idx) {
            Ok(r) => {
                prop_assert!(idx.iter().any(|x| std::ptr::eq(x, r)), "result is in the index");
                prop_assert_eq!(ver(r).major, major);
                prop_assert!(ver(r).pre.is_empty());
                prop_assert_eq!(Some(ver(r)), want);
            }
            Err(_) => prop_assert!(want.is_none()),
        }
    }

    #[test]
    fn minor_spec_matches_major_and_minor_and_is_newest(
        rels in prop::collection::vec(rel_strategy(), 1..40),
        major in 1u64..30,
        minor in 0u64..6,
    ) {
        let idx = index_of(&rels);
        let want = idx
            .iter()
            .filter(|r| {
                let v = ver(r);
                v.major == major && v.minor == minor && v.pre.is_empty()
            })
            .map(ver)
            .max();
        match resolve_spec(&format!("{major}.{minor}"), &idx) {
            Ok(r) => {
                prop_assert!(idx.iter().any(|x| std::ptr::eq(x, r)));
                prop_assert_eq!((ver(r).major, ver(r).minor), (major, minor));
                prop_assert_eq!(Some(ver(r)), want);
            }
            Err(_) => prop_assert!(want.is_none()),
        }
    }

    #[test]
    fn lts_star_is_always_a_stable_lts_release_and_the_newest_one(
        rels in prop::collection::vec(rel_strategy(), 1..40),
    ) {
        let idx = index_of(&rels);
        let want = idx
            .iter()
            .filter(|r| r.lts.is_some() && ver(r).pre.is_empty())
            .map(ver)
            .max();
        for spec in ["lts/*", "LTS/*", "lts"] {
            match resolve_spec(spec, &idx) {
                Ok(r) => {
                    prop_assert!(r.lts.is_some());
                    prop_assert!(ver(r).pre.is_empty());
                    prop_assert_eq!(Some(ver(r)), want.clone());
                }
                Err(_) => prop_assert!(want.is_none()),
            }
        }
    }

    #[test]
    fn lts_codename_resolves_within_that_codename(
        rels in prop::collection::vec(rel_strategy(), 1..40),
        name in prop::sample::select(vec!["argon", "BORON", "Carbon", "dubnium", "nonesuch"]),
    ) {
        let idx = index_of(&rels);
        if let Ok(r) = resolve_spec(&format!("lts/{name}"), &idx) {
            prop_assert!(r.lts.as_deref().unwrap().eq_ignore_ascii_case(name));
            prop_assert!(ver(r).pre.is_empty());
        }
    }

    #[test]
    fn latest_is_never_a_prerelease_and_is_the_maximum(
        rels in prop::collection::vec(rel_strategy(), 1..40),
    ) {
        let idx = index_of(&rels);
        let want = idx.iter().filter(|r| ver(r).pre.is_empty()).map(ver).max();
        for spec in ["latest", "current", "node"] {
            match resolve_spec(spec, &idx) {
                Ok(r) => prop_assert_eq!(Some(ver(r)), want.clone()),
                Err(_) => prop_assert!(want.is_none()),
            }
        }
    }

    #[test]
    fn exact_specs_return_exactly_that_version_prereleases_included(
        rels in prop::collection::vec(rel_strategy(), 1..30),
        pick in any::<prop::sample::Index>(),
        with_v in any::<bool>(),
    ) {
        let idx = index_of(&rels);
        let target = &idx[pick.index(idx.len())];
        let spec = if with_v { target.version.clone() } else { target.bare_version().to_string() };
        let r = resolve_spec(&spec, &idx).unwrap();
        prop_assert_eq!(ver(r), ver(target));
    }

    #[test]
    fn prereleases_only_come_back_for_exact_specs(
        rels in prop::collection::vec(rel_strategy(), 1..40),
        major in 1u64..30,
        minor in 0u64..6,
    ) {
        let idx = index_of(&rels);
        for spec in [
            "latest".to_string(),
            "lts/*".to_string(),
            major.to_string(),
            format!("{major}.{minor}"),
        ] {
            if let Ok(r) = resolve_spec(&spec, &idx) {
                prop_assert!(ver(r).pre.is_empty(), "{spec} gave {}", r.version);
            }
        }
    }

    #[test]
    fn arbitrary_specs_never_panic_and_stay_in_the_index(
        rels in prop::collection::vec(rel_strategy(), 0..20),
        spec in ".{0,24}",
    ) {
        let idx = index_of(&rels);
        if let Ok(r) = resolve_spec(&spec, &idx) {
            prop_assert!(idx.iter().any(|x| std::ptr::eq(x, r)));
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic_the_index_parser(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let _ = parse_index(&bytes);
    }

    // ------------------------------------------------------------ SHASUMS

    #[test]
    fn arbitrary_text_never_panics_the_shasums_parser(text in ".{0,300}") {
        for (hash, name) in parse_shasums(&text) {
            prop_assert_eq!(hash.len(), 64);
            prop_assert!(hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            prop_assert!(!name.is_empty() && !name.starts_with('*'));
        }
        let _ = expected_hash(&text, "node-v1-win-x64.zip");
    }

    #[test]
    fn well_formed_lines_round_trip(
        hash in "[0-9a-fA-F]{64}",
        name in "[A-Za-z0-9._-]{1,30}",
        binary in any::<bool>(),
        crlf in any::<bool>(),
    ) {
        let star = if binary { "*" } else { "" };
        let eol = if crlf { "\r\n" } else { "\n" };
        let text = format!("{hash}  {star}{name}{eol}");
        let got = parse_shasums(&text);
        prop_assert_eq!(got, vec![(hash.to_ascii_lowercase(), name.clone())]);
        prop_assert_eq!(expected_hash(&text, &name).unwrap(), hash.to_ascii_lowercase());
    }

    #[test]
    fn wrong_length_hashes_are_never_accepted(len in 0usize..130, name in "[a-z]{1,10}") {
        prop_assume!(len != 64);
        let text = format!("{}  {name}\n", "a".repeat(len));
        prop_assert!(parse_shasums(&text).is_empty());
    }

    #[test]
    fn sha256_hex_is_64_lowercase_hex(data in prop::collection::vec(any::<u8>(), 0..300)) {
        let h = sha256_hex(&data);
        prop_assert_eq!(h.len(), 64);
        prop_assert!(h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    // ------------------------------------------------------------ signatures

    #[test]
    fn random_signature_bytes_never_panic_or_verify(sig in prop::collection::vec(any::<u8>(), 0..400)) {
        prop_assert!(verify_node_signature(SUMS, &sig).is_err());
    }

    // ------------------------------------------------------------ zip paths

    #[test]
    fn safe_relative_never_yields_an_escaping_path(name in ".{0,40}") {
        if let Some(p) = safe_relative(&name) {
            prop_assert!(p.is_relative());
            prop_assert!(!p.has_root());
            for c in p.components() {
                prop_assert!(matches!(c, std::path::Component::Normal(_)), "{p:?} from {name:?}");
            }
            prop_assert!(!p.to_string_lossy().contains(':'));
        }
    }

    #[test]
    fn dot_dot_segments_are_always_refused(
        before in "[a-z]{0,5}(/[a-z]{1,5}){0,2}",
        after in "[a-z]{1,5}(/[a-z]{1,5}){0,2}",
        sep in prop::sample::select(vec!["/", "\\"]),
    ) {
        let name = if before.is_empty() {
            format!("..{sep}{after}")
        } else {
            format!("{before}{sep}..{sep}{after}")
        };
        prop_assert_eq!(safe_relative(&name), None, "{}", name);
    }

    #[test]
    fn absolute_drive_and_unc_names_are_always_refused(
        rest in "[a-z]{1,8}(/[a-z]{1,8}){0,3}",
        drive in "[A-Za-z]",
        sep in prop::sample::select(vec!["/", "\\"]),
    ) {
        for name in [
            format!("{sep}{rest}"),
            format!("{drive}:{sep}{rest}"),
            format!("{drive}:{rest}"),
            format!("{sep}{sep}{rest}"),
        ] {
            prop_assert_eq!(safe_relative(&name), None, "{}", name);
        }
    }

    #[test]
    fn windows_device_names_are_refused_in_any_component(
        dev in prop::sample::select(vec![
            "con", "prn", "aux", "nul", "com1", "com9", "lpt1", "lpt9",
        ]),
        upper in prop::collection::vec(any::<bool>(), 4),
        ext in prop::option::of("[a-z]{1,3}"),
        before in prop::collection::vec("[a-z]{1,5}", 0..3),
        after in prop::collection::vec("[a-z]{1,5}", 0..3),
    ) {
        let name: String = dev
            .chars()
            .enumerate()
            .map(|(i, c)| if upper[i % 4] { c.to_ascii_uppercase() } else { c })
            .collect();
        let comp = match ext {
            Some(e) => format!("{name}.{e}"),
            None => name,
        };
        let mut all = before;
        all.push(comp);
        all.extend(after);
        prop_assert_eq!(safe_relative(&all.join("/")), None);
    }

    #[test]
    fn plain_names_map_to_the_same_path_with_either_separator(
        parts in prop::collection::vec("[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,8}", 1..5),
    ) {
        prop_assume!(parts.iter().all(|p| p != ".." && p != "."));
        // Names Windows treats specially are refused on purpose (see the next property).
        prop_assume!(parts.iter().all(|p| !p.ends_with('.') && !is_device_name(p)));
        let fwd = safe_relative(&parts.join("/"));
        let back = safe_relative(&parts.join("\\"));
        prop_assert!(fwd.is_some());
        prop_assert_eq!(fwd.clone(), back);
        prop_assert_eq!(fwd.unwrap().components().count(), parts.len());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn any_single_byte_change_to_the_signed_sums_is_detected(i in 0..SUMS.len(), flip in 1u8..=255) {
        let mut bad = SUMS.to_vec();
        bad[i] ^= flip;
        prop_assert!(verify_node_signature(&bad, SIG).is_err());
    }
}

#[test]
fn the_genuine_signature_verifies() {
    assert!(verify_node_signature(SUMS, SIG).is_ok());
}
