//! Version comparison and small parsing helpers shared by the detectors.

use std::cmp::Ordering;

/// Split `10.0.0-preview.7` or `1.8.0_421` into numeric parts and the prerelease tail.
fn split(v: &str) -> (Vec<u64>, Option<&str>) {
    let v = v.trim();
    let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    let (core, pre) = match v.find(['-', '+']) {
        Some(i) => (&v[..i], Some(&v[i + 1..])),
        None => (v, None),
    };
    let parts = core
        .split(['.', '_'])
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .collect();
    (parts, pre)
}

/// Total order over version strings: numeric parts first, a prerelease sorts before the
/// release of the same number, and the raw strings break any remaining tie.
pub fn cmp_versions(a: &str, b: &str) -> Ordering {
    let (pa, prea) = split(a);
    let (pb, preb) = split(b);
    let n = pa.len().max(pb.len());
    for i in 0..n {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        match x.cmp(&y) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    match (prea, preb) {
        (None, Some(_)) => return Ordering::Greater,
        (Some(_), None) => return Ordering::Less,
        (Some(x), Some(y)) => match x.cmp(y) {
            Ordering::Equal => {}
            o => return o,
        },
        (None, None) => {}
    }
    a.cmp(b)
}

/// True for `10.0.0-preview.7...` and `-rc.1` style versions.
pub fn is_prerelease(v: &str) -> bool {
    split(v).1.is_some()
}

/// First `N(.N)+` run in `s` (`CPython3.14.7` gives `3.14.7`, `3.13-32` gives `3.13`).
pub fn first_dotted_number(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut dots = 0;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || (bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()))
            {
                if bytes[i] == b'.' {
                    dots += 1;
                }
                i += 1;
            }
            if dots > 0 {
                return Some(s[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn numeric_not_lexicographic() {
        assert_eq!(cmp_versions("10.0.401", "9.0.100"), Ordering::Greater);
        assert_eq!(cmp_versions("3.9.1", "3.12.0"), Ordering::Less);
        assert_eq!(cmp_versions("v24.1.0", "24.1.0"), Ordering::Greater); // raw tie-break only
        assert_eq!(cmp_versions("1.8.0_421", "1.8.0_9"), Ordering::Greater);
        assert_eq!(cmp_versions("8.0", "8.0.0"), Ordering::Less); // tie-break by raw string
    }

    #[test]
    fn prerelease_sorts_below_release() {
        assert_eq!(
            cmp_versions("10.0.100-preview.7.25380.108", "10.0.100"),
            Ordering::Less
        );
        assert_eq!(
            cmp_versions("10.0.100-rc.2", "10.0.100-preview.7"),
            Ordering::Greater
        );
        assert_eq!(
            cmp_versions("10.0.101-preview.1", "10.0.100"),
            Ordering::Greater
        );
        assert!(is_prerelease("10.0.0-preview.7"));
        assert!(!is_prerelease("10.0.0"));
    }

    #[test]
    fn dotted_number_extraction() {
        assert_eq!(
            first_dotted_number("Astral/CPython3.14.7").as_deref(),
            Some("3.14.7")
        );
        assert_eq!(first_dotted_number("3.12").as_deref(), Some("3.12"));
        assert_eq!(first_dotted_number("3.13-32").as_deref(), Some("3.13"));
        assert_eq!(
            first_dotted_number("PythonCore/3.11").as_deref(),
            Some("3.11")
        );
        assert_eq!(first_dotted_number("stable"), None);
        assert_eq!(first_dotted_number("12"), None);
        assert_eq!(first_dotted_number("1."), None);
        assert_eq!(first_dotted_number(""), None);
    }

    proptest! {
        #[test]
        fn cmp_is_antisymmetric_and_never_panics(a in "\\PC{0,24}", b in "\\PC{0,24}") {
            prop_assert_eq!(cmp_versions(&a, &b), cmp_versions(&b, &a).reverse());
            let _ = is_prerelease(&a);
            let _ = first_dotted_number(&a);
        }

        #[test]
        fn cmp_is_reflexive(a in "[0-9v._+a-z-]{0,20}") {
            prop_assert_eq!(cmp_versions(&a, &a), Ordering::Equal);
        }

        #[test]
        fn numeric_ordering_matches_integers(a in 0u64..2000, b in 0u64..2000) {
            let (x, y) = (format!("1.{a}.0"), format!("1.{b}.0"));
            prop_assert_eq!(cmp_versions(&x, &y), a.cmp(&b));
        }
    }
}
