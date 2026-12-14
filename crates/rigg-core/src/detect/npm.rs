//! Parsing of npm's JSON output and small version-string helpers.

use super::PackageUpdate;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmPackage {
    pub name: String,
    pub version: Option<String>,
}

/// Parse `npm ls -g --depth=0 --json`. Bad or empty JSON yields no packages.
pub fn parse_ls(json: &str) -> Vec<NpmPackage> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(deps) = v.get("dependencies").and_then(Value::as_object) else {
        return Vec::new();
    };
    deps.iter()
        .map(|(name, info)| NpmPackage {
            name: name.clone(),
            version: info
                .get("version")
                .and_then(Value::as_str)
                .map(clean_version)
                .filter(|s| !s.is_empty()),
        })
        .collect()
}

/// Parse `npm outdated -g --json`; only entries where latest != current.
pub fn parse_outdated(json: &str) -> Vec<PackageUpdate> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(map) = v.as_object() else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(name, info)| {
            // npm may emit an array of entries per package in some cases.
            let info = match info.as_array() {
                Some(arr) => arr.first()?,
                None => info,
            };
            let current = clean_version(info.get("current")?.as_str()?);
            let latest = clean_version(info.get("latest")?.as_str()?);
            (!current.is_empty() && !latest.is_empty() && current != latest).then(|| {
                PackageUpdate {
                    package: name.clone(),
                    current,
                    latest,
                }
            })
        })
        .collect()
}

/// Trim whitespace and a leading `v`.
pub fn clean_version(s: &str) -> String {
    let s = s.trim();
    s.strip_prefix('v').unwrap_or(s).to_string()
}

/// Version from `<tool> --version` output.
pub fn parse_version_output(bin: &str, out: &str) -> Option<String> {
    let first = out.lines().map(str::trim).find(|l| !l.is_empty())?;
    let token = if bin == "deno" {
        first.split_whitespace().nth(1)?
    } else {
        first.split_whitespace().next()?
    };
    let v = clean_version(token);
    (!v.is_empty()).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ls_basic() {
        let j = r#"{"name":"lib","dependencies":{
            "@angular/cli":{"version":"19.0.1","overridden":false},
            "playwright":{"version":"1.50.0"},
            "weird":{}}}"#;
        let p = parse_ls(j);
        assert_eq!(p.len(), 3);
        assert!(p.contains(&NpmPackage {
            name: "@angular/cli".into(),
            version: Some("19.0.1".into())
        }));
        assert!(p.contains(&NpmPackage {
            name: "weird".into(),
            version: None
        }));
    }

    #[test]
    fn ls_empty_and_garbage() {
        assert!(parse_ls("{}").is_empty());
        assert!(parse_ls("").is_empty());
        assert!(parse_ls("not json").is_empty());
        assert!(parse_ls(r#"{"dependencies":[]}"#).is_empty());
    }

    #[test]
    fn outdated_basic() {
        let j = r#"{
          "vercel":{"current":"39.0.0","wanted":"39.0.0","latest":"40.1.0","dependent":"global","location":"x"},
          "same":{"current":"1.0.0","wanted":"1.0.0","latest":"1.0.0"},
          "typescript":{"current":"5.0.0","latest":"5.9.0"},
          "nolatest":{"current":"1.0.0"}
        }"#;
        let u = parse_outdated(j);
        assert_eq!(
            u,
            vec![
                PackageUpdate {
                    package: "typescript".into(),
                    current: "5.0.0".into(),
                    latest: "5.9.0".into()
                },
                PackageUpdate {
                    package: "vercel".into(),
                    current: "39.0.0".into(),
                    latest: "40.1.0".into()
                },
            ]
        );
    }

    #[test]
    fn outdated_empty() {
        assert!(parse_outdated("{}").is_empty());
        assert!(parse_outdated("").is_empty());
        assert!(parse_outdated("[]").is_empty());
    }

    #[test]
    fn version_outputs() {
        assert_eq!(
            parse_version_output("node", "v26.13.1\n").as_deref(),
            Some("26.13.1")
        );
        assert_eq!(
            parse_version_output("npm", "11.0.0\r\n").as_deref(),
            Some("11.0.0")
        );
        assert_eq!(
            parse_version_output(
                "deno",
                "deno 2.5.1 (stable, release, x86_64-pc-windows-msvc)\nv8 13.0\ntypescript 5.9\n"
            )
            .as_deref(),
            Some("2.5.1")
        );
        assert_eq!(
            parse_version_output("bun", "1.2.3").as_deref(),
            Some("1.2.3")
        );
        assert_eq!(parse_version_output("node", "  \n"), None);
        assert_eq!(parse_version_output("deno", "deno"), None);
    }

    #[test]
    fn leading_v() {
        assert_eq!(clean_version("v1.2.3"), "1.2.3");
        assert_eq!(clean_version(" 1.2.3 "), "1.2.3");
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use proptest::prelude::*;

    #[test]
    fn ls_ignores_nested_dependencies_and_odd_entries() {
        let j = r#"{"dependencies":{
            "a":{"version":"1.0.0","dependencies":{"inner":{"version":"9.9.9"}}},
            "b":{"version":2},
            "c":{"version":""},
            "d":{"version":"  v3.1.4 "},
            "e":"just a string",
            "f":null,
            "g":[],
            "日本":{"version":"1.0.0"},
            "@scope/pkg":{"version":"0.0.1"}
        }}"#;
        let p = parse_ls(j);
        let get = |n: &str| p.iter().find(|x| x.name == n).unwrap();
        assert_eq!(p.len(), 9, "only top-level names: {p:?}");
        assert!(p.iter().all(|x| x.name != "inner"));
        assert_eq!(get("a").version.as_deref(), Some("1.0.0"));
        assert_eq!(get("b").version, None, "numeric version is ignored");
        assert_eq!(get("c").version, None, "empty version is ignored");
        assert_eq!(get("d").version.as_deref(), Some("3.1.4"));
        assert_eq!(get("e").version, None);
        assert_eq!(get("f").version, None);
        assert_eq!(get("g").version, None);
        assert_eq!(get("\u{65e5}\u{672c}").version.as_deref(), Some("1.0.0"));
        assert_eq!(get("@scope/pkg").version.as_deref(), Some("0.0.1"));
    }

    #[test]
    fn ls_error_documents_and_other_shapes_are_empty() {
        for j in [
            r#"{"error":{"code":"ELSPROBLEMS","summary":"x"}}"#,
            r#"{"name":"lib"}"#,
            r#"{"dependencies":null}"#,
            r#"{"dependencies":"x"}"#,
            "null",
            "[]",
            "3",
            "\"str\"",
            "{",
            "\u{feff}",
            "   ",
        ] {
            assert!(parse_ls(j).is_empty(), "{j:?}");
        }
        // Exit-code-1 `npm ls` output with a `problems` array still yields the packages.
        let j = r#"{"problems":["extraneous: x"],"dependencies":{"x":{"version":"1.0.0","extraneous":true}}}"#;
        assert_eq!(parse_ls(j).len(), 1);
    }

    #[test]
    fn ls_handles_a_thousand_packages() {
        let deps: Vec<String> = (0..1000)
            .map(|i| format!(r#""pkg-{i}":{{"version":"{i}.0.0"}}"#))
            .collect();
        let j = format!(r#"{{"dependencies":{{{}}}}}"#, deps.join(","));
        let p = parse_ls(&j);
        assert_eq!(p.len(), 1000);
        assert!(
            p.iter()
                .any(|x| x.name == "pkg-999" && x.version.as_deref() == Some("999.0.0"))
        );
    }

    #[test]
    fn ls_duplicate_keys_keep_the_last() {
        let j = r#"{"dependencies":{"x":{"version":"1.0.0"},"x":{"version":"2.0.0"}}}"#;
        let p = parse_ls(j);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].version.as_deref(), Some("2.0.0"));
    }

    #[test]
    fn outdated_array_entries_and_odd_shapes() {
        let j = r#"{
          "arr":[{"current":"1.0.0","latest":"2.0.0"},{"current":"1.0.0","latest":"3.0.0"}],
          "emptyarr":[],
          "vprefix":{"current":"v1.0.0","latest":"1.0.0"},
          "spaced":{"current":" 1.0.0 ","latest":" v1.1.0"},
          "numbers":{"current":1,"latest":2},
          "nullcur":{"current":null,"latest":"2.0.0"},
          "emptycur":{"current":"","latest":"2.0.0"},
          "emptylatest":{"current":"1.0.0","latest":" "},
          "str":"x",
          "nul":null
        }"#;
        let u = parse_outdated(j);
        let names: Vec<&str> = u.iter().map(|x| x.package.as_str()).collect();
        assert_eq!(names, ["arr", "spaced"]);
        assert_eq!(u[0].latest, "2.0.0", "first array entry is used");
        assert_eq!(u[1].current, "1.0.0");
        assert_eq!(u[1].latest, "1.1.0");
    }

    #[test]
    fn outdated_non_objects_are_empty() {
        for j in ["null", "[]", "3", "\"x\"", "{", "", "  "] {
            assert!(parse_outdated(j).is_empty(), "{j:?}");
        }
    }

    #[test]
    fn clean_version_table() {
        for (raw, want) in [
            ("", ""),
            ("   ", ""),
            ("v", ""),
            ("V1.0.0", "V1.0.0"),
            ("v1.0.0", "1.0.0"),
            (" v1.0.0\r\n", "1.0.0"),
            ("vv1", "v1"),
            ("1.0.0-beta.1+build", "1.0.0-beta.1+build"),
            ("\u{65e5}\u{672c}", "\u{65e5}\u{672c}"),
        ] {
            assert_eq!(clean_version(raw), want, "{raw:?}");
        }
    }

    #[test]
    fn version_output_forms() {
        let cases: [(&str, &str, Option<&str>); 11] = [
            ("node", "\n\n  v22.1.0  \n", Some("22.1.0")),
            ("node", "v22.1.0\r\nsecond line\r\n", Some("22.1.0")),
            ("npm", "10.9.0 extra tokens", Some("10.9.0")),
            ("bun", "1.2.3\n", Some("1.2.3")),
            ("deno", "deno 2.5.1 (stable)\n", Some("2.5.1")),
            ("deno", "\r\n\r\ndeno 1.0.0\r\n", Some("1.0.0")),
            ("deno", "2.5.1", None),
            ("deno", "", None),
            ("node", "", None),
            ("node", "v", None),
            ("node", "   \r\n \t \n", None),
        ];
        for (bin, out, want) in cases {
            assert_eq!(
                parse_version_output(bin, out).as_deref(),
                want,
                "{bin} {out:?}"
            );
        }
    }

    fn json_value() -> impl Strategy<Value = serde_json::Value> {
        let leaf = prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::from),
            any::<i64>().prop_map(serde_json::Value::from),
            "[ -~]{0,8}".prop_map(serde_json::Value::from),
        ];
        leaf.prop_recursive(4, 40, 5, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::Array),
                prop::collection::vec(
                    (
                        prop_oneof![
                            Just("dependencies".to_string()),
                            Just("version".to_string()),
                            Just("current".to_string()),
                            Just("latest".to_string()),
                            "[a-z@/]{1,6}",
                        ],
                        inner
                    ),
                    0..5
                )
                .prop_map(|kv| serde_json::Value::Object(kv.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn parsers_never_panic_on_arbitrary_text(s in any::<String>(), bin in any::<String>()) {
            let _ = parse_ls(&s);
            let _ = parse_outdated(&s);
            let _ = parse_version_output(&bin, &s);
            let _ = clean_version(&s);
        }

        #[test]
        fn parsers_never_panic_on_arbitrary_json(v in json_value()) {
            let s = v.to_string();
            let _ = parse_ls(&s);
            let _ = parse_outdated(&s);
            // Pretty-printed and with a UTF-8 BOM / CRLF too.
            let _ = parse_ls(&serde_json::to_string_pretty(&v).unwrap().replace('\n', "\r\n"));
            let _ = parse_outdated(&format!("\u{feff}{s}"));
        }

        #[test]
        fn ls_lists_every_top_level_dependency(
            deps in prop::collection::btree_map(
                "[A-Za-z@/_.-][A-Za-z0-9@/_.-]{0,10}",
                prop::option::of("v?[0-9]{1,2}\\.[0-9]{1,2}\\.[0-9]{1,2}"),
                0..8,
            )
        ) {
            let obj: serde_json::Map<String, serde_json::Value> = deps
                .iter()
                .map(|(k, v)| {
                    let info = match v {
                        Some(v) => serde_json::json!({"version": v}),
                        None => serde_json::json!({}),
                    };
                    (k.clone(), info)
                })
                .collect();
            let j = serde_json::json!({"name": "x", "dependencies": obj}).to_string();
            let got = parse_ls(&j);
            prop_assert_eq!(got.len(), deps.len());
            for p in got {
                let want = deps[&p.name].as_deref().map(|v| v.strip_prefix('v').unwrap_or(v).to_string());
                prop_assert_eq!(p.version, want);
            }
        }

        #[test]
        fn outdated_only_reports_real_differences(
            entries in prop::collection::btree_map(
                "[a-z][a-z0-9-]{0,8}",
                (prop::option::of("[0-9]\\.[0-9]\\.[0-9]"), prop::option::of("[0-9]\\.[0-9]\\.[0-9]")),
                0..8,
            )
        ) {
            let obj: serde_json::Map<String, serde_json::Value> = entries
                .iter()
                .map(|(k, (c, l))| {
                    let mut e = serde_json::Map::new();
                    if let Some(c) = c { e.insert("current".into(), c.clone().into()); }
                    if let Some(l) = l { e.insert("latest".into(), l.clone().into()); }
                    (k.clone(), serde_json::Value::Object(e))
                })
                .collect();
            let got = parse_outdated(&serde_json::Value::Object(obj).to_string());
            for u in &got {
                prop_assert_ne!(&u.current, &u.latest);
                prop_assert!(!u.current.is_empty() && !u.latest.is_empty());
            }
            let want: Vec<&String> = entries
                .iter()
                .filter(|(_, (c, l))| matches!((c, l), (Some(c), Some(l)) if c != l))
                .map(|(k, _)| k)
                .collect();
            prop_assert_eq!(got.iter().map(|u| &u.package).collect::<Vec<_>>(), want);
        }

        #[test]
        fn clean_version_is_trimmed_and_never_longer(s in any::<String>()) {
            let c = clean_version(&s);
            prop_assert!(c.len() <= s.len());
            if !s.trim().starts_with('v') {
                prop_assert_eq!(c, s.trim());
            }
        }

        #[test]
        fn version_output_returns_the_first_token_without_v(
            ver in "[0-9]{1,2}\\.[0-9]{1,2}\\.[0-9]{1,2}",
            v in prop_oneof![Just(""), Just("v")],
            blank in "[ \t\r\n]{0,5}",
            tail in "[ -~]{0,20}",
        ) {
            let out = format!("{blank}{v}{ver} {tail}\nignored");
            prop_assert_eq!(parse_version_output("node", &out), Some(ver.clone()));
            let deno = format!("{blank}deno {v}{ver} {tail}");
            prop_assert_eq!(parse_version_output("deno", &deno), Some(ver));
        }
    }
}
