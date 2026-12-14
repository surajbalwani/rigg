//! Node.js release index (`https://nodejs.org/dist/index.json`) and version specs.

use crate::{Error, Result};
use semver::Version;
use serde::Deserialize;

/// One entry of the Node.js release index.
#[derive(Debug, Clone, Deserialize)]
pub struct NodeRelease {
    /// Version with the leading `v`, e.g. `v22.11.0`.
    pub version: String,
    pub date: String,
    /// LTS codename, or `None` when the release is not LTS (`false` in the JSON).
    #[serde(default, deserialize_with = "lts_field")]
    pub lts: Option<String>,
    /// Artifact ids such as `win-x64-zip`.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub security: bool,
}

fn lts_field<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum V {
        Name(String),
        Flag(#[allow(dead_code)] bool),
    }
    Ok(match V::deserialize(d)? {
        V::Name(s) => Some(s),
        V::Flag(_) => None,
    })
}

impl NodeRelease {
    /// Version without the leading `v`.
    pub fn bare_version(&self) -> &str {
        self.version.strip_prefix('v').unwrap_or(&self.version)
    }

    fn semver(&self) -> Option<Version> {
        Version::parse(self.bare_version()).ok()
    }

    fn is_prerelease(&self) -> bool {
        self.semver().map(|v| !v.pre.is_empty()).unwrap_or(true)
    }

    pub fn has_file(&self, id: &str) -> bool {
        self.files.iter().any(|f| f == id)
    }
}

/// Parse the JSON body of `index.json`.
pub fn parse_index(json: &[u8]) -> Result<Vec<NodeRelease>> {
    serde_json::from_slice(json)
        .map_err(|e| Error::Install(format!("could not parse the Node.js release index: {e}")))
}

fn newest<'a>(it: impl Iterator<Item = &'a NodeRelease>) -> Option<&'a NodeRelease> {
    it.filter_map(|r| r.semver().map(|v| (v, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r)
}

/// Resolve a user spec against the index.
///
/// Accepted: `22.11.0` / `v22.11.0` (exact), `22` and `22.11` (newest matching),
/// `lts/*` (or `lts`), `lts/<codename>` (case-insensitive), `latest` / `current`, and
/// npm-style ranges (`>=20`, `^22.1`, `20 || 22`: the highest matching release).
/// Prereleases are only returned for an exact spec.
pub fn resolve_spec<'a>(spec: &str, index: &'a [NodeRelease]) -> Result<&'a NodeRelease> {
    let raw = spec.trim();
    let s = raw.to_ascii_lowercase();
    let fail = || Error::Resolve(format!("no Node.js release matches '{raw}'"));

    let stable = || index.iter().filter(|r| !r.is_prerelease());

    if s == "latest" || s == "current" || s == "node" {
        return newest(stable()).ok_or_else(fail);
    }
    if s == "lts" || s == "lts/*" {
        return newest(stable().filter(|r| r.lts.is_some())).ok_or_else(fail);
    }
    if let Some(name) = s.strip_prefix("lts/") {
        return newest(stable().filter(|r| {
            r.lts
                .as_deref()
                .is_some_and(|c| c.eq_ignore_ascii_case(name))
        }))
        .ok_or_else(fail);
    }

    let num = s.strip_prefix('v').unwrap_or(&s);
    let parts: Vec<&str> = num.split('.').collect();
    let numeric = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    match parts.as_slice() {
        [maj] if numeric(maj) => {
            let maj: u64 = maj.parse().map_err(|_| fail())?;
            newest(stable().filter(|r| r.semver().is_some_and(|v| v.major == maj))).ok_or_else(fail)
        }
        [maj, min] if numeric(maj) && numeric(min) => {
            let (maj, min): (u64, u64) = (
                maj.parse().map_err(|_| fail())?,
                min.parse().map_err(|_| fail())?,
            );
            newest(
                stable().filter(|r| r.semver().is_some_and(|v| v.major == maj && v.minor == min)),
            )
            .ok_or_else(fail)
        }
        _ => {
            // An npm-style range (`>=20`, `^22.1`, `20 || 22`): highest stable match.
            if Version::parse(num).is_err()
                && let Some(range) = crate::resolve::Range::parse(&s)
            {
                return newest(stable().filter(|r| r.semver().is_some_and(|v| range.matches(&v))))
                    .ok_or_else(fail);
            }
            // Exact (possibly a prerelease): compare as semver, then as text.
            let want = Version::parse(num).ok();
            index
                .iter()
                .find(|r| match (&want, r.semver()) {
                    (Some(w), Some(v)) => *w == v,
                    _ => r.bare_version() == num,
                })
                .ok_or_else(fail)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<NodeRelease> {
        parse_index(include_bytes!("fixtures/index.json")).unwrap()
    }

    fn v(spec: &str) -> String {
        resolve_spec(spec, &fixture()).unwrap().version.clone()
    }

    #[test]
    fn parses_lts_flag_and_name() {
        let idx = fixture();
        let a = idx.iter().find(|r| r.version == "v24.12.0").unwrap();
        assert_eq!(a.lts.as_deref(), Some("Krypton"));
        let b = idx.iter().find(|r| r.version == "v24.10.0").unwrap();
        assert_eq!(b.lts, None);
        assert!(a.has_file("win-x64-zip"));
    }

    #[test]
    fn exact_and_partial() {
        assert_eq!(v("22.11.0"), "v22.11.0");
        assert_eq!(v("v22.11.0"), "v22.11.0");
        assert_eq!(v("22"), "v22.12.0");
        assert_eq!(v("22.11"), "v22.11.0");
        assert_eq!(v("20.19"), "v20.19.6");
        assert_eq!(v("24"), "v24.12.0");
        assert!(resolve_spec("23", &fixture()).is_err());
        assert!(resolve_spec("22.99", &fixture()).is_err());
        assert!(resolve_spec("22.11.9", &fixture()).is_err());
        assert!(resolve_spec("banana", &fixture()).is_err());
    }

    #[test]
    fn ranges_pick_the_highest_matching_stable_release() {
        assert_eq!(v(">=20"), "v26.13.1");
        assert_eq!(v("^22.1"), "v22.12.0");
        assert_eq!(v("~20.19"), "v20.19.6");
        assert_eq!(v("22.x"), "v22.12.0");
        assert_eq!(v("20 || 22"), "v22.12.0");
        assert_eq!(v(">=18 <21"), "v20.19.6");
        assert_eq!(v("*"), "v26.13.1");
        assert!(resolve_spec(">=99", &fixture()).is_err());
        assert!(resolve_spec(">=", &fixture()).is_err());
        // Prereleases (the v27 alpha) are never picked by a range.
        assert_eq!(v(">=20.0.0"), "v26.13.1");
    }

    #[test]
    fn lts_and_latest() {
        assert_eq!(v("lts/*"), "v26.13.1");
        assert_eq!(v("lts/jod"), "v22.12.0");
        assert_eq!(v("LTS/Krypton"), "v24.12.0");
        assert_eq!(v("lts/iron"), "v20.19.6");
        assert!(resolve_spec("lts/nonesuch", &fixture()).is_err());
    }

    #[test]
    fn latest_skips_prereleases() {
        // The fixture starts with a v27 alpha entry; "latest" must not pick it.
        assert!(fixture()[0].version.contains("alpha"));
        assert_eq!(v("latest"), "v26.13.1");
        assert_eq!(v("current"), "v26.13.1");
        assert!(resolve_spec("27", &fixture()).is_err());
        // An exact prerelease spec still works.
        assert_eq!(v("27.0.0-alpha.0.1.1"), "v27.0.0-alpha.0.1.1");
    }

    // ---------------------------------------------------------------- more coverage

    fn rel(version: &str, lts: Option<&str>) -> NodeRelease {
        NodeRelease {
            version: version.to_string(),
            date: "2025-01-01".to_string(),
            lts: lts.map(str::to_string),
            files: vec![],
            security: false,
        }
    }

    fn pick<'a>(spec: &str, idx: &'a [NodeRelease]) -> Option<&'a str> {
        resolve_spec(spec, idx).ok().map(|r| r.version.as_str())
    }

    #[test]
    fn parse_index_reads_every_field() {
        let idx = parse_index(
            br#"[{"version":"v22.1.0","date":"2024-05-01","files":["win-x64-zip","linux-x64"],
                "npm":"10.0.0","v8":"12","lts":"Jod","security":true}]"#,
        )
        .unwrap();
        assert_eq!(idx.len(), 1);
        let r = &idx[0];
        assert_eq!(r.version, "v22.1.0");
        assert_eq!(r.date, "2024-05-01");
        assert_eq!(r.lts.as_deref(), Some("Jod"));
        assert!(r.security);
        assert!(r.has_file("win-x64-zip") && r.has_file("linux-x64"));
        assert!(!r.has_file("win-arm64-zip") && !r.has_file("win-x64"));
    }

    #[test]
    fn parse_index_defaults_optional_fields() {
        let idx = parse_index(br#"[{"version":"v1.0.0","date":"2020-01-01"}]"#).unwrap();
        assert_eq!(idx[0].lts, None);
        assert!(idx[0].files.is_empty());
        assert!(!idx[0].security);
    }

    #[test]
    fn lts_field_accepts_names_and_booleans() {
        let lts = |json: &str| {
            parse_index(format!(r#"[{{"version":"v1.0.0","date":"d","lts":{json}}}]"#).as_bytes())
                .map(|i| i[0].lts.clone())
        };
        assert_eq!(lts("false").unwrap(), None);
        assert_eq!(lts("true").unwrap(), None);
        assert_eq!(lts(r#""Iron""#).unwrap().as_deref(), Some("Iron"));
        assert_eq!(lts(r#""""#).unwrap().as_deref(), Some(""));
        assert!(lts("null").is_err());
        assert!(lts("5").is_err());
        assert!(lts("[]").is_err());
    }

    #[test]
    fn parse_index_rejects_malformed_input_with_an_install_error() {
        for bad in [
            &b""[..],
            b"not json",
            b"{}",
            b"[{}]",
            b"[{\"version\":1,\"date\":\"d\"}]",
            b"[{\"version\":\"v1.0.0\"}]",
            b"[1,2,3]",
            b"\xff\xfe",
            b"[{\"version\":\"v1.0.0\",\"date\":\"d\"",
        ] {
            let err = parse_index(bad).unwrap_err();
            assert!(matches!(err, Error::Install(_)), "{bad:?}: {err}");
            assert!(err.to_string().contains("release index"), "{err}");
        }
        assert!(parse_index(b"[]").unwrap().is_empty());
    }

    #[test]
    fn bare_version_strips_one_leading_v() {
        assert_eq!(rel("v22.1.0", None).bare_version(), "22.1.0");
        assert_eq!(rel("22.1.0", None).bare_version(), "22.1.0");
        assert_eq!(rel("vv1", None).bare_version(), "v1");
        assert_eq!(rel("", None).bare_version(), "");
    }

    #[test]
    fn unparsable_versions_are_never_stable() {
        let idx = vec![rel("vnext", None), rel("v1.2.3", None)];
        assert_eq!(pick("latest", &idx), Some("v1.2.3"));
        assert_eq!(pick("1", &idx), Some("v1.2.3"));
        // ...but an exact text match still finds them.
        assert_eq!(pick("vnext", &idx), Some("vnext"));
        assert_eq!(pick("next", &idx), Some("vnext"));
    }

    #[test]
    fn empty_index_resolves_nothing() {
        for spec in [
            "latest", "lts/*", "lts/jod", "22", "22.1", "22.1.0", "", "x",
        ] {
            let err = resolve_spec(spec, &[]).unwrap_err();
            assert!(matches!(err, Error::Resolve(_)), "{spec}: {err}");
        }
    }

    #[test]
    fn error_message_names_the_spec_as_typed() {
        let err = resolve_spec("  Banana ", &fixture()).unwrap_err();
        assert_eq!(err.to_string(), "no Node.js release matches 'Banana'");
    }

    #[test]
    fn specs_are_trimmed_and_case_insensitive() {
        assert_eq!(v("  22  "), "v22.12.0");
        assert_eq!(v("LATEST"), "v26.13.1");
        assert_eq!(v("Current"), "v26.13.1");
        assert_eq!(v("node"), "v26.13.1");
        assert_eq!(v("LTS"), "v26.13.1");
        assert_eq!(v("lts"), "v26.13.1");
        assert_eq!(v("V22.11.0"), "v22.11.0");
        assert_eq!(v("lts/JOD"), "v22.12.0");
    }

    #[test]
    fn lts_star_ignores_non_lts_and_prerelease_entries() {
        let idx = vec![
            rel("v25.0.0", None),
            rel("v24.1.0-rc.1", Some("Krypton")),
            rel("v24.0.0", Some("Krypton")),
            rel("v22.0.0", Some("Jod")),
        ];
        assert_eq!(pick("lts/*", &idx), Some("v24.0.0"));
        assert_eq!(pick("lts/krypton", &idx), Some("v24.0.0"));
        assert_eq!(pick("latest", &idx), Some("v25.0.0"));
        let no_lts = vec![rel("v25.0.0", None)];
        assert_eq!(pick("lts/*", &no_lts), None);
        assert_eq!(pick("lts", &no_lts), None);
    }

    #[test]
    fn codename_matching_is_exact_not_prefix() {
        let idx = vec![rel("v24.0.0", Some("Krypton"))];
        assert_eq!(pick("lts/krypto", &idx), None);
        assert_eq!(pick("lts/kryptonx", &idx), None);
        assert_eq!(pick("lts/", &idx), None);
        assert_eq!(pick("lts/*/x", &idx), None);
    }

    #[test]
    fn partial_specs_pick_the_newest_not_the_first_listed() {
        // The index is newest-first in practice, but resolution must not rely on it.
        let idx = vec![
            rel("v22.1.0", None),
            rel("v22.10.0", None),
            rel("v22.2.0", None),
            rel("v22.10.1", None),
        ];
        assert_eq!(pick("22", &idx), Some("v22.10.1"));
        assert_eq!(pick("22.10", &idx), Some("v22.10.1"));
        assert_eq!(pick("22.2", &idx), Some("v22.2.0"));
        assert_eq!(pick("22.1", &idx), Some("v22.1.0"));
    }

    #[test]
    fn prereleases_only_come_back_for_exact_specs() {
        let idx = vec![
            rel("v23.0.0-rc.2", None),
            rel("v23.0.0-rc.10", None),
            rel("v22.5.0", None),
        ];
        for spec in ["23", "23.0", "latest", "lts/*", "current"] {
            assert!(
                pick(spec, &idx).is_none_or(|v| !v.contains('-')),
                "{spec} must not yield a prerelease"
            );
        }
        assert_eq!(pick("23.0.0-rc.10", &idx), Some("v23.0.0-rc.10"));
        assert_eq!(pick("v23.0.0-rc.2", &idx), Some("v23.0.0-rc.2"));
        assert_eq!(pick("23.0.0", &idx), None, "rc is not the release");
        assert_eq!(pick("23.0.0-rc.3", &idx), None);
    }

    #[test]
    fn malformed_specs_are_resolve_errors_not_panics() {
        let idx = fixture();
        for spec in [
            "",
            " ",
            ".",
            "..",
            "...",
            "22.",
            ".22",
            "22..1",
            "22.x",
            "x.22",
            "22.11.x",
            "1.2.3.4",
            "-1",
            "22.-1",
            "+22",
            "v",
            "vv22",
            "lts/\u{0}",
            "\u{0}",
            "\u{1F600}",
            "99999999999999999999999",
            "99999999999999999999999.1",
            "22.99999999999999999999999",
            "22.11.0+build",
            "22.11.0 ",
            "22.11.0-",
        ] {
            let _ = resolve_spec(spec, &idx); // must not panic
        }
        for bad in ["22.", ".22", "22..1", "1.2.3.4", "-1", "v", "vv22", "+22"] {
            assert!(resolve_spec(bad, &idx).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn leading_zeros_in_partial_specs_match_the_number() {
        assert_eq!(v("022"), "v22.12.0");
        assert_eq!(v("22.011"), "v22.11.0");
    }

    #[test]
    fn exact_spec_matches_semver_equality() {
        let idx = vec![rel("v1.2.3", None), rel("v1.2.4", None)];
        assert_eq!(pick("1.2.3", &idx), Some("v1.2.3"));
        assert_eq!(pick("v1.2.4", &idx), Some("v1.2.4"));
        assert_eq!(pick("1.2.5", &idx), None);
    }

    #[test]
    fn index_entries_with_duplicate_versions_resolve_to_one_of_them() {
        let idx = vec![rel("v1.0.0", None), rel("v1.0.0", Some("Dup"))];
        assert_eq!(pick("1", &idx), Some("v1.0.0"));
        assert_eq!(pick("1.0.0", &idx), Some("v1.0.0"));
    }

    #[test]
    fn fixture_resolution_never_returns_something_outside_the_index() {
        let idx = fixture();
        for spec in ["latest", "lts/*", "lts/jod", "24", "22.12", "20.19.6", "20"] {
            let r = resolve_spec(spec, &idx).unwrap();
            assert!(idx.iter().any(|x| std::ptr::eq(x, r)), "{spec}");
        }
    }

    /// Cheap deterministic fuzz: random specs never panic and, when they resolve, the answer is
    /// in the index and not a prerelease unless the spec spells the prerelease out.
    #[test]
    fn random_specs_never_panic() {
        let idx = fixture();
        let alphabet: Vec<char> = "0123456789.vVlts/*-+ abcdexyz\u{e9}".chars().collect();
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        for _ in 0..3000 {
            let mut s = String::new();
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let len = (x % 12) as usize;
            for _ in 0..len {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                s.push(alphabet[(x % alphabet.len() as u64) as usize]);
            }
            if let Ok(r) = resolve_spec(&s, &idx) {
                assert!(idx.iter().any(|i| std::ptr::eq(i, r)), "{s:?}");
                if r.version.contains('-') {
                    assert!(
                        s.contains('-'),
                        "{s:?} resolved to prerelease {}",
                        r.version
                    );
                }
            }
        }
    }
}
