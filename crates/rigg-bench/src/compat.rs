//! Compatibility through the shims: execPath, npm, npx, native addon build.

use crate::common::*;
use std::process::Command;
use std::time::Duration;

fn shim_with_path(l: &Layout, tool: &str) -> Command {
    let mut c = l.shim_cmd(&l.home, tool);
    // Shims dir first on PATH, as a real install would have it.
    let mut path = rigg_core::paths::shims_dir_in(&l.home).into_os_string();
    path.push(";");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    c.env("PATH", path);
    c
}

pub fn run_compat(l: &Layout, native: bool) -> Result<Vec<Check>, String> {
    let version = l.node_version()?;
    let mut checks = Vec::new();
    let t = Duration::from_secs(60);

    // process.execPath must be the real node, not a shim.
    let mut c = shim_with_path(l, "node");
    c.args(["-p", "process.execPath"]);
    let r = run(&mut c, t).map_err(|e| e.to_string())?;
    let exec_path = r.stdout.trim().to_string();
    let lower = exec_path.to_ascii_lowercase();
    let ok = r.code == Some(0)
        && !lower.contains("\\bin\\node.exe")
        && lower.ends_with(&format!("\\versions\\node\\{version}\\node.exe"));
    checks.push(Check::new(
        "node -p process.execPath is the real path",
        ok,
        format!("{exec_path} ({:.0} ms)", ms(r.elapsed)),
    ));

    // npm / npx versions, compared with the real ones.
    for tool in ["npm", "npx"] {
        let mut c = shim_with_path(l, tool);
        c.arg("--version");
        let r = run(&mut c, t).map_err(|e| e.to_string())?;
        let mut real = Command::new(r"C:\Program Files\nodejs\node.exe");
        real.arg(format!(
            r"C:\Program Files\nodejs\node_modules\npm\bin\{tool}-cli.js"
        ))
        .arg("--version")
        .current_dir(&l.work);
        let rr = run(&mut real, t).map_err(|e| e.to_string())?;
        let v = r.stdout.trim().to_string();
        let ok = r.code == Some(0) && !v.is_empty() && v == rr.stdout.trim();
        checks.push(Check::new(
            format!("{tool} --version via shim"),
            ok,
            format!(
                "{v} (real: {}) {:.0} ms; stderr: {}",
                rr.stdout.trim(),
                ms(r.elapsed),
                r.stderr.trim()
            ),
        ));
    }

    // npm config get prefix.
    let mut c = shim_with_path(l, "npm");
    c.args(["config", "get", "prefix"]);
    let r = run(&mut c, t).map_err(|e| e.to_string())?;
    let mut real = Command::new(r"C:\Program Files\nodejs\node.exe");
    real.args([
        r"C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js",
        "config",
        "get",
        "prefix",
    ])
    .current_dir(&l.work);
    let rr = run(&mut real, t).map_err(|e| e.to_string())?;
    checks.push(Check::new(
        "npm config get prefix via shim",
        r.code == Some(0) && !r.stdout.trim().is_empty(),
        format!(
            "{} (direct real node: {}) {:.0} ms",
            r.stdout.trim(),
            rr.stdout.trim(),
            ms(r.elapsed)
        ),
    ));

    // npm script resolves `node` to the same version (PATH prepend).
    let pkg = l.work.join("compat-pkg");
    let _ = std::fs::create_dir_all(&pkg);
    let _ = std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"compat","version":"1.0.0","scripts":{"which":"node -p process.execPath"}}"#,
    );
    let mut c = shim_with_path(l, "npm");
    c.args(["run", "--silent", "which"]).current_dir(&pkg);
    let r = run(&mut c, t).map_err(|e| e.to_string())?;
    checks.push(Check::new(
        "npm run script sees the same node",
        r.code == Some(0)
            && r.stdout
                .trim()
                .to_ascii_lowercase()
                .contains(&format!("\\versions\\node\\{version}\\")),
        format!("{} ({:.0} ms)", r.stdout.trim(), ms(r.elapsed)),
    ));
    let _ = safe_remove_tree(&pkg);

    if native {
        let dir = l.root.join("native");
        let _ = safe_remove_tree(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        println!("  running native addon build (bufferutil, needs network + build tools)...");
        let mut c = shim_with_path(l, "npm");
        c.args([
            "install",
            "--build-from-source",
            "--no-save",
            "--no-audit",
            "--no-fund",
            "--prefix",
        ])
        .arg(&dir)
        .arg("bufferutil");
        let r = run(&mut c, Duration::from_secs(600)).map_err(|e| e.to_string())?;
        let built = dir
            .join("node_modules")
            .join("bufferutil")
            .join("build")
            .join("Release")
            .join("bufferutil.node")
            .is_file();
        let tail: String = r
            .stderr
            .lines()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        let mut loaded = false;
        if built {
            let mut c = shim_with_path(l, "node");
            c.arg("-e").arg(format!(
                "require({:?}); console.log('ok')",
                dir.join("node_modules")
                    .join("bufferutil")
                    .to_string_lossy()
                    .replace('\\', "/")
            ));
            loaded = run(&mut c, t)
                .map(|o| o.stdout.trim() == "ok")
                .unwrap_or(false);
        }
        checks.push(Check::new(
            "native addon: npm install --build-from-source bufferutil",
            r.code == Some(0) && built && loaded,
            format!(
                "exit {:?}, bufferutil.node built: {built}, loads: {loaded}, {:.1} s{}",
                r.code,
                r.elapsed.as_secs_f64(),
                if r.code == Some(0) {
                    String::new()
                } else {
                    format!(" ({tail})")
                }
            ),
        ));
        let _ = safe_remove_tree(&dir);
    }
    Ok(checks)
}
