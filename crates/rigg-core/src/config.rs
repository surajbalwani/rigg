//! Reading and writing `config.toml` and project pin files.
//!
//! The file is a TOML table. rigg only owns `[defaults]` (one entry per tool); every other key
//! and table is preserved on write. Round-tripping goes through `toml::Table`, so comments and
//! formatting in a hand-edited file are NOT preserved (known M1 limitation).

use crate::{Error, Result, Tool};
use std::path::{Path, PathBuf};

fn io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Parse `config.toml`; a missing file is an empty table.
pub fn read_table(path: &Path) -> Result<toml::Table> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let text = crate::resolve::decode_text(&bytes).ok_or_else(|| Error::Config {
                path: path.to_path_buf(),
                message: "not valid UTF-8 or UTF-16 text".to_string(),
            })?;
            toml::from_str(&text).map_err(|e| Error::Config {
                path: path.to_path_buf(),
                message: e.to_string(),
            })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(io(path, e)),
    }
}

/// `[developer] enabled` (`docs/api/sandbox.md`). A missing file, table or key is `false`;
/// anything that is not a boolean, and a file that cannot be read, is an error.
pub fn developer_enabled(path: &Path) -> Result<bool> {
    let table = read_table(path)?;
    let wrong = |message: &str| Error::Config {
        path: path.to_path_buf(),
        message: message.to_string(),
    };
    match table.get("developer") {
        None => Ok(false),
        Some(toml::Value::Table(developer)) => match developer.get("enabled") {
            None => Ok(false),
            Some(toml::Value::Boolean(enabled)) => Ok(*enabled),
            Some(_) => Err(wrong("`developer.enabled` must be true or false")),
        },
        Some(_) => Err(wrong("`developer` must be a table")),
    }
}

/// Write the table atomically (temp file + rename), creating parent directories.
pub fn write_table(path: &Path, table: &toml::Table) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    }
    let text = toml::to_string_pretty(table).map_err(|e| Error::Config {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| io(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| io(path, e))
}

/// The global default spec for `tool` (`[defaults] node = "..."`), if set.
pub fn get_default(path: &Path, tool: Tool) -> Result<Option<String>> {
    Ok(read_table(path)?
        .get("defaults")
        .and_then(|d| d.get(tool.version_tool().id()))
        .and_then(|v| v.as_str())
        .map(str::to_string))
}

/// Set `[defaults] <tool> = "<version>"`, keeping everything else.
pub fn set_default(path: &Path, tool: Tool, version: &str) -> Result<()> {
    let mut table = read_table(path)?;
    let defaults = table
        .entry("defaults")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    match defaults {
        toml::Value::Table(t) => {
            t.insert(
                tool.version_tool().id().to_string(),
                toml::Value::String(version.to_string()),
            );
        }
        _ => {
            return Err(Error::Config {
                path: path.to_path_buf(),
                message: "`defaults` must be a table".into(),
            });
        }
    }
    write_table(path, &table)
}

/// Remove `[defaults] <tool>`. Returns whether anything was removed. The file is only
/// rewritten when it changed.
pub fn clear_default(path: &Path, tool: Tool) -> Result<bool> {
    let mut table = read_table(path)?;
    let removed = table
        .get_mut("defaults")
        .and_then(|d| d.as_table_mut())
        .and_then(|t| t.remove(tool.version_tool().id()))
        .is_some();
    if removed {
        write_table(path, &table)?;
    }
    Ok(removed)
}

/// `[projects] folders`, the folders the Projects page looks in (`docs/api/projects.md`).
/// A missing file, table or key is an empty list; any other shape is an error.
pub fn project_folders(path: &Path) -> Result<Vec<String>> {
    folders_of(path, &read_table(path)?)
}

/// Replace `[projects] folders`, keeping everything else.
pub fn set_project_folders(path: &Path, folders: &[String]) -> Result<()> {
    let mut table = read_table(path)?;
    folders_of(path, &table)?;
    if let toml::Value::Table(projects) = table
        .entry("projects")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
    {
        let list = folders.iter().cloned().map(toml::Value::String).collect();
        projects.insert("folders".into(), toml::Value::Array(list));
    }
    write_table(path, &table)
}

fn folders_of(path: &Path, table: &toml::Table) -> Result<Vec<String>> {
    let wrong = |message: &str| Error::Config {
        path: path.to_path_buf(),
        message: message.to_string(),
    };
    let Some(projects) = table.get("projects") else {
        return Ok(Vec::new());
    };
    let projects = projects
        .as_table()
        .ok_or_else(|| wrong("`projects` must be a table"))?;
    let Some(folders) = projects.get("folders") else {
        return Ok(Vec::new());
    };
    folders
        .as_array()
        .and_then(|list| {
            list.iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .ok_or_else(|| wrong("`projects.folders` must be a list of folders"))
}

/// Which file `rigg use` writes in `dir`: an existing `.nvmrc` wins (never create a second
/// pin file next to it), otherwise `.node-version`.
pub fn node_pin_file(dir: &Path) -> PathBuf {
    let nvmrc = dir.join(".nvmrc");
    if nvmrc.is_file() {
        nvmrc
    } else {
        dir.join(".node-version")
    }
}

/// Write `spec` as a single LF-terminated line to the pin file chosen by [`node_pin_file`].
/// Returns the file written.
pub fn write_node_pin(dir: &Path, spec: &str) -> Result<PathBuf> {
    let file = node_pin_file(dir);
    std::fs::write(&file, format!("{}\n", spec.trim())).map_err(|e| io(&file, e))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        assert!(read_table(&p).unwrap().is_empty());
        assert_eq!(get_default(&p, Tool::Node).unwrap(), None);
    }

    #[test]
    fn set_default_preserves_unknown_keys_and_tables() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        std::fs::write(
            &p,
            "theme = \"dark\"\n[defaults]\nbun = \"1.2.0\"\n[mirrors]\nnode = \"https://x.test\"\n[ui.window]\nw = 800\n",
        )
        .unwrap();
        set_default(&p, Tool::Node, "22.11.0").unwrap();
        let table = read_table(&p).unwrap();
        assert_eq!(table["theme"].as_str(), Some("dark"));
        assert_eq!(table["defaults"]["bun"].as_str(), Some("1.2.0"));
        assert_eq!(table["defaults"]["node"].as_str(), Some("22.11.0"));
        assert_eq!(table["mirrors"]["node"].as_str(), Some("https://x.test"));
        assert_eq!(table["ui"]["window"]["w"].as_integer(), Some(800));
        assert_eq!(
            get_default(&p, Tool::Npm).unwrap().as_deref(),
            Some("22.11.0")
        );
    }

    #[test]
    fn clear_default_keeps_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        std::fs::write(
            &p,
            "keep = 1\n[defaults]\nnode = \"22.0.0\"\nbun = \"1.0.0\"\n",
        )
        .unwrap();
        assert!(clear_default(&p, Tool::Node).unwrap());
        assert!(!clear_default(&p, Tool::Node).unwrap());
        let table = read_table(&p).unwrap();
        assert_eq!(table["keep"].as_integer(), Some(1));
        assert_eq!(table["defaults"]["bun"].as_str(), Some("1.0.0"));
        assert!(table["defaults"].get("node").is_none());
    }

    #[test]
    fn read_table_strips_a_utf8_bom() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        std::fs::write(&p, "\u{feff}[defaults]\nnode = \"22\"\n").unwrap();
        let table = read_table(&p).unwrap();
        assert_eq!(table["defaults"]["node"].as_str(), Some("22"));
    }

    #[test]
    fn read_table_on_undecodable_bytes_is_a_config_error() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        std::fs::write(&p, [0xff, 0x00, 0xfd]).unwrap();
        assert!(matches!(read_table(&p), Err(Error::Config { .. })));
    }

    #[test]
    fn invalid_toml_is_a_config_error_and_not_overwritten() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        std::fs::write(&p, "this is = = not toml").unwrap();
        assert!(matches!(read_table(&p), Err(Error::Config { .. })));
        assert!(set_default(&p, Tool::Node, "22.0.0").is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "this is = = not toml");
    }

    #[test]
    fn creates_missing_parent_dirs() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("a").join("b").join("config.toml");
        set_default(&p, Tool::Node, "20.1.0").unwrap();
        assert_eq!(
            get_default(&p, Tool::Node).unwrap().as_deref(),
            Some("20.1.0")
        );
    }

    #[test]
    fn use_prefers_existing_nvmrc_over_creating_node_version() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(".nvmrc"), "18\n").unwrap();
        let f = write_node_pin(t.path(), "22").unwrap();
        assert_eq!(f, t.path().join(".nvmrc"));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "22\n");
        assert!(!t.path().join(".node-version").exists());
    }

    #[test]
    fn use_creates_node_version_when_no_nvmrc() {
        let t = tempfile::tempdir().unwrap();
        let f = write_node_pin(t.path(), "lts/*").unwrap();
        assert_eq!(f, t.path().join(".node-version"));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "lts/*\n");
        // Re-running overwrites the same file.
        write_node_pin(t.path(), "24.11.0").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "24.11.0\n");
        assert!(!t.path().join(".nvmrc").exists());
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use proptest::prelude::*;

    fn cfg_in(t: &tempfile::TempDir) -> PathBuf {
        t.path().join("config.toml")
    }

    #[test]
    fn empty_and_comment_only_files_are_empty_tables() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        for body in ["", "\n\n", "# just a comment\r\n", "   \t\n"] {
            std::fs::write(&p, body).unwrap();
            assert!(read_table(&p).unwrap().is_empty(), "{body:?}");
            assert_eq!(get_default(&p, Tool::Node).unwrap(), None);
        }
    }

    #[test]
    fn crlf_and_unicode_values_are_read() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::write(
            &p,
            "# caf\u{e9}\r\nname = \"J\u{f6}rg \u{65e5}\u{672c}\"\r\n[defaults]\r\nnode = \"22.1.0\"\r\n",
        )
        .unwrap();
        let table = read_table(&p).unwrap();
        assert_eq!(table["name"].as_str(), Some("J\u{f6}rg \u{65e5}\u{672c}"));
        assert_eq!(
            get_default(&p, Tool::Node).unwrap().as_deref(),
            Some("22.1.0")
        );
    }

    #[test]
    fn utf8_bom_at_the_start_of_config_toml() {
        // Notepad can save "UTF-8 with BOM"; a hand-edited config must still load.
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::write(&p, "\u{feff}[defaults]\nnode = \"22\"\n").unwrap();
        assert_eq!(get_default(&p, Tool::Node).unwrap().as_deref(), Some("22"));
    }

    #[test]
    fn malformed_toml_variants_are_config_errors_naming_the_file() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        for body in [
            "[defaults\nnode = \"22\"",
            "node = ",
            "node = \"unterminated",
            "[defaults]\nnode = \"1\"\n[defaults]\nbun = \"2\"\n",
            "a = 1\na = 2\n",
            "= 1",
            "[[defaults]]\nnode = \"22\"\n[defaults]\n",
            "x = 'a\u{0}b'",
        ] {
            std::fs::write(&p, body).unwrap();
            match read_table(&p) {
                Err(Error::Config { path, message }) => {
                    assert_eq!(path, p, "{body:?}");
                    assert!(!message.is_empty());
                }
                other => panic!("{body:?}: expected Config error, got {other:?}"),
            }
            assert!(get_default(&p, Tool::Node).is_err());
            assert!(clear_default(&p, Tool::Node).is_err());
            assert!(set_default(&p, Tool::Node, "1").is_err());
            assert_eq!(
                std::fs::read_to_string(&p).unwrap(),
                body,
                "never overwritten"
            );
        }
    }

    #[test]
    fn config_error_display_mentions_the_path() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::write(&p, "= =").unwrap();
        let msg = read_table(&p).unwrap_err().to_string();
        assert!(msg.contains("config.toml"), "{msg}");
    }

    #[test]
    fn a_directory_in_place_of_the_file_is_an_io_error() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::create_dir(&p).unwrap();
        assert!(matches!(read_table(&p), Err(Error::Io { .. })));
        assert!(matches!(get_default(&p, Tool::Node), Err(Error::Io { .. })));
        assert!(matches!(
            set_default(&p, Tool::Node, "1"),
            Err(Error::Io { .. })
        ));
    }

    #[test]
    fn missing_defaults_section_and_wrong_types_read_as_unset() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        for body in [
            "other = 1\n",
            "defaults = \"node\"\n",
            "defaults = 4\n",
            "[defaults]\nnode = 22\n",
            "[defaults]\nnode = [\"22\"]\n",
            "[defaults.node]\nv = \"22\"\n",
            "[defaults]\nbun = \"1\"\n",
        ] {
            std::fs::write(&p, body).unwrap();
            assert_eq!(get_default(&p, Tool::Node).unwrap(), None, "{body:?}");
        }
    }

    #[test]
    fn multiple_tools_are_stored_independently() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        set_default(&p, Tool::Node, "22.11.0").unwrap();
        set_default(&p, Tool::Bun, "1.2.0").unwrap();
        set_default(&p, Tool::Dotnet, "8.0.100").unwrap();
        set_default(&p, Tool::Pnpm, "10").unwrap();
        assert_eq!(
            get_default(&p, Tool::Node).unwrap().as_deref(),
            Some("22.11.0")
        );
        assert_eq!(
            get_default(&p, Tool::Bun).unwrap().as_deref(),
            Some("1.2.0")
        );
        assert_eq!(
            get_default(&p, Tool::Dotnet).unwrap().as_deref(),
            Some("8.0.100")
        );
        assert_eq!(get_default(&p, Tool::Pnpm).unwrap().as_deref(), Some("10"));
        assert_eq!(get_default(&p, Tool::Yarn).unwrap(), None);
        let defaults = read_table(&p).unwrap()["defaults"]
            .as_table()
            .unwrap()
            .clone();
        assert_eq!(
            defaults.len(),
            4,
            "npm/npx never get their own key: {defaults:?}"
        );
    }

    #[test]
    fn npm_and_npx_read_write_and_clear_the_node_entry() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        set_default(&p, Tool::Npm, "20.1.0").unwrap();
        assert_eq!(
            get_default(&p, Tool::Node).unwrap().as_deref(),
            Some("20.1.0")
        );
        assert_eq!(
            get_default(&p, Tool::Npx).unwrap().as_deref(),
            Some("20.1.0")
        );
        let table = read_table(&p).unwrap();
        assert!(table["defaults"].get("npm").is_none());
        set_default(&p, Tool::Npx, "20.2.0").unwrap();
        assert_eq!(
            get_default(&p, Tool::Node).unwrap().as_deref(),
            Some("20.2.0")
        );
        assert!(clear_default(&p, Tool::Npm).unwrap());
        assert_eq!(get_default(&p, Tool::Node).unwrap(), None);
    }

    #[test]
    fn set_default_overwrites_and_creates_the_defaults_table() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::write(&p, "theme = \"dark\"\n").unwrap();
        set_default(&p, Tool::Node, "18").unwrap();
        set_default(&p, Tool::Node, "20").unwrap();
        assert_eq!(get_default(&p, Tool::Node).unwrap().as_deref(), Some("20"));
        assert_eq!(read_table(&p).unwrap()["theme"].as_str(), Some("dark"));
    }

    #[test]
    fn set_default_refuses_a_non_table_defaults_and_leaves_the_file_alone() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        let body = "defaults = \"oops\"\nkeep = 1\n";
        std::fs::write(&p, body).unwrap();
        match set_default(&p, Tool::Node, "22") {
            Err(Error::Config { path, message }) => {
                assert_eq!(path, p);
                assert!(message.contains("must be a table"), "{message}");
            }
            other => panic!("expected Config error, got {other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&p).unwrap(), body);
        assert!(!p.with_extension("toml.tmp").exists());
    }

    #[test]
    fn values_with_special_characters_round_trip() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        for v in [
            "",
            "lts/*",
            r"C:\Users\Jos\u{e9}\node",
            "quote\"inside",
            "multi\nline\r\ntext",
            "tab\there",
            "\u{65e5}\u{672c}\u{8a9e} \u{1f600}",
            "back\\slash",
            "'single'",
        ] {
            set_default(&p, Tool::Node, v).unwrap();
            assert_eq!(
                get_default(&p, Tool::Node).unwrap().as_deref(),
                Some(v),
                "{v:?}"
            );
        }
    }

    #[test]
    fn other_value_types_and_nested_tables_survive_a_write() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::write(
            &p,
            "n = 3\nf = 1.5\nb = true\nd = 1979-05-27T07:32:00Z\narr = [1, 2, 3]\n\
             [[servers]]\nname = \"a\"\n[[servers]]\nname = \"b\"\n[a.b.c]\nx = \"y\"\n",
        )
        .unwrap();
        let before = read_table(&p).unwrap();
        set_default(&p, Tool::Node, "22").unwrap();
        let mut after = read_table(&p).unwrap();
        after.remove("defaults");
        assert_eq!(before, after);
    }

    #[test]
    fn clear_default_only_rewrites_when_something_changed() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        // Hand formatting (comments, odd spacing) survives a no-op clear byte for byte.
        let body = "# my config\r\n[defaults]\r\nbun   =   \"1.0.0\"  # pinned\r\n";
        std::fs::write(&p, body).unwrap();
        assert!(!clear_default(&p, Tool::Node).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), body);
    }

    #[test]
    fn clear_default_edge_cases() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        // Missing file: nothing removed, nothing created.
        assert!(!clear_default(&p, Tool::Node).unwrap());
        assert!(!p.exists());
        // `defaults` of the wrong type is left alone.
        std::fs::write(&p, "defaults = \"x\"\n").unwrap();
        assert!(!clear_default(&p, Tool::Node).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "defaults = \"x\"\n");
        // Clearing the last entry leaves an (empty) defaults table behind.
        std::fs::write(&p, "[defaults]\nnode = \"1\"\n").unwrap();
        assert!(clear_default(&p, Tool::Node).unwrap());
        assert_eq!(get_default(&p, Tool::Node).unwrap(), None);
        assert!(read_table(&p).unwrap().contains_key("defaults"));
    }

    #[test]
    fn write_table_is_atomic_and_leaves_no_temp_file() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        let mut table = toml::Table::new();
        table.insert("a".into(), toml::Value::Integer(1));
        write_table(&p, &table).unwrap();
        table.insert("b".into(), toml::Value::String("two".into()));
        write_table(&p, &table).unwrap();
        assert_eq!(read_table(&p).unwrap(), table);
        let names: Vec<String> = std::fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["config.toml"]);
    }

    #[test]
    fn write_table_overwrites_a_stale_temp_file() {
        let t = tempfile::tempdir().unwrap();
        let p = cfg_in(&t);
        std::fs::write(p.with_extension("toml.tmp"), "leftover from a crash").unwrap();
        write_table(&p, &toml::Table::new()).unwrap();
        assert!(!p.with_extension("toml.tmp").exists());
        assert!(read_table(&p).unwrap().is_empty());
    }

    #[test]
    fn write_table_io_errors() {
        let t = tempfile::tempdir().unwrap();
        let table = toml::Table::new();

        // A file where a parent directory should be.
        let blocker = t.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let err = write_table(&blocker.join("config.toml"), &table).unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err:?}");

        // The temp file path is a directory.
        let p = cfg_in(&t);
        std::fs::create_dir(p.with_extension("toml.tmp")).unwrap();
        assert!(matches!(write_table(&p, &table), Err(Error::Io { .. })));
        std::fs::remove_dir(p.with_extension("toml.tmp")).unwrap();

        // The destination is a directory: the rename fails and reports the destination.
        std::fs::create_dir(&p).unwrap();
        match write_table(&p, &table) {
            Err(Error::Io { path, .. }) => assert_eq!(path, p),
            other => panic!("expected Io error, got {other:?}"),
        }
    }

    #[test]
    fn nested_missing_directories_and_unicode_paths() {
        let t = tempfile::tempdir().unwrap();
        let p = t
            .path()
            .join("Jos\u{e9} \u{dc}ser")
            .join("\u{65e5}\u{672c}")
            .join("config.toml");
        set_default(&p, Tool::Bun, "1.0.0").unwrap();
        assert_eq!(
            get_default(&p, Tool::Bun).unwrap().as_deref(),
            Some("1.0.0")
        );
    }

    #[test]
    fn very_long_config_path() {
        let t = tempfile::tempdir().unwrap();
        let mut dir = t.path().to_path_buf();
        for i in 0..12 {
            dir = dir.join(format!("long-segment-{i:02}-{}", "y".repeat(24)));
        }
        assert!(dir.as_os_str().len() > 300);
        let p = dir.join("config.toml");
        set_default(&p, Tool::Node, "22").unwrap();
        assert_eq!(get_default(&p, Tool::Node).unwrap().as_deref(), Some("22"));
    }

    #[test]
    fn node_pin_file_edge_cases() {
        let t = tempfile::tempdir().unwrap();
        // Neither exists.
        assert_eq!(node_pin_file(t.path()), t.path().join(".node-version"));
        // A directory named .nvmrc is not a pin file.
        std::fs::create_dir(t.path().join(".nvmrc")).unwrap();
        assert_eq!(node_pin_file(t.path()), t.path().join(".node-version"));
        std::fs::remove_dir(t.path().join(".nvmrc")).unwrap();
        // Both exist: .nvmrc wins.
        std::fs::write(t.path().join(".node-version"), "1\n").unwrap();
        std::fs::write(t.path().join(".nvmrc"), "2\n").unwrap();
        assert_eq!(node_pin_file(t.path()), t.path().join(".nvmrc"));
    }

    #[test]
    fn write_node_pin_trims_and_terminates_with_a_single_lf() {
        let t = tempfile::tempdir().unwrap();
        for (spec, want) in [
            ("22", "22\n"),
            ("  v22.1.0 \r\n", "v22.1.0\n"),
            ("lts/*", "lts/*\n"),
            ("\u{65e5}\u{672c}", "\u{65e5}\u{672c}\n"),
        ] {
            let f = write_node_pin(t.path(), spec).unwrap();
            assert_eq!(std::fs::read(&f).unwrap(), want.as_bytes(), "{spec:?}");
        }
    }

    #[test]
    fn write_node_pin_into_a_missing_directory_is_an_io_error() {
        let t = tempfile::tempdir().unwrap();
        let missing = t.path().join("nope");
        match write_node_pin(&missing, "22") {
            Err(Error::Io { path, .. }) => assert_eq!(path, missing.join(".node-version")),
            other => panic!("expected Io error, got {other:?}"),
        }
    }

    #[test]
    fn written_pin_is_found_by_the_resolver() {
        let t = tempfile::tempdir().unwrap();
        write_node_pin(t.path(), "v20.5.0").unwrap();
        let r = crate::resolve::resolve_with(Tool::Node, t.path(), &|_| None, None)
            .unwrap()
            .unwrap();
        assert_eq!(r.spec, "20.5.0");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn set_then_get_round_trips_any_string(v in any::<String>(), tool_i in 0usize..7) {
            let t = tempfile::tempdir().unwrap();
            let p = cfg_in(&t);
            let tool = Tool::ALL[tool_i];
            set_default(&p, tool, &v).unwrap();
            prop_assert_eq!(get_default(&p, tool).unwrap(), Some(v));
        }

        #[test]
        fn set_default_never_loses_other_keys(
            extra in prop::collection::btree_map("[a-ce-z][a-z0-9_]{0,6}", prop_oneof![
                any::<i64>().prop_map(toml::Value::Integer),
                any::<bool>().prop_map(toml::Value::Boolean),
                "[ -~]{0,12}".prop_map(toml::Value::String),
            ], 0..6),
            other_defaults in prop::collection::btree_map("(bun|pnpm|yarn|dotnet)", "[0-9.]{1,6}", 0..4),
            v in "[0-9.]{1,8}",
        ) {
            let t = tempfile::tempdir().unwrap();
            let p = cfg_in(&t);
            let mut table: toml::Table = extra.into_iter().collect();
            let defaults: toml::Table = other_defaults
                .iter()
                .map(|(k, v)| (k.clone(), toml::Value::String(v.clone())))
                .collect();
            if !defaults.is_empty() {
                table.insert("defaults".into(), toml::Value::Table(defaults));
            }
            write_table(&p, &table).unwrap();

            set_default(&p, Tool::Node, &v).unwrap();

            let after = read_table(&p).unwrap();
            for (k, val) in &table {
                if k != "defaults" {
                    prop_assert_eq!(&after[k], val);
                }
            }
            for (k, val) in &other_defaults {
                prop_assert_eq!(after["defaults"][k.as_str()].as_str(), Some(val.as_str()));
            }
            prop_assert_eq!(after["defaults"]["node"].as_str(), Some(v.as_str()));
            prop_assert!(clear_default(&p, Tool::Node).unwrap());
            prop_assert!(!clear_default(&p, Tool::Node).unwrap());
        }

        #[test]
        fn read_table_never_panics_on_arbitrary_text(body in any::<String>()) {
            let t = tempfile::tempdir().unwrap();
            let p = cfg_in(&t);
            std::fs::write(&p, &body).unwrap();
            let _ = read_table(&p);
            let _ = get_default(&p, Tool::Node);
        }
    }
}
