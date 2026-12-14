//! `rigg global list|install|update|uninstall` (M2.6, `docs/api/global-tools.md`): npm globals
//! per rigg Node version. The logic lives in `rigg_core::globals`; this file picks the Node
//! version, runs the action and prints.

use anyhow::{Result, anyhow, bail};
use rigg_core::globals::{
    self, GlobalAction, GlobalCtx, GlobalEvent, GlobalStage, NpmRunner, RealNpmRunner,
};
use rigg_core::install::CancelToken;
use rigg_core::{Tool, jobs, ops, paths, resolve, shims};
use std::path::Path;
use std::process::ExitCode;

/// What the commands need from the machine (a fake in tests).
pub struct Ctx<'a> {
    pub home: &'a Path,
    pub cwd: &'a Path,
    pub shim_source: Option<&'a Path>,
    pub runner: &'a dyn NpmRunner,
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Install,
    Update,
    Uninstall,
}

/// `typescript`, `typescript@5`, `@angular/cli@19` -> (package, spec).
pub fn parse_package_arg(arg: &str) -> Result<(String, Option<String>), String> {
    let (package, spec) = match arg.rfind('@') {
        Some(i) if i > 0 => (&arg[..i], Some(&arg[i + 1..])),
        _ => (arg, None),
    };
    globals::validate_package(package)?;
    if let Some(s) = spec {
        globals::validate_spec(s)?;
    }
    Ok((package.to_string(), spec.map(str::to_string)))
}

/// The rigg Node version to act on: `--node` (a spec matched against the installed versions),
/// else the version `node` resolves to in the current directory.
pub fn pick_node(ctx: &Ctx, node: Option<&str>) -> Result<String> {
    let spec = match node {
        Some(s) => s.trim().to_string(),
        None => {
            let config = ctx.home.join("config.toml");
            resolve::resolve_with(Tool::Node, ctx.cwd, ctx.env, Some(&config))?
                .ok_or_else(|| {
                    anyhow!("no version of node is configured. Run: rigg default node <version>")
                })?
                .spec
        }
    };
    let installed = ops::installed_sorted(ctx.home)?;
    ops::match_installed(ctx.home, &spec, &installed).ok_or_else(|| {
        ops::OpError::NotInstalledHint {
            hint: rigg_core::install::install_hint("node", &spec, false),
            spec,
        }
        .into()
    })
}

fn commands(bins: &[String]) -> String {
    if bins.is_empty() {
        String::new()
    } else {
        format!(" (commands: {})", bins.join(", "))
    }
}

/// The lines `rigg global list` prints.
pub fn list(ctx: &Ctx, node: Option<&str>, json: bool) -> Result<Vec<String>> {
    let v = pick_node(ctx, node)?;
    let dir = rigg_core::paths::version_dir_in(ctx.home, Tool::Node, &v)?;
    let packages = globals::list_packages(&dir.join("node_modules"));
    if json {
        let out = serde_json::json!({ "nodeVersion": v, "packages": packages });
        return Ok(vec![serde_json::to_string_pretty(&out)?]);
    }
    if packages.is_empty() {
        return Ok(vec![format!("No global packages for Node v{v}.")]);
    }
    let mut lines = vec![format!("Node v{v}")];
    for p in &packages {
        let version = p
            .version
            .as_deref()
            .map(|x| format!(" {x}"))
            .unwrap_or_default();
        let bins = if p.bins.is_empty() {
            String::new()
        } else {
            format!("  ({})", p.bins.join(", "))
        };
        lines.push(format!("  {}{version}{bins}", p.name));
    }
    Ok(lines)
}

/// Run one change; `progress` sees npm's stages and lines. Returns the lines to print.
pub fn change(
    ctx: &Ctx,
    node: Option<&str>,
    kind: Change,
    arg: &str,
    progress: &mut dyn FnMut(&GlobalEvent),
) -> Result<Vec<String>> {
    let (package, spec) = parse_package_arg(arg).map_err(|m| anyhow!(m))?;
    if kind != Change::Install && spec.is_some() {
        bail!("this command takes a package name only (no @version): {arg}");
    }
    let v = pick_node(ctx, node)?;
    let action = match kind {
        Change::Install => GlobalAction::Install {
            package: package.clone(),
            spec,
        },
        Change::Update => GlobalAction::Update {
            package: package.clone(),
        },
        Change::Uninstall => GlobalAction::Uninstall {
            package: package.clone(),
        },
    };
    let gctx = GlobalCtx {
        home: ctx.home,
        shim_source: ctx.shim_source,
        runner: ctx.runner,
    };
    let out = globals::run_global(&gctx, &v, &action, &CancelToken::new(), &mut |e| {
        progress(&e)
    })
    .map_err(|e| {
        let j = jobs::error_from_global(&e);
        match j.hint {
            Some(h) => anyhow!("{}. {h}", j.message),
            None => anyhow!("{}", j.message),
        }
    })?;
    let version = out.version.clone().unwrap_or_default();
    Ok(vec![match kind {
        Change::Install => format!(
            "Installed {package} {version} for Node v{v}{}",
            commands(&out.bins)
        ),
        Change::Update => format!(
            "Updated {package} to {version} for Node v{v}{}",
            commands(&out.bins)
        ),
        Change::Uninstall => format!(
            "Removed {package} from Node v{v}{}",
            commands(&out.removed_bins)
        ),
    }])
}

/// The `rigg global ...` entry point.
pub fn run(
    kind: Option<Change>,
    arg: Option<&str>,
    node: Option<&str>,
    json: bool,
) -> Result<ExitCode> {
    let home = paths::home()?;
    let cwd = crate::ops::cwd()?;
    let src = shims::shim_source().ok();
    let runner = RealNpmRunner::default();
    let env = |n: &str| std::env::var(n).ok();
    let ctx = Ctx {
        home: &home,
        cwd: &cwd,
        shim_source: src.as_deref(),
        runner: &runner,
        env: &env,
    };
    let lines = match (kind, arg) {
        (Some(k), Some(a)) => change(&ctx, node, k, a, &mut |e| match e {
            GlobalEvent::Stage(GlobalStage::Npm) => eprintln!("Running npm…"),
            GlobalEvent::Stage(GlobalStage::Finalize) => eprintln!("Updating shims…"),
            GlobalEvent::Line(l) => eprintln!("  {l}"),
            GlobalEvent::Warn(w) => eprintln!("rigg: warning: {w}"),
        })?,
        _ => list(&ctx, node, json)?,
    };
    for l in lines {
        outln!("{l}");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigg_core::globals::{FnRunner, NpmRun, NpmRunError};
    use std::path::PathBuf;

    fn write_pkg(vdir: &Path, name: &str, version: &str, bins: &str) {
        let d = vdir.join("node_modules").join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("package.json"),
            format!(r#"{{"name":"{name}","version":"{version}","bin":{bins}}}"#),
        )
        .unwrap();
    }

    struct T {
        home: tempfile::TempDir,
        work: tempfile::TempDir,
        shim: PathBuf,
    }

    impl T {
        fn new() -> T {
            let home = tempfile::tempdir().unwrap();
            let shim = home.path().join("rigg-shim.exe");
            std::fs::write(&shim, b"shim").unwrap();
            T {
                home,
                work: tempfile::tempdir().unwrap(),
                shim,
            }
        }
        fn version(&self, v: &str) -> PathBuf {
            let d = self.home.path().join("versions/node").join(v);
            std::fs::create_dir_all(&d).unwrap();
            d
        }
        fn default(&self, spec: &str) {
            std::fs::write(
                self.home.path().join("config.toml"),
                format!("[defaults]\nnode = \"{spec}\"\n"),
            )
            .unwrap();
        }
        fn ctx<'a>(
            &'a self,
            runner: &'a dyn NpmRunner,
            env: &'a dyn Fn(&str) -> Option<String>,
        ) -> Ctx<'a> {
            Ctx {
                home: self.home.path(),
                cwd: self.work.path(),
                shim_source: Some(&self.shim),
                runner,
                env,
            }
        }
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn panics() -> impl NpmRunner {
        FnRunner(
            |_: &Path,
             _: &[String],
             _: &mut dyn FnMut(&str),
             _: &CancelToken|
             -> Result<NpmRun, NpmRunError> { panic!("npm must not run") },
        )
    }

    fn installing() -> impl NpmRunner {
        FnRunner(
            |vd: &Path, args: &[String], on_line: &mut dyn FnMut(&str), _: &CancelToken| {
                if args[0] == "uninstall" {
                    std::fs::remove_dir_all(vd.join("node_modules/typescript")).unwrap();
                } else {
                    write_pkg(
                        vd,
                        "typescript",
                        "5.6.2",
                        r#"{"tsc":"bin/tsc","tsserver":"bin/s"}"#,
                    );
                }
                on_line("npm info hello");
                Ok(NpmRun {
                    code: Some(0),
                    ..NpmRun::default()
                })
            },
        )
    }

    #[test]
    fn package_arguments() {
        let p = |a: &str| parse_package_arg(a);
        assert_eq!(p("typescript"), Ok(("typescript".into(), None)));
        assert_eq!(
            p("typescript@5.6"),
            Ok(("typescript".into(), Some("5.6".into())))
        );
        assert_eq!(p("@angular/cli"), Ok(("@angular/cli".into(), None)));
        assert_eq!(
            p("@angular/cli@^19"),
            Ok(("@angular/cli".into(), Some("^19".into())))
        );
        assert_eq!(
            p("typescript@latest"),
            Ok(("typescript".into(), Some("latest".into())))
        );
        for bad in [
            "",
            "typescript@",
            "@angular/cli@",
            "@",
            "Bad Name",
            "a&b",
            "x@1 2",
        ] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_node_version_comes_from_the_flag_or_the_directory() {
        let t = T::new();
        t.version("20.1.0");
        t.version("22.5.0");
        let r = panics();
        let ctx = t.ctx(&r, &no_env);
        // Nothing configured.
        let e = pick_node(&ctx, None).unwrap_err().to_string();
        assert!(e.contains("no version of node is configured"), "{e}");
        // The global default.
        t.default("20");
        assert_eq!(pick_node(&ctx, None).unwrap(), "20.1.0");
        // A project file beats it.
        std::fs::write(t.work.path().join(".nvmrc"), "22\n").unwrap();
        assert_eq!(pick_node(&ctx, None).unwrap(), "22.5.0");
        // The flag beats everything; partial specs are matched.
        assert_eq!(pick_node(&ctx, Some("20")).unwrap(), "20.1.0");
        assert_eq!(pick_node(&ctx, Some("v22.5.0")).unwrap(), "22.5.0");
        // Not installed.
        let e = pick_node(&ctx, Some("18")).unwrap_err().to_string();
        assert!(e.contains("node 18 is not installed"), "{e}");
        std::fs::write(t.work.path().join(".nvmrc"), "16\n").unwrap();
        let e = pick_node(&ctx, None).unwrap_err().to_string();
        assert!(e.contains("node 16 is not installed"), "{e}");
        // The environment override.
        let env = |n: &str| (n == "RIGG_NODE_VERSION").then(|| "20".to_string());
        let ctx = t.ctx(&r, &env);
        assert_eq!(pick_node(&ctx, None).unwrap(), "20.1.0");
    }

    #[test]
    fn list_prints_packages_per_version_or_json() {
        let t = T::new();
        let v = t.version("22.5.0");
        t.default("22");
        let r = panics();
        let ctx = t.ctx(&r, &no_env);
        assert_eq!(
            list(&ctx, None, false).unwrap(),
            ["No global packages for Node v22.5.0."]
        );
        write_pkg(
            &v,
            "typescript",
            "5.6.2",
            r#"{"tsc":"bin/tsc","tsserver":"bin/s"}"#,
        );
        write_pkg(&v, "left-pad", "1.3.0", "null");
        assert_eq!(
            list(&ctx, None, false).unwrap(),
            [
                "Node v22.5.0",
                "  left-pad 1.3.0",
                "  typescript 5.6.2  (tsc, tsserver)"
            ]
        );
        let j = list(&ctx, Some("22.5.0"), true).unwrap().join("\n");
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert_eq!(v["nodeVersion"], "22.5.0");
        assert_eq!(v["packages"][1]["name"], "typescript");
        assert_eq!(v["packages"][1]["bins"][1], "tsserver");
    }

    #[test]
    fn install_update_uninstall_run_npm_and_print_the_outcome() {
        let t = T::new();
        t.version("22.5.0");
        t.default("22");
        let r = installing();
        let ctx = t.ctx(&r, &no_env);
        let mut seen = Vec::new();
        let out = change(&ctx, None, Change::Install, "typescript@5.6.2", &mut |e| {
            seen.push(e.clone())
        })
        .unwrap();
        assert_eq!(
            out,
            ["Installed typescript 5.6.2 for Node v22.5.0 (commands: tsc, tsserver)"]
        );
        assert_eq!(
            seen,
            vec![
                GlobalEvent::Stage(GlobalStage::Npm),
                GlobalEvent::Line("npm info hello".into()),
                GlobalEvent::Stage(GlobalStage::Finalize)
            ]
        );
        assert!(t.home.path().join("shims/tsc.exe").is_file());
        let out = change(&ctx, None, Change::Update, "typescript", &mut |_| {}).unwrap();
        assert_eq!(
            out,
            ["Updated typescript to 5.6.2 for Node v22.5.0 (commands: tsc, tsserver)"]
        );
        let out = change(
            &ctx,
            Some("22"),
            Change::Uninstall,
            "typescript",
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            out,
            ["Removed typescript from Node v22.5.0 (commands: tsc, tsserver)"]
        );
        assert!(!t.home.path().join("shims/tsc.exe").exists());
    }

    #[test]
    fn errors_use_the_job_wording() {
        let t = T::new();
        t.version("22.5.0");
        t.default("22");
        let r = panics();
        let ctx = t.ctx(&r, &no_env);
        let msg = |kind, arg: &str| {
            change(&ctx, None, kind, arg, &mut |_| {})
                .unwrap_err()
                .to_string()
        };
        assert!(msg(Change::Install, "Bad Name").contains("not a valid npm package name"));
        assert!(msg(Change::Install, "x@1 2").contains("not a valid version"));
        assert!(msg(Change::Update, "x@1").contains("package name only"));
        assert_eq!(
            msg(Change::Uninstall, "typescript"),
            "typescript is not installed for Node 22.5.0. Run: rigg global install typescript --node 22.5.0"
        );
        let e = change(&ctx, Some("20"), Change::Install, "x", &mut |_| {})
            .unwrap_err()
            .to_string();
        assert!(e.contains("node 20 is not installed"), "{e}");

        let fail = FnRunner(
            |_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                Ok(NpmRun {
                    code: Some(1),
                    stderr: vec![
                        "npm error code E404".into(),
                        "npm error 404 Not Found".into(),
                    ],
                    ..NpmRun::default()
                })
            },
        );
        let ctx = t.ctx(&fail, &no_env);
        let e = change(&ctx, None, Change::Install, "nope", &mut |_| {}).unwrap_err();
        assert_eq!(e.to_string(), "404 Not Found");
        let cancelled = FnRunner(
            |_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                Err(NpmRunError::Cancelled)
            },
        );
        let ctx = t.ctx(&cancelled, &no_env);
        let e = change(&ctx, None, Change::Install, "x", &mut |_| {}).unwrap_err();
        assert_eq!(e.to_string(), "Cancelled");
    }
}
