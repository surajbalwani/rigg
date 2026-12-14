//! `pipx list --json`.

use serde_json::Value;

use super::EcoTool;

fn strip_exe(app: &str) -> String {
    app.strip_suffix(".exe").unwrap_or(app).to_string()
}

pub fn parse(json: &str) -> Vec<EcoTool> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(venvs) = root.get("venvs").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut v = Vec::new();
    for (venv, body) in venvs {
        let main = body.pointer("/metadata/main_package");
        let name = main
            .and_then(|m| m.get("package"))
            .and_then(Value::as_str)
            .unwrap_or(venv)
            .to_string();
        let Some(version) = main
            .and_then(|m| m.get("package_version"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let bins = main
            .and_then(|m| m.get("apps"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(strip_exe).collect())
            .unwrap_or_default();
        v.push(EcoTool {
            name,
            version: version.to_string(),
            bins,
        });
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn parses_venvs_apps_and_versions() {
        let j = r#"{"pipx_spec_version":"0.1","venvs":{
          "black":{"metadata":{"main_package":{"package":"black","package_version":"24.1.0",
                    "apps":["black.exe","blackd.exe"]}}},
          "httpie":{"metadata":{"main_package":{"package":"httpie","package_version":"3.2.4","apps":["http","https"]}}}}}"#;
        let v = parse(j);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "black");
        assert_eq!(v[0].version, "24.1.0");
        assert_eq!(v[0].bins, ["black", "blackd"]);
        assert_eq!(v[1].bins, ["http", "https"]);
    }

    #[test]
    fn missing_fields_and_bad_json() {
        assert!(parse("").is_empty());
        assert!(parse("not json").is_empty());
        assert!(parse("[]").is_empty());
        assert!(parse(r#"{"venvs":[]}"#).is_empty());
        assert!(parse(r#"{"venvs":{}}"#).is_empty());
        // No version: skipped. No package name: the venv name is used. No apps: empty list.
        let j = r#"{"venvs":{"a":{"metadata":{"main_package":{"package":"a"}}},
                              "b":{"metadata":{"main_package":{"package_version":"1.0"}}},
                              "c":{}}}"#;
        let v = parse(j);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "b");
        assert!(v[0].bins.is_empty());
    }

    proptest! {
        #[test]
        fn never_panics(s in "\\PC{0,200}") {
            let _ = parse(&s);
        }
    }
}
