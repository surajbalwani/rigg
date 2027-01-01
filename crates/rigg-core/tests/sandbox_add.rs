//! `sandbox_add`, `sandbox_fail`, `sandbox_reset`, the pretend uninstaller and what detection
//! sees. Everything runs in a temporary folder, without activating the sandbox.
#![cfg(windows)]

#[path = "sandbox_support.rs"]
mod support;

use rigg_core::detect::toolchains::{InstallSource, ToolchainId};
use rigg_core::movein::Machine;
use rigg_core::platform;
use rigg_core::sandbox::{
    AddDeps, ErrorCode, Failures, Sandbox, SandboxKind, SandboxStatus, SandboxStore,
};
use rigg_core::setup::{self, PathStore, SetupEnv};
use std::fs;
use std::path::Path;
use support::{SandboxHost, fake_deps, write_node};

fn open() -> (tempfile::TempDir, Sandbox) {
    let t = tempfile::tempdir().unwrap();
    let sb = Sandbox::open(t.path().join("dev")).unwrap();
    (t, sb)
}

fn add(sb: &Sandbox, kind: SandboxKind, v: &str, globals: bool) -> SandboxStatus {
    sb.add(kind, v, globals, &fake_deps()).unwrap()
}

fn node_installs(sb: &Sandbox) -> Vec<(String, InstallSource, String)> {
    let report = SandboxHost::new(sb).scan();
    let node = report
        .toolchains
        .iter()
        .find(|t| t.id == ToolchainId::Node)
        .unwrap();
    node.installed
        .iter()
        .map(|i| (i.version.clone(), i.source, i.path.clone()))
        .collect()
}

/// Run `f` against the sandbox's pretend PC, without touching this process.
fn with_env<R>(sb: &Sandbox, f: impl FnOnce(&SetupEnv<'_>) -> R) -> R {
    let home = sb.root().join("home");
    let store = SandboxStore(sb);
    f(&SetupEnv {
        store: &store,
        home: &home,
        shim_source: None,
        exists: &|p| p.is_file(),
        process_path: "",
        env: &|_| None,
    })
}

#[test]
fn the_node_installer_puts_everything_where_the_real_one_does() {
    let (_t, sb) = open();
    let status = add(&sb, SandboxKind::NodeInstaller, "26.1.0", false);
    let dir = sb.root().join("Program Files").join("nodejs");
    let prefix = sb.root().join(r"user\AppData\Roaming\npm");
    assert_eq!(
        fs::read_to_string(dir.join(r"node_modules\npm\npmrc"))
            .unwrap()
            .trim(),
        r"prefix=${APPDATA}\npm"
    );
    let m = sb.load().unwrap();
    assert!(platform::path_contains(
        &m.machine_path,
        &dir.display().to_string()
    ));
    assert!(platform::path_contains(
        &m.user_path,
        &prefix.display().to_string()
    ));
    assert_eq!((m.products.len(), m.records.len()), (1, 1));
    assert_eq!(m.products[0].name, "Node.js");
    assert_eq!(m.products[0].version, "26.1.0");
    assert!(prefix.is_dir());

    assert!(status.active);
    assert_eq!(
        status.root.as_deref(),
        Some(sb.root().display().to_string().as_str())
    );
    assert_eq!(status.installs.len(), 1);
    assert_eq!(status.installs[0].kind, SandboxKind::NodeInstaller);
    assert_eq!(status.installs[0].version, "26.1.0");
    assert_eq!(status.installs[0].dir, dir.display().to_string());
    assert!(status.installs[0].globals.is_empty());

    assert_eq!(
        node_installs(&sb),
        vec![(
            "26.1.0".to_string(),
            InstallSource::NodeInstaller,
            dir.join("node.exe").display().to_string()
        )]
    );
    assert!(!sb.root().join(r"tmp\add").exists(), "no scratch is left");
}

#[test]
fn the_node_installer_is_replaced_not_doubled_and_globals_go_to_appdata() {
    let (_t, sb) = open();
    add(&sb, SandboxKind::NodeInstaller, "24.1.0", true);
    let first = sb.load().unwrap();
    let status = add(&sb, SandboxKind::NodeInstaller, "26.1.0", true);
    let m = sb.load().unwrap();
    assert_eq!((m.products.len(), m.records.len()), (1, 1));
    assert_eq!(m.products[0].version, "26.1.0");
    assert_eq!(m.machine_path, first.machine_path);
    assert_eq!(m.user_path, first.user_path);
    assert_eq!(status.installs.len(), 1);
    assert_eq!(status.installs[0].globals, ["cowsay", "semver"]);
    let prefix = sb.root().join(r"user\AppData\Roaming\npm");
    assert!(prefix.join("cowsay.cmd").is_file());
    assert!(prefix.join(r"node_modules\semver\package.json").is_file());
    assert_eq!(node_installs(&sb).len(), 1);
}

#[test]
fn nvm_windows_keeps_versions_and_links_the_one_added_last() {
    let (_t, sb) = open();
    add(&sb, SandboxKind::NvmWindows, "22.1.0", true);
    let status = add(&sb, SandboxKind::NvmWindows, "24.1.0", false);
    let home = sb.root().join(r"user\AppData\Local\nvm");
    let link = sb.root().join(r"nvm4w\nodejs");
    assert!(home.join("v22.1.0").join("node.exe").is_file());
    assert!(home.join("v24.1.0").join("node.exe").is_file());
    let settings = fs::read_to_string(home.join("settings.txt")).unwrap();
    assert!(
        settings.contains(&format!("root: {}", home.display())),
        "{settings}"
    );
    assert!(
        settings.contains(&format!("path: {}", link.display())),
        "{settings}"
    );
    assert_eq!(
        fs::read_to_string(link.join("version.txt")).unwrap(),
        "24.1.0"
    );
    let m = sb.load().unwrap();
    assert_eq!(m.env["NVM_HOME"], home.display().to_string());
    assert_eq!(m.env["NVM_SYMLINK"], link.display().to_string());
    assert_eq!(m.user_path, "%NVM_HOME%;%NVM_SYMLINK%");
    assert!(m.products.is_empty());

    let got: Vec<_> = status
        .installs
        .iter()
        .map(|i| (i.kind, i.version.as_str(), i.globals.len()))
        .collect();
    assert_eq!(
        got,
        [
            (SandboxKind::NvmWindows, "22.1.0", 2),
            (SandboxKind::NvmWindows, "24.1.0", 0)
        ]
    );
    // Every version nvm keeps is listed, not only the linked one.
    assert_eq!(
        node_installs(&sb),
        vec![
            (
                "24.1.0".to_string(),
                InstallSource::NvmWindows,
                link.join("node.exe").display().to_string()
            ),
            (
                "22.1.0".to_string(),
                InstallSource::NvmWindows,
                home.join(r"v22.1.0\node.exe").display().to_string()
            )
        ]
    );
}

fn snapshot(sb: &Sandbox) -> (String, Vec<String>) {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let meta = fs::symlink_metadata(&p).unwrap();
            out.push(p.display().to_string());
            if meta.is_dir() && !platform::is_reparse_point(&meta) {
                walk(&p, out);
            }
        }
    }
    let mut files = Vec::new();
    walk(sb.root(), &mut files);
    files.sort();
    (
        fs::read_to_string(sb.root().join("machine.json")).unwrap(),
        files,
    )
}

#[test]
fn a_failing_step_leaves_no_half_made_install() {
    let (_t, sb) = open();
    add(&sb, SandboxKind::NodeInstaller, "24.1.0", true);
    let before = snapshot(&sb);

    let no_node = AddDeps::new(
        |_, _, _| Err(rigg_core::Error::Resolve("no version matches".into())),
        |_, _, _| Ok(()),
    );
    let e = sb
        .add(SandboxKind::NodeInstaller, "99", false, &no_node)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Io);
    assert!(e.message.contains("no version matches"));

    // Half a node folder, without node.exe.
    let no_exe = AddDeps::new(
        |_, scratch, _| Ok(("26.1.0".into(), scratch.to_path_buf())),
        |_, _, _| Ok(()),
    );
    assert!(
        sb.add(SandboxKind::NvmWindows, "26", false, &no_exe)
            .is_err()
    );

    // A version that is not a folder name.
    let bad = AddDeps::new(
        |_, scratch, _| {
            let dir = scratch.join("x");
            write_node(&dir, "1.0.0");
            Ok((r"..\..".into(), dir))
        },
        |_, _, _| Ok(()),
    );
    assert!(sb.add(SandboxKind::NvmWindows, "26", false, &bad).is_err());

    let npm_fails = AddDeps::new(
        |spec, scratch, _| {
            let dir = scratch.join(spec);
            write_node(&dir, spec);
            Ok((spec.to_string(), dir))
        },
        |_, prefix, _| {
            support::write_globals(prefix);
            Err("npm exploded".into())
        },
    );
    for kind in [SandboxKind::NodeInstaller, SandboxKind::NvmWindows] {
        let e = sb.add(kind, "26.1.0", true, &npm_fails).unwrap_err();
        assert_eq!(e.code, ErrorCode::Io);
        assert!(e.message.contains("npm exploded"), "{}", e.message);
        assert_eq!(snapshot(&sb), before);
    }
}

#[test]
fn a_failure_after_the_files_are_in_place_is_rolled_back() {
    let (_t, sb) = open();
    // Something that is not a link where the nvm link belongs.
    fs::create_dir_all(sb.root().join(r"nvm4w\nodejs")).unwrap();
    let e = sb
        .add(SandboxKind::NvmWindows, "22.1.0", false, &fake_deps())
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Io);
    let home = sb.root().join(r"user\AppData\Local\nvm");
    assert!(!home.join("v22.1.0").exists());
    assert!(!home.join("settings.txt").exists());
    assert_eq!(sb.load().unwrap(), Default::default());

    // machine.json cannot be written: the earlier install is back, the link too.
    fs::remove_dir(sb.root().join(r"nvm4w\nodejs")).unwrap();
    add(&sb, SandboxKind::NvmWindows, "22.1.0", false);
    add(&sb, SandboxKind::NodeInstaller, "24.1.0", false);
    fs::create_dir(sb.root().join("machine.json.tmp")).unwrap();
    assert!(
        sb.add(SandboxKind::NvmWindows, "24.1.0", false, &fake_deps())
            .is_err()
    );
    assert!(
        sb.add(SandboxKind::NodeInstaller, "26.1.0", false, &fake_deps())
            .is_err()
    );
    assert!(!home.join("v24.1.0").exists());
    assert_eq!(
        fs::read_to_string(sb.root().join(r"nvm4w\nodejs\version.txt")).unwrap(),
        "22.1.0"
    );
    assert_eq!(
        fs::read_to_string(sb.root().join(r"Program Files\nodejs\version.txt")).unwrap(),
        "24.1.0"
    );
}

#[test]
fn failure_switches_are_stored_and_reset_turns_them_off_and_keeps_the_cache() {
    let (_t, sb) = open();
    let all = Failures {
        copy: true,
        permission: true,
        offline: true,
    };
    assert_eq!(sb.set_failures(all).unwrap().failures, all);
    assert_eq!(sb.status().unwrap().failures, all);
    sb.set_failures(Failures::default()).unwrap();
    add(&sb, SandboxKind::NodeInstaller, "24.1.0", false);
    add(&sb, SandboxKind::NvmWindows, "22.1.0", false);
    sb.set_failures(all).unwrap();
    fs::write(sb.cache_dir().join("keep.zip"), "x").unwrap();
    fs::create_dir_all(sb.webview_dir()).unwrap();

    let status = sb.reset().unwrap();
    assert!(status.installs.is_empty());
    assert_eq!(status.failures, Failures::default());
    assert!(sb.cache_dir().join("keep.zip").is_file());
    assert!(sb.webview_dir().is_dir());
    assert!(!sb.root().join(r"nvm4w").join("nodejs").exists());
    assert!(!sb.root().join(r"Program Files\nodejs").exists());
    assert!(sb.root().join("tmp").is_dir());
    assert_eq!(sb.load().unwrap(), Default::default());
    add(&sb, SandboxKind::NodeInstaller, "26.1.0", false);
}

/// The running window keeps files open in its temp folder for as long as it lives.
#[cfg(windows)]
#[test]
fn reset_works_while_a_temp_file_is_held_open() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_t, sb) = open();
    let temp = sb
        .environment(&sb.load().unwrap(), Vec::new())
        .into_iter()
        .find(|(k, _)| k == "TEMP")
        .map(|(_, v)| std::path::PathBuf::from(v))
        .unwrap();
    let _held = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(temp.join("held.tmp"))
        .unwrap();
    sb.reset().unwrap();
    assert!(temp.join("held.tmp").is_file());
}

#[test]
fn reset_without_the_marker_deletes_nothing() {
    let (_t, sb) = open();
    fs::remove_file(sb.root().join(rigg_core::sandbox::MARKER)).unwrap();
    assert_eq!(sb.reset().unwrap_err().code, ErrorCode::Io);
    assert!(sb.root().join("home").is_dir());
}

#[test]
fn an_unreadable_machine_is_reported_by_every_command() {
    let (_t, sb) = open();
    fs::write(sb.root().join("machine.json"), "nope").unwrap();
    assert_eq!(sb.status().unwrap_err().code, ErrorCode::Io);
    assert_eq!(
        sb.set_failures(Failures::default()).unwrap_err().code,
        ErrorCode::Io
    );
    let e = sb
        .add(SandboxKind::NvmWindows, "22.1.0", false, &fake_deps())
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Io);
}

#[test]
fn download_failures_and_npm_network_failures_are_offline() {
    let (_t, sb) = open();
    let no_net = AddDeps::new(
        |_, _, _| {
            Err(rigg_core::Error::Download(
                "https://x: io: No such host is known.".into(),
            ))
        },
        |_, _, _| Ok(()),
    );
    let e = sb
        .add(SandboxKind::NvmWindows, "22", false, &no_net)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Offline);
    assert!(e.message.contains("No such host"));
    assert!(e.hint.is_some());
    let npm_no_net = AddDeps::new(
        |spec, scratch, _| {
            let dir = scratch.join(spec);
            write_node(&dir, spec);
            Ok((spec.to_string(), dir))
        },
        |_, _, _| Err("npm error code ENOTFOUND".into()),
    );
    let e = sb
        .add(SandboxKind::NvmWindows, "22.1.0", true, &npm_no_net)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Offline);
}

#[test]
fn only_one_change_runs_at_a_time() {
    let (_t, sb) = open();
    let other = sb.clone();
    let deps = AddDeps::new(
        move |_, _, _| {
            let e = other.reset().unwrap_err();
            assert_eq!(e.code, ErrorCode::Busy);
            Err(rigg_core::Error::Resolve("stop here".into()))
        },
        |_, _, _| Ok(()),
    );
    let e = sb
        .add(SandboxKind::NvmWindows, "22", false, &deps)
        .unwrap_err();
    assert!(e.message.contains("stop here"), "{}", e.message);
}

#[test]
fn removing_the_pretend_node_installer_takes_everything_of_it() {
    let (_t, sb) = open();
    add(&sb, SandboxKind::NodeInstaller, "99.1.2", true);
    let dir = sb
        .root()
        .join(r"Program Files\nodejs")
        .display()
        .to_string();
    let pc = sb.machine();
    assert_eq!(pc.records().unwrap()[0].version, "99.1.2");
    let code = pc.products().unwrap()[0].code.clone();

    // The permission switch gives what a real "No" gives.
    sb.set_failures(Failures {
        permission: true,
        ..Failures::default()
    })
    .unwrap();
    assert_eq!(pc.run_msi(&code).unwrap(), Some(1602));
    assert!(Path::new(&dir).join("node.exe").is_file());

    sb.set_failures(Failures::default()).unwrap();
    assert_eq!(pc.run_msi(&code).unwrap(), Some(0));
    assert!(!Path::new(&dir).exists());
    let m = sb.load().unwrap();
    assert!(m.products.is_empty() && m.records.is_empty());
    assert!(!platform::path_contains(&m.machine_path, &dir));
    assert_eq!(pc.run_msi(&code).unwrap(), Some(1605));
}

#[test]
fn the_pretend_machine_recycles_and_unsets_only_in_the_sandbox() {
    let (t, sb) = open();
    add(&sb, SandboxKind::NvmWindows, "99.1.2", false);
    let pc = sb.machine();
    let nvm = std::path::PathBuf::from(pc.env("NVM_HOME").unwrap());
    let link = std::path::PathBuf::from(pc.env("NVM_SYMLINK").unwrap());
    assert!(nvm.starts_with(sb.root()));
    assert_eq!(
        pc.env("USERPROFILE").unwrap(),
        sb.root().join("user").display().to_string()
    );
    pc.remove_link(&link).unwrap();
    assert!(!link.exists());
    assert!(nvm.join(r"v99.1.2\node.exe").is_file(), "not its target");
    pc.recycle(&nvm).unwrap();
    assert!(!nvm.exists());
    pc.remove_variable("NVM_HOME").unwrap();
    assert!(!sb.load().unwrap().env.contains_key("NVM_HOME"));

    let outside_dir = t.path().join("outside");
    write_node(&outside_dir, "99.1.2");
    assert!(pc.recycle(&outside_dir).is_err());
    assert!(pc.remove_link(&outside_dir).is_err());
    assert_eq!(pc.node_version(&outside_dir.join("node.exe")), None);
    let cmd = outside_dir.join("node.exe");
    assert!(pc.run_uninstaller(&cmd, &[]).is_err());
    assert!(pc.run_manager(&cmd, &[]).is_err());
    assert!(outside_dir.join("node.exe").is_file());
}

#[test]
fn a_record_that_points_outside_the_sandbox_is_never_deleted() {
    let (t, sb) = open();
    add(&sb, SandboxKind::NodeInstaller, "99.1.2", false);
    let outside_dir = t.path().join("outside");
    write_node(&outside_dir, "99.1.2");
    sb.update(|m| m.records[0].dir = outside_dir.display().to_string())
        .unwrap();
    let code = sb.load().unwrap().products[0].code.clone();
    assert!(sb.machine().run_msi(&code).is_err());
    assert!(outside_dir.join("node.exe").is_file());
}

#[test]
fn the_store_reads_and_writes_machine_json() {
    let (_t, sb) = open();
    let s = SandboxStore(&sb);
    assert_eq!(s.read_user().unwrap(), None);
    assert_eq!(s.read_machine().unwrap(), None);
    s.write_user(r"%APPDATA%\npm").unwrap();
    s.broadcast().unwrap();
    assert_eq!(s.read_user().unwrap().as_deref(), Some(r"%APPDATA%\npm"));
    sb.update(|m| m.machine_path = r"%APPDATA%\x".into())
        .unwrap();
    assert_eq!(
        s.read_machine().unwrap().unwrap(),
        sb.root()
            .join(r"user\AppData\Roaming\x")
            .display()
            .to_string()
    );
    let status = with_env(&sb, setup::status).unwrap();
    assert_eq!(status.user_path.current, r"%APPDATA%\npm");
}

#[test]
fn reset_repairs_a_damaged_machine() {
    let (_t, sb) = open();
    fs::write(sb.root().join("machine.json"), "nope").unwrap();
    assert!(sb.reset().unwrap().installs.is_empty());
    assert_eq!(sb.load().unwrap(), Default::default());
}

#[test]
fn a_reset_that_cannot_finish_leaves_a_sandbox_that_still_opens() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_t, sb) = open();
    add(&sb, SandboxKind::NvmWindows, "22.1.0", false);
    let file = sb.root().join("home").join("held");
    let held = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    assert_eq!(sb.reset().unwrap_err().code, ErrorCode::Io);
    assert!(sb.root().join(rigg_core::sandbox::MARKER).is_file());
    Sandbox::open(sb.dev_dir().to_path_buf()).unwrap();
    drop(held);
    assert!(sb.reset().unwrap().installs.is_empty());
}

/// Downloads a real Node.js from nodejs.org and installs two real packages with its npm.
#[test]
#[ignore = "needs the network"]
fn real_node_is_added_with_globals() {
    let (_t, sb) = open();
    let status = sb
        .add(SandboxKind::NodeInstaller, "lts", true, &AddDeps::real())
        .unwrap();
    assert_eq!(status.installs[0].globals, ["cowsay", "semver"]);
    let version = status.installs[0].version.clone();
    assert_eq!(node_installs(&sb)[0].0, version);
    // The archive is kept: the same version again needs no download.
    sb.add(SandboxKind::NvmWindows, &version, false, &AddDeps::real())
        .unwrap();
}
