//! The Projects page, core side (`docs/api/projects.md`). Everything lives in temp folders.

mod projects {
    use rigg_core::Error;
    use rigg_core::projects::{
        Limits, NeededInstall, Project, ProjectStatus, ProjectsReport, add_folder, remove_folder,
        scan, scan_with,
    };
    use std::fs;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    struct Fix {
        _t: TempDir,
        home: PathBuf,
        code: PathBuf,
    }

    fn fix() -> Fix {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let code = t.path().join("code");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&code).unwrap();
        Fix { _t: t, home, code }
    }

    fn s(p: &Path) -> String {
        p.display().to_string()
    }

    fn write(dir: &Path, name: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    fn install(home: &Path, version: &str) {
        fs::create_dir_all(home.join("versions").join("node").join(version)).unwrap();
    }

    fn index(home: &Path, releases: &[(&str, &str)]) {
        let body: Vec<String> = releases
            .iter()
            .map(|(v, lts)| {
                let lts = if lts.is_empty() {
                    "false".to_string()
                } else {
                    format!("\"{lts}\"")
                };
                format!(r#"{{"version":"v{v}","date":"2026-01-01","lts":{lts}}}"#)
            })
            .collect();
        write(
            &home.join("cache"),
            "index.json",
            &format!("[{}]", body.join(",")),
        );
    }

    fn scanned(f: &Fix) -> ProjectsReport {
        add_folder(&f.home, &f.code).unwrap();
        scan(&f.home).unwrap()
    }

    fn names(r: &ProjectsReport) -> Vec<&str> {
        r.projects.iter().map(|p| p.name.as_str()).collect()
    }

    fn one<'a>(r: &'a ProjectsReport, name: &str) -> &'a Project {
        r.projects
            .iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("no project {name} in {:?}", names(r)))
    }

    // --- statuses -------------------------------------------------------------------------

    #[test]
    fn no_folders_is_an_empty_report() {
        let f = fix();
        let r = scan(&f.home).unwrap();
        assert!(r.folders.is_empty() && r.projects.is_empty() && r.installs.is_empty());
        assert!(!r.truncated);
    }

    #[test]
    fn every_status() {
        let f = fix();
        install(&f.home, "22.1.0");
        write(&f.code.join("ready"), ".nvmrc", "v22\n");
        write(&f.code.join("missing"), ".nvmrc", "18\n");
        write(&f.code.join("unset"), "package.json", r#"{"name":"x"}"#);
        write(
            &f.code.join("unclear"),
            "package.json",
            r#"{"engines":{"node":"file:../x"}}"#,
        );
        let r = scanned(&f);

        let p = one(&r, "ready");
        assert_eq!(p.status, ProjectStatus::Ready);
        assert_eq!(p.toolchain, "node");
        assert_eq!(p.spec.as_deref(), Some("22"));
        assert_eq!(p.version.as_deref(), Some("22.1.0"));
        assert_eq!(p.path, s(&f.code.join("ready")));
        assert_eq!(p.file, Some(s(&f.code.join("ready").join(".nvmrc"))));

        let p = one(&r, "missing");
        assert_eq!(p.status, ProjectStatus::Missing);
        assert_eq!(p.version, None);

        let p = one(&r, "unset");
        assert_eq!(p.status, ProjectStatus::Unset);
        assert_eq!((&p.spec, &p.file, &p.version), (&None, &None, &None));

        let p = one(&r, "unclear");
        assert_eq!(p.status, ProjectStatus::Unclear);
        assert_eq!(p.spec.as_deref(), Some("file:../x"));
        assert!(p.file.is_some());
    }

    #[test]
    fn known_aliases_and_ranges_are_missing_and_garbage_is_unclear() {
        let f = fix();
        for (name, spec) in [
            ("a", "lts/*"),
            ("b", "lts/iron"),
            ("c", "latest"),
            ("d", ">=18 <21"),
            ("e", "20.x"),
            ("f", "ltsfoo"),
            ("g", "stable-ish"),
        ] {
            write(&f.code.join(name), ".nvmrc", spec);
        }
        let r = scanned(&f);
        let got: Vec<_> = r.projects.iter().map(|p| p.status).collect();
        use ProjectStatus::{Missing as M, Unclear as U};
        assert_eq!(got, [M, M, M, M, M, U, U]);
    }

    #[test]
    fn report_serializes_as_the_contract_says() {
        let f = fix();
        write(&f.code.join("a"), ".nvmrc", "18\n");
        let v = serde_json::to_value(scanned(&f)).unwrap();
        assert_eq!(v["folders"][0]["found"], true);
        assert_eq!(v["projects"][0]["status"], "missing");
        assert_eq!(v["projects"][0]["toolchain"], "node");
        assert!(v["projects"][0]["version"].is_null());
        assert_eq!(v["installs"][0]["spec"], "18");
        assert!(v["installs"][0]["version"].is_null());
        assert_eq!(v["truncated"], false);
    }

    // --- pin files ------------------------------------------------------------------------

    #[test]
    fn each_pin_file() {
        let f = fix();
        write(&f.code.join("a"), ".nvmrc", "18");
        write(&f.code.join("b"), ".node-version", "19");
        write(&f.code.join("c"), ".tool-versions", "nodejs 20.1.0\n");
        write(
            &f.code.join("d"),
            "package.json",
            r#"{"volta":{"node":"21.0.0"}}"#,
        );
        write(
            &f.code.join("e"),
            "package.json",
            r#"{"engines":{"node":">=22"}}"#,
        );
        write(&f.code.join("f"), ".tool-versions", "python 3.12\n");
        write(&f.code.join("g"), "readme.txt", "hi");
        let r = scanned(&f);
        assert_eq!(names(&r), ["a", "b", "c", "d", "e"]);
        let specs: Vec<_> = r.projects.iter().map(|p| p.spec.clone().unwrap()).collect();
        assert_eq!(specs, ["18", "19", "20.1.0", "21.0.0", ">=22"]);
    }

    #[test]
    fn version_comes_from_a_parent_folder() {
        let f = fix();
        write(&f.code, ".nvmrc", "20\n");
        write(&f.code.join("app"), "package.json", "{}");
        add_folder(&f.home, &f.code.join("app")).unwrap();
        let r = scan(&f.home).unwrap();
        let p = one(&r, "app");
        assert_eq!(p.spec.as_deref(), Some("20"));
        assert_eq!(p.file, Some(s(&f.code.join(".nvmrc"))));
    }

    #[test]
    fn a_monorepo_is_one_line_unless_a_folder_names_its_own_version() {
        let f = fix();
        let m = f.code.join("mono");
        write(&m, ".nvmrc", "20");
        write(&m.join("packages").join("a"), "package.json", "{}");
        write(&m.join("packages").join("b"), "package.json", "{}");
        write(
            &m.join("packages").join("old"),
            "package.json",
            r#"{"engines":{"node":"16"}}"#,
        );
        write(
            &m.join("packages").join("old").join("inner"),
            "package.json",
            "{}",
        );
        let r = scanned(&f);
        assert_eq!(names(&r), ["mono", "old"]);
        assert_eq!(one(&r, "old").spec.as_deref(), Some("16"));
    }

    // --- walking --------------------------------------------------------------------------

    #[test]
    fn skipped_folder_names_are_never_entered() {
        let f = fix();
        for name in [
            ".git",
            ".hidden",
            "node_modules",
            "Node_Modules",
            "bower_components",
            "target",
            "dist",
            "build",
            "out",
            "vendor",
            "venv",
            "AppData",
            "$RECYCLE.BIN",
            "System Volume Information",
        ] {
            let dir = f.code.join(format!("in-{}", name.len())).join(name);
            write(&dir.join("x"), ".nvmrc", "18");
            write(&dir, ".nvmrc", "18");
        }
        assert_eq!(names(&scanned(&f)), Vec::<&str>::new());
    }

    #[test]
    fn a_picked_folder_is_scanned_even_if_its_name_is_skipped() {
        let f = fix();
        write(&f.code.join("build"), ".nvmrc", "18");
        add_folder(&f.home, &f.code.join("build")).unwrap();
        assert_eq!(names(&scan(&f.home).unwrap()), ["build"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_not_followed() {
        let f = fix();
        let outside = f.home.parent().unwrap().join("outside");
        write(&outside.join("secret"), ".nvmrc", "18");
        let link = f.code.join("link");
        rigg_core::platform::create_junction(&link, &outside).unwrap();
        let r = scanned(&f);
        rigg_core::platform::remove_junction(&link).unwrap();
        assert!(r.projects.is_empty(), "{:?}", names(&r));
        assert!(!r.truncated);
    }

    #[test]
    fn a_vanished_root_is_reported_not_found() {
        let f = fix();
        let gone = f.code.join("gone");
        let kept = f.code.join("kept");
        fs::create_dir(&gone).unwrap();
        write(&kept, ".nvmrc", "18");
        add_folder(&f.home, &gone).unwrap();
        add_folder(&f.home, &kept).unwrap();
        fs::remove_dir(&gone).unwrap();
        let r = scan(&f.home).unwrap();
        let found: Vec<_> = r
            .folders
            .iter()
            .map(|x| (x.path.clone(), x.found))
            .collect();
        assert_eq!(found, [(s(&gone), false), (s(&kept), true)]);
        assert_eq!(names(&r), ["kept"]);
    }

    #[test]
    fn odd_files_do_not_fail_the_scan() {
        let f = fix();
        write(&f.code.join("badjson"), "package.json", "{ not json");
        let bytes = f.code.join("badbytes");
        fs::create_dir(&bytes).unwrap();
        fs::write(bytes.join(".nvmrc"), [0xff, 0x00, 0xfd]).unwrap();
        write(&f.code.join("empty"), ".nvmrc", "");
        fs::create_dir_all(f.code.join("dirpin").join(".nvmrc")).unwrap();
        let r = scanned(&f);
        assert_eq!(names(&r), ["badbytes", "badjson", "empty"]);
        assert!(r.projects.iter().all(|p| p.status == ProjectStatus::Unset));
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_does_not_fail_the_scan() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = fix();
        write(&f.code.join("locked"), ".nvmrc", "18");
        write(&f.code.join("fine"), ".nvmrc", "18");
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(f.code.join("locked").join(".nvmrc"))
            .unwrap();
        let r = scanned(&f);
        assert_eq!(names(&r), ["fine", "locked"]);
        assert_eq!(one(&r, "locked").status, ProjectStatus::Unset);
    }

    // --- limits ---------------------------------------------------------------------------

    #[test]
    fn depth_limit_sets_truncated() {
        let f = fix();
        write(&f.code.join("a"), ".nvmrc", "18");
        write(&f.code.join("x").join("y"), ".nvmrc", "18");
        add_folder(&f.home, &f.code).unwrap();
        let limits = |depth| Limits {
            depth,
            folders: 100,
        };
        let r = scan_with(&f.home, limits(1)).unwrap();
        assert_eq!(names(&r), ["a"]);
        assert!(r.truncated);
        let r = scan_with(&f.home, limits(2)).unwrap();
        assert_eq!(names(&r), ["a", "y"]);
        assert!(!r.truncated);
    }

    #[test]
    fn folder_limit_sets_truncated() {
        let f = fix();
        write(&f.code.join("a"), ".nvmrc", "18");
        write(&f.code.join("b"), ".nvmrc", "18");
        add_folder(&f.home, &f.code).unwrap();
        let limits = |folders| Limits { depth: 8, folders };
        let r = scan_with(&f.home, limits(2)).unwrap();
        assert_eq!(names(&r), ["a"]);
        assert!(r.truncated);
        assert!(!scan_with(&f.home, limits(3)).unwrap().truncated);
    }

    #[test]
    fn default_limits_are_the_contract_ones() {
        let d = Limits::default();
        assert_eq!((d.depth, d.folders), (8, 50_000));
    }

    // --- sorting --------------------------------------------------------------------------

    #[test]
    fn sorted_by_name_then_path_ignoring_case() {
        let f = fix();
        write(&f.code.join("zed"), ".nvmrc", "18");
        write(&f.code.join("B"), ".nvmrc", "18");
        write(&f.code.join("2").join("api"), ".nvmrc", "18");
        write(&f.code.join("1").join("Api"), ".nvmrc", "18");
        let r = scanned(&f);
        assert_eq!(names(&r), ["Api", "api", "B", "zed"]);
    }

    // --- folder list ----------------------------------------------------------------------

    #[test]
    fn adding_same_inside_or_parent() {
        let f = fix();
        let a = f.code.join("a");
        let b = f.code.join("b");
        let sub = a.join("sub");
        let ab = f.code.join("ab");
        for d in [&sub, &b, &ab] {
            fs::create_dir_all(d).unwrap();
        }
        assert_eq!(add_folder(&f.home, &a).unwrap().folders, [s(&a)]);
        assert_eq!(add_folder(&f.home, &a).unwrap().folders, [s(&a)]);
        assert_eq!(add_folder(&f.home, &sub).unwrap().folders, [s(&a)]);
        // A name prefix is not a parent.
        assert_eq!(add_folder(&f.home, &ab).unwrap().folders, [s(&a), s(&ab)]);
        add_folder(&f.home, &b).unwrap();
        assert_eq!(add_folder(&f.home, &f.code).unwrap().folders, [s(&f.code)]);
    }

    #[cfg(windows)]
    #[test]
    fn case_and_trailing_backslash_are_ignored() {
        let f = fix();
        let a = f.code.join("Api");
        fs::create_dir(&a).unwrap();
        let shout = PathBuf::from(format!("{}\\", s(&a).to_uppercase()));
        assert_eq!(
            add_folder(&f.home, &PathBuf::from(format!("{}\\", s(&a))))
                .unwrap()
                .folders,
            [s(&a)]
        );
        assert_eq!(add_folder(&f.home, &shout).unwrap().folders, [s(&a)]);
        assert!(
            remove_folder(&f.home, &s(&shout))
                .unwrap()
                .folders
                .is_empty()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_root_keeps_its_backslash_and_covers_the_drive() {
        let f = fix();
        add_folder(&f.home, &f.code).unwrap();
        let root = f.code.ancestors().last().unwrap().to_path_buf();
        assert!(s(&root).ends_with('\\'));
        assert_eq!(add_folder(&f.home, &root).unwrap().folders, [s(&root)]);
        assert_eq!(add_folder(&f.home, &f.code).unwrap().folders, [s(&root)]);
    }

    #[test]
    fn a_path_that_is_not_a_folder_is_refused() {
        let f = fix();
        write(&f.code, "file.txt", "x");
        for bad in [
            f.code.join("file.txt"),
            f.code.join("nope"),
            PathBuf::from("relative"),
            PathBuf::new(),
        ] {
            assert!(add_folder(&f.home, &bad).is_err(), "{bad:?}");
        }
        assert!(!f.home.join("config.toml").exists());
    }

    #[test]
    fn removing_only_edits_the_list() {
        let f = fix();
        write(&f.code.join("a"), ".nvmrc", "18");
        add_folder(&f.home, &f.code).unwrap();
        assert_eq!(
            remove_folder(&f.home, "C:\\not\\listed").unwrap().folders,
            [s(&f.code)]
        );
        assert!(
            remove_folder(&f.home, &s(&f.code))
                .unwrap()
                .folders
                .is_empty()
        );
        assert!(f.code.join("a").join(".nvmrc").is_file());
    }

    #[test]
    fn other_config_keys_are_kept() {
        let f = fix();
        write(
            &f.home,
            "config.toml",
            "keep = 1\n[defaults]\nnode = \"22.0.0\"\n[projects]\nother = true\n",
        );
        add_folder(&f.home, &f.code).unwrap();
        let read = || rigg_core::config::read_table(&f.home.join("config.toml")).unwrap();
        let t = read();
        assert_eq!(t["keep"].as_integer(), Some(1));
        assert_eq!(t["defaults"]["node"].as_str(), Some("22.0.0"));
        assert_eq!(t["projects"]["other"].as_bool(), Some(true));
        assert_eq!(
            t["projects"]["folders"][0].as_str(),
            Some(s(&f.code).as_str())
        );
        remove_folder(&f.home, &s(&f.code)).unwrap();
        assert_eq!(read()["projects"]["other"].as_bool(), Some(true));
    }

    #[test]
    fn a_damaged_config_is_an_error_and_is_left_alone() {
        let f = fix();
        for body in [
            "= =",
            "projects = 1\n",
            "[projects]\nfolders = \"C:\"\n",
            "[projects]\nfolders = [1]\n",
        ] {
            write(&f.home, "config.toml", body);
            assert!(
                matches!(scan(&f.home), Err(Error::Config { .. })),
                "{body:?}"
            );
            assert!(matches!(
                add_folder(&f.home, &f.code),
                Err(Error::Config { .. })
            ));
            assert!(matches!(
                remove_folder(&f.home, "x"),
                Err(Error::Config { .. })
            ));
            assert_eq!(
                fs::read_to_string(f.home.join("config.toml")).unwrap(),
                body
            );
        }
    }

    // --- installs -------------------------------------------------------------------------

    fn need(spec: &str, version: Option<&str>, paths: &[PathBuf]) -> NeededInstall {
        NeededInstall {
            spec: spec.into(),
            version: version.map(str::to_string),
            projects: paths.iter().map(|p| s(p)).collect(),
        }
    }

    fn pins(f: &Fix, pins: &[(&str, &str)]) {
        for (name, spec) in pins {
            write(&f.code.join(name), ".nvmrc", spec);
        }
    }

    #[test]
    fn without_an_index_a_chosen_version_still_covers_what_it_surely_matches() {
        let f = fix();
        pins(
            &f,
            &[
                ("a", "20"),
                ("b", "18"),
                ("c", "20.1.0"),
                ("d", "^20"),
                ("e", ">=18.5"),
                ("f", "22"),
                ("g", ">=22.3"),
            ],
        );
        let r = scanned(&f);
        let c = |n: &str| f.code.join(n);
        assert_eq!(
            r.installs,
            [
                need("20.1.0", None, &[c("a"), c("c"), c("d"), c("e")]),
                need("18", None, &[c("b")]),
                need("22", None, &[c("f")]),
                // 22 could turn out to be older than 22.3, so it is not counted on.
                need(">=22.3", None, &[c("g")]),
            ]
        );
    }

    #[test]
    fn without_an_index_a_partial_version_covers_a_range_around_it() {
        let f = fix();
        pins(
            &f,
            &[("a", ">=18"), ("b", "20"), ("c", "20"), ("d", "lts/*")],
        );
        let r = scanned(&f);
        let c = |n: &str| f.code.join(n);
        assert_eq!(
            r.installs,
            [
                need("20", None, &[c("a"), c("b"), c("c")]),
                need("lts/*", None, &[c("d")]),
            ]
        );
    }

    #[test]
    fn with_an_index_exact_goes_first_and_covers_partials_and_ranges() {
        let f = fix();
        index(
            &f.home,
            &[("22.5.0", "Jod"), ("20.9.0", "Iron"), ("20.1.0", "Iron")],
        );
        pins(
            &f,
            &[
                ("a", "^20"),
                ("b", "20"),
                ("c", "20.1.0"),
                ("d", "lts/iron"),
            ],
        );
        let r = scanned(&f);
        let c = |n: &str| f.code.join(n);
        assert_eq!(
            r.installs,
            [need(
                "20.1.0",
                Some("20.1.0"),
                &[c("a"), c("b"), c("c"), c("d")]
            )]
        );
    }

    #[test]
    fn a_range_is_covered_by_a_chosen_version() {
        let f = fix();
        index(
            &f.home,
            &[("24.0.0", ""), ("20.9.0", "Iron"), ("18.2.0", "Hydrogen")],
        );
        pins(&f, &[("a", ">=18"), ("b", "^18"), ("c", "20")]);
        let r = scanned(&f);
        let c = |n: &str| f.code.join(n);
        // `>=18` is listed under the newest chosen version it matches: the one it will run.
        assert_eq!(
            r.installs,
            [
                need("20.9.0", Some("20.9.0"), &[c("a"), c("c")]),
                need("18.2.0", Some("18.2.0"), &[c("b")]),
            ]
        );
    }

    #[test]
    fn narrow_ranges_are_chosen_before_broad_ones() {
        let f = fix();
        index(&f.home, &[("24.0.0", ""), ("18.2.0", "Hydrogen")]);
        pins(&f, &[("a", ">=18"), ("b", "^18")]);
        let r = scanned(&f);
        let c = |n: &str| f.code.join(n);
        assert_eq!(
            r.installs,
            [need("18.2.0", Some("18.2.0"), &[c("a"), c("b")])]
        );
    }

    #[test]
    fn ready_and_unclear_projects_need_no_install_and_a_version_outside_the_index_keeps_its_spec() {
        let f = fix();
        index(&f.home, &[("22.5.0", "Jod")]);
        install(&f.home, "22.5.0");
        pins(&f, &[("a", "22"), ("b", "nonsense"), ("c", "99")]);
        let r = scanned(&f);
        assert_eq!(r.installs, [need("99", None, &[f.code.join("c")])]);
    }

    #[test]
    fn an_alias_is_ready_through_the_cached_index() {
        let f = fix();
        index(&f.home, &[("22.5.0", "Jod"), ("20.9.0", "Iron")]);
        install(&f.home, "20.9.0");
        pins(&f, &[("a", "lts/iron"), ("b", "lts/jod")]);
        let r = scanned(&f);
        assert_eq!(one(&r, "a").version.as_deref(), Some("20.9.0"));
        assert_eq!(one(&r, "b").status, ProjectStatus::Missing);
    }
}
