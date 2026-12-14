//! Classify where an executable came from, based purely on its path.

use super::ToolSource;

/// Environment values relevant to classification.
#[derive(Debug, Default, Clone)]
pub struct SourceContext<'a> {
    pub npm_prefix: Option<&'a str>,
    pub nvm_home: Option<&'a str>,
    pub nvm_symlink: Option<&'a str>,
    pub pnpm_home: Option<&'a str>,
    /// The actual rigg home (`paths::home()`, honoring `RIGG_HOME`). Anything under it is
    /// classified as rigg-managed; without it nothing is.
    pub rigg_home: Option<&'a str>,
}

/// Normalize a path spelling for comparison: lowercase, `/` as `\`, and no `\\?\`
/// extended-length prefix (`\\?\UNC\srv\share` becomes `\\srv\share`).
pub(crate) fn norm(s: &str) -> String {
    let s = s.trim().replace('/', "\\").to_lowercase();
    if let Some(unc) = s.strip_prefix("\\\\?\\unc\\") {
        return format!("\\\\{unc}");
    }
    match s.strip_prefix("\\\\?\\") {
        Some(rest) => rest.to_string(),
        None => s,
    }
}

/// True when `path` lives under `dir` (both already normalized).
fn under(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('\\');
    !dir.is_empty() && path.starts_with(dir) && path[dir.len()..].starts_with('\\')
}

pub fn classify(path: &str, ctx: &SourceContext) -> ToolSource {
    let p = norm(path);
    let env_dir = |v: Option<&str>| v.map(norm).filter(|d| !d.is_empty());

    if env_dir(ctx.rigg_home).is_some_and(|d| under(&p, &d)) {
        return ToolSource::Rigg;
    }
    if p.contains("\\program files\\nodejs\\") {
        return ToolSource::NodeInstaller;
    }
    if env_dir(ctx.npm_prefix).is_some_and(|d| under(&p, &d)) {
        return ToolSource::NpmGlobal;
    }
    if [ctx.nvm_home, ctx.nvm_symlink]
        .into_iter()
        .filter_map(env_dir)
        .any(|d| under(&p, &d))
        || p.contains("\\nvm\\")
    {
        return ToolSource::NvmWindows;
    }
    if p.contains("\\fnm") {
        return ToolSource::Fnm;
    }
    if p.contains("\\volta\\") {
        return ToolSource::Volta;
    }
    if p.contains("\\chocolatey\\") {
        return ToolSource::Chocolatey;
    }
    if p.contains("\\scoop\\") {
        return ToolSource::Scoop;
    }
    if p.contains("\\winget\\") {
        return ToolSource::Winget;
    }
    if p.contains("\\.bun\\") {
        return ToolSource::BunInstaller;
    }
    if env_dir(ctx.pnpm_home).is_some_and(|d| under(&p, &d)) || p.contains("\\pnpm\\") {
        return ToolSource::PnpmStandalone;
    }
    ToolSource::Other
}

#[cfg(test)]
mod tests {
    use super::*;
    use ToolSource::*;

    fn ctx() -> SourceContext<'static> {
        SourceContext {
            npm_prefix: Some("C:\\Users\\me\\AppData\\Roaming\\npm"),
            nvm_home: Some("D:\\tools\\nvmhome"),
            nvm_symlink: Some("D:\\nodelink"),
            pnpm_home: Some("E:\\pn"),
            rigg_home: Some("C:\\Users\\me\\AppData\\Local\\rigg"),
        }
    }

    #[test]
    fn every_rule() {
        let c = ctx();
        let cases = [
            ("C:\\Users\\me\\AppData\\Local\\rigg\\shims\\node.exe", Rigg),
            ("C:\\Program Files\\nodejs\\node.exe", NodeInstaller),
            ("c:\\program files\\NodeJS\\npm.cmd", NodeInstaller),
            ("C:\\Users\\me\\AppData\\Roaming\\npm\\ng.cmd", NpmGlobal),
            ("c:/users/me/appdata/roaming/NPM/ng.cmd", NpmGlobal),
            ("D:\\tools\\nvmhome\\v20.1.0\\node.exe", NvmWindows),
            ("D:\\nodelink\\node.exe", NvmWindows),
            (
                "C:\\Users\\me\\AppData\\Roaming\\nvm\\v18\\node.exe",
                NvmWindows,
            ),
            (
                "C:\\Users\\me\\AppData\\Local\\fnm_multishells\\1\\node.exe",
                Fnm,
            ),
            ("C:\\Users\\me\\AppData\\Local\\Volta\\bin\\node.exe", Volta),
            ("C:\\ProgramData\\chocolatey\\bin\\yarn.exe", Chocolatey),
            ("C:\\Users\\me\\scoop\\shims\\deno.exe", Scoop),
            (
                "C:\\Users\\me\\AppData\\Local\\Microsoft\\WinGet\\Links\\bun.exe",
                Winget,
            ),
            ("C:\\Users\\me\\.bun\\bin\\bun.exe", BunInstaller),
            ("E:\\pn\\pnpm.exe", PnpmStandalone),
            (
                "C:\\Users\\me\\AppData\\Local\\pnpm\\pnpm.exe",
                PnpmStandalone,
            ),
            ("C:\\somewhere\\deno.exe", Other),
        ];
        for (path, want) in cases {
            assert_eq!(classify(path, &c), want, "{path}");
        }
    }

    #[test]
    fn prefix_must_be_a_directory_boundary() {
        let c = SourceContext {
            npm_prefix: Some("C:\\npm"),
            ..Default::default()
        };
        assert_eq!(classify("C:\\npm2\\x.cmd", &c), Other);
        assert_eq!(classify("C:\\npm\\x.cmd", &c), NpmGlobal);
    }

    #[test]
    fn no_context_still_works() {
        assert_eq!(classify("C:\\x\\a.exe", &SourceContext::default()), Other);
    }

    // ----------------------------------------------------------------------------------
    // Backfilled tests
    // ----------------------------------------------------------------------------------

    use proptest::prelude::*;

    #[test]
    fn rule_priority_first_match_wins() {
        let c = ctx();
        // rigg (the real home) beats every other marker in the same path.
        let nested = SourceContext {
            rigg_home: Some(r"C:\Program Files\nodejs\rigg"),
            ..Default::default()
        };
        assert_eq!(
            classify(
                r"C:\Program Files\nodejs\rigg\volta\scoop\node.exe",
                &nested
            ),
            Rigg
        );
        // Node installer beats npm prefix, nvm, fnm, volta...
        assert_eq!(
            classify(r"D:\tools\nvmhome\Program Files\nodejs\node.exe", &c),
            NodeInstaller
        );
        // npm prefix beats the name based rules below it.
        assert_eq!(
            classify(r"C:\Users\me\AppData\Roaming\npm\scoop\volta\x.cmd", &c),
            NpmGlobal
        );
        // nvm (by env) beats fnm/volta/etc. by name.
        assert_eq!(
            classify(r"D:\nodelink\volta\chocolatey\node.exe", &c),
            NvmWindows
        );
        // Names, in rule order.
        assert_eq!(
            classify(r"C:\fnm\volta\x.exe", &SourceContext::default()),
            Fnm
        );
        assert_eq!(
            classify(r"C:\volta\chocolatey\x.exe", &SourceContext::default()),
            Volta
        );
        assert_eq!(
            classify(r"C:\chocolatey\scoop\x.exe", &SourceContext::default()),
            Chocolatey
        );
        assert_eq!(
            classify(r"C:\scoop\winget\x.exe", &SourceContext::default()),
            Scoop
        );
        assert_eq!(
            classify(r"C:\winget\.bun\x.exe", &SourceContext::default()),
            Winget
        );
        assert_eq!(
            classify(r"C:\.bun\pnpm\x.exe", &SourceContext::default()),
            BunInstaller
        );
    }

    #[test]
    fn unc_extended_and_forward_slash_paths() {
        let c = ctx();
        let cases = [
            (r"\\?\C:\Program Files\nodejs\node.exe", NodeInstaller),
            (r"\\?\UNC\server\share\scoop\shims\x.exe", Scoop),
            ("//server/share/volta/bin/node.exe", Volta),
            ("C:/ProgramData/chocolatey/bin/x.exe", Chocolatey),
            ("C:/Users/me/AppData/Roaming/npm/ng.cmd", NpmGlobal),
            ("c:/PROGRAM FILES/NodeJS/node.exe", NodeInstaller),
            ("C:\\Mixed/Slashes\\pnpm/x.exe", PnpmStandalone),
        ];
        for (path, want) in cases {
            assert_eq!(classify(path, &c), want, "{path}");
        }
        let unc_home = SourceContext {
            rigg_home: Some(r"\\server\share\Users\me\AppData\Local\rigg"),
            ..Default::default()
        };
        assert_eq!(
            classify(
                r"\\server\share\Users\me\AppData\Local\rigg\shims\node.exe",
                &unc_home
            ),
            Rigg
        );
    }

    #[test]
    fn env_dirs_match_extended_length_paths() {
        // B10: the path, the env dir, or both may carry the `\\?\` prefix.
        let c = ctx();
        let cases = [
            (r"\\?\C:\Users\me\AppData\Roaming\npm\ng.cmd", NpmGlobal),
            (r"\\?\D:\tools\nvmhome\v20.1.0\node.exe", NvmWindows),
            (r"\\?\D:\nodelink\node.exe", NvmWindows),
            (r"\\?\E:\pn\pnpm.exe", PnpmStandalone),
            (r"\\?\c:/users/me/appdata/roaming/NPM/ng.cmd", NpmGlobal),
        ];
        for (path, want) in cases {
            assert_eq!(classify(path, &c), want, "{path}");
        }
        let c = SourceContext {
            npm_prefix: Some(r"\\?\C:\npm"),
            nvm_home: Some(r"\\?\D:\nvm"),
            nvm_symlink: Some(r"\\?\D:\link"),
            pnpm_home: Some(r"\\?\E:\pn"),
            rigg_home: Some(r"\\?\F:\rh"),
        };
        for (path, want) in [
            (r"C:\npm\ng.cmd", NpmGlobal),
            (r"D:\nvm\v1\node.exe", NvmWindows),
            (r"D:\link\node.exe", NvmWindows),
            (r"E:\pn\pnpm.exe", PnpmStandalone),
            (r"F:\rh\shims\node.exe", Rigg),
            (r"\\?\UNC\srv\share\x.exe", Other),
        ] {
            assert_eq!(classify(path, &c), want, "{path}");
        }
        let unc = SourceContext {
            npm_prefix: Some(r"\\?\UNC\srv\share\npm"),
            ..Default::default()
        };
        assert_eq!(classify(r"\\srv\share\npm\ng.cmd", &unc), NpmGlobal);
    }

    #[test]
    fn unicode_paths_and_usernames() {
        let c = SourceContext {
            npm_prefix: Some("C:\\Users\\JOS\u{c9}\\AppData\\Roaming\\npm"),
            rigg_home: Some("C:\\Users\\\u{65e5}\u{672c}\u{8a9e}\\AppData\\Local\\rigg"),
            ..Default::default()
        };
        // Prefix and path differ in case of a non-ASCII letter.
        assert_eq!(
            classify("c:\\users\\jos\u{e9}\\appdata\\roaming\\NPM\\ng.cmd", &c),
            NpmGlobal
        );
        assert_eq!(
            classify(
                "C:\\Users\\\u{65e5}\u{672c}\u{8a9e}\\scoop\\shims\\x.exe",
                &c
            ),
            Scoop
        );
        assert_eq!(
            classify(
                "C:\\Users\\\u{65e5}\u{672c}\u{8a9e}\\AppData\\Local\\rigg\\shims\\node.exe",
                &c
            ),
            Rigg
        );
        assert_eq!(classify("C:\\\u{130}stanbul\\x.exe", &c), Other);
    }

    #[test]
    fn degenerate_paths_are_other() {
        let c = ctx();
        for p in ["", " ", "\\", "\\\\", "/", "x", "node.exe", "C:", "C:\\"] {
            assert_eq!(classify(p, &c), Other, "{p:?}");
        }
    }

    #[test]
    fn empty_or_separator_only_env_dirs_never_match_everything() {
        for d in ["", "\\", "/", "\\\\", "//"] {
            let c = SourceContext {
                npm_prefix: Some(d),
                nvm_home: Some(d),
                nvm_symlink: Some(d),
                pnpm_home: Some(d),
                rigg_home: Some(d),
            };
            assert_eq!(classify(r"C:\anything\x.exe", &c), Other, "{d:?}");
            assert_eq!(classify(r"\anything\x.exe", &c), Other, "{d:?}");
        }
    }

    #[test]
    fn env_dirs_tolerate_trailing_slashes_and_forward_slashes() {
        let c = SourceContext {
            npm_prefix: Some("C:/Users/me/npm/"),
            pnpm_home: Some(r"E:\pn\\"),
            ..Default::default()
        };
        assert_eq!(classify(r"C:\Users\me\npm\ng.cmd", &c), NpmGlobal);
        assert_eq!(classify(r"E:\pn\pnpm.exe", &c), PnpmStandalone);
        assert_eq!(classify(r"E:\pn2\pnpm.exe", &c), Other);
    }

    #[test]
    fn a_path_equal_to_the_env_dir_itself_is_not_inside_it() {
        let c = SourceContext {
            npm_prefix: Some(r"C:\npm"),
            ..Default::default()
        };
        assert_eq!(classify(r"C:\npm", &c), Other);
        assert_eq!(classify(r"C:\npm\", &c), NpmGlobal);
    }

    #[test]
    fn nvm_by_env_works_without_the_nvm_folder_name() {
        let c = SourceContext {
            nvm_home: Some(r"Z:\versions-of-node"),
            nvm_symlink: Some(r"Z:\current-node"),
            ..Default::default()
        };
        assert_eq!(
            classify(r"Z:\versions-of-node\v22\node.exe", &c),
            NvmWindows
        );
        assert_eq!(classify(r"Z:\current-node\node.exe", &c), NvmWindows);
        assert_eq!(classify(r"Z:\other\node.exe", &c), Other);
    }

    #[test]
    fn very_long_paths() {
        let long = format!(r"C:\{}", r"segment\".repeat(1000));
        let with_home = SourceContext {
            rigg_home: Some(&format!(r"{long}rigg")),
            ..Default::default()
        };
        assert_eq!(
            classify(&format!(r"{long}rigg\shims\node.exe"), &with_home),
            Rigg
        );
        assert_eq!(classify(&format!(r"{long}x.exe"), &ctx()), Other);
        let c = SourceContext {
            npm_prefix: Some(&long),
            ..Default::default()
        };
        assert_eq!(classify(&format!(r"{long}ng.cmd"), &c), NpmGlobal);
    }

    #[test]
    fn a_project_folder_named_rigg_is_not_a_rigg_install() {
        let c = SourceContext::default();
        assert_ne!(
            classify(r"C:\Users\me\projects\rigg\node_modules\.bin\tsc.cmd", &c),
            Rigg
        );
        // Not even with a real home elsewhere.
        assert_ne!(
            classify(r"C:\dev\rigg\node_modules\.bin\tsc.cmd", &ctx()),
            Rigg
        );
    }

    #[test]
    fn rigg_is_decided_by_the_actual_home() {
        let c = SourceContext {
            rigg_home: Some(r"D:\data\rh\"),
            ..Default::default()
        };
        assert_eq!(classify(r"D:\data\rh\shims\node.exe", &c), Rigg);
        assert_eq!(classify(r"d:/DATA/rh/versions/node/22/node.exe", &c), Rigg);
        assert_eq!(classify(r"\\?\D:\data\rh\shims\node.exe", &c), Rigg);
        // A sibling that merely shares the prefix is not under the home.
        assert_ne!(classify(r"D:\data\rh2\shims\node.exe", &c), Rigg);
        assert_ne!(classify(r"D:\data\rh", &c), Rigg);
        // The default location is only rigg when it IS the home.
        assert_ne!(
            classify(r"C:\Users\me\AppData\Local\rigg\shims\node.exe", &c),
            Rigg
        );
        // An empty home never matches.
        let empty = SourceContext {
            rigg_home: Some(""),
            ..Default::default()
        };
        assert_ne!(classify(r"C:\rigg\shims\node.exe", &empty), Rigg);
    }

    fn ctx_strategy() -> impl Strategy<
        Value = (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ),
    > {
        let d = prop::option::of(prop_oneof![
            Just(String::new()),
            "[A-Za-z]:[\\\\/][A-Za-z0-9 \u{e9}\u{65e5}\\\\/]{0,12}",
            any::<String>(),
        ]);
        (d.clone(), d.clone(), d.clone(), d)
    }

    proptest! {
        #[test]
        fn never_panics_on_arbitrary_paths_and_contexts(
            path in any::<String>(),
            (a, b, c, d) in ctx_strategy(),
        ) {
            let ctx = SourceContext {
                npm_prefix: a.as_deref(),
                nvm_home: b.as_deref(),
                nvm_symlink: c.as_deref(),
                pnpm_home: d.as_deref(),
                rigg_home: a.as_deref(),
            };
            let _ = classify(&path, &ctx);
        }

        #[test]
        fn slash_direction_does_not_matter(path in "[A-Za-z0-9 .:\\\\/_-]{0,60}") {
            let ctx = ctx();
            let fwd = path.replace('\\', "/");
            prop_assert_eq!(classify(&path, &ctx), classify(&fwd, &ctx));
        }

        #[test]
        fn ascii_case_does_not_matter(path in "[A-Za-z0-9 .:\\\\/_-]{0,60}") {
            let ctx = ctx();
            prop_assert_eq!(classify(&path, &ctx), classify(&path.to_ascii_uppercase(), &ctx));
            prop_assert_eq!(classify(&path, &ctx), classify(&path.to_ascii_lowercase(), &ctx));
        }

        #[test]
        fn anything_under_the_rigg_home_is_rigg(
            home in "[A-Za-z]:\\\\[a-z0-9]{1,8}(\\\\[a-z0-9]{1,8}){0,3}",
            suffix in "[a-z0-9]{1,8}(\\\\[a-z0-9]{1,8}){0,3}",
        ) {
            let ctx = SourceContext { rigg_home: Some(&home), ..Default::default() };
            let p = format!("{home}\\{suffix}");
            prop_assert_eq!(classify(&p, &ctx), Rigg);
            let extended = format!("\\\\?\\{p}");
            prop_assert_eq!(classify(&extended, &ctx), Rigg);
        }

        #[test]
        fn without_a_rigg_home_nothing_is_rigg(path in any::<String>()) {
            prop_assert_ne!(classify(&path, &SourceContext::default()), Rigg);
        }

        #[test]
        fn a_path_inside_the_npm_prefix_is_npm_global_unless_a_higher_rule_fires(
            prefix in "[A-Za-z]:\\\\[a-z0-9]{1,8}(\\\\[a-z0-9]{1,8}){0,3}",
            file in "[a-z0-9]{1,8}\\.cmd",
        ) {
            let ctx = SourceContext { npm_prefix: Some(&prefix), ..Default::default() };
            let p = format!("{prefix}\\{file}");
            let got = classify(&p, &ctx);
            let low = p.to_lowercase();
            if !low.contains("\\rigg\\") && !low.contains("\\program files\\nodejs\\") {
                prop_assert_eq!(got, NpmGlobal);
            }
        }
    }
}
