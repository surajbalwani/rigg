//! Activation changes this process's environment, so it runs in a child process: the test
//! starts itself again with `RIGG_SANDBOX_TEST_CHILD` set.
#![cfg(windows)]

#[path = "sandbox_support.rs"]
mod support;

use rigg_core::adopt::{self, AdoptDeps};
use rigg_core::detect::toolchains::{InstallSource, ToolchainId};
use rigg_core::install::{CancelToken, http};
use rigg_core::movein::{self, LeftReason, MoveMode};
use rigg_core::sandbox::{self, AddDeps, ErrorCode, Failures, SandboxKind};
use rigg_core::setup;
use rigg_core::{Tool, detect, ops, paths, platform};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Command;

const CHILD: &str = "RIGG_SANDBOX_TEST_CHILD";
const NAME: &str = "an_active_sandbox_is_all_rigg_sees";
const V: &str = "99.1.2";

#[test]
fn an_active_sandbox_is_all_rigg_sees() {
    if let Some(home) = std::env::var_os(CHILD) {
        return child(PathBuf::from(home));
    }
    let real_home = tempfile::tempdir().unwrap();
    fs::write(
        real_home.path().join("config.toml"),
        "[developer]\nenabled = true\n",
    )
    .unwrap();
    let before = platform::read_user_path().unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", NAME, "--nocapture"])
        .env(CHILD, real_home.path())
        .env("NVM_HOME", r"C:\real\nvm")
        .output()
        .unwrap();
    let after = platform::read_user_path().unwrap();
    assert_eq!(before, after, "the real user PATH changed");
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        real_home.path().join(r"dev\child-done").is_file(),
        "the child did not run"
    );
}

/// A stand-in for rigg-shim that is gone afterwards: left next to the test binary, it breaks
/// the coverage report, which reads every program there.
struct FakeShim(PathBuf);

impl FakeShim {
    fn new(path: PathBuf) -> Self {
        fs::write(&path, b"shim").unwrap();
        FakeShim(path)
    }
}

impl Drop for FakeShim {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

/// A server that answers every request with "hello".
fn server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/x", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut s) = conn else { continue };
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
            );
        }
    });
    url
}

fn child(real_home: PathBuf) {
    support::fake_node(); // compiled while rustc is still on PATH
    assert!(sandbox::active().is_none());
    assert!(!sandbox::status().unwrap().active);
    assert_eq!(sandbox::current().unwrap_err().code, ErrorCode::NotActive);

    // Off: nothing happens.
    let off = tempfile::tempdir().unwrap();
    assert!(sandbox::start(off.path()).unwrap().is_none());
    assert!(!off.path().join("dev").exists());

    let sb = sandbox::start(&real_home)
        .unwrap()
        .expect("developer mode is on");
    let root = sb.root().to_path_buf();
    assert!(root.starts_with(&real_home));
    assert!(sandbox::active().is_some());
    assert_eq!(paths::home().unwrap(), root.join("home"));
    assert_eq!(PathBuf::from(env("USERPROFILE")), root.join("user"));
    assert_eq!(env("NVM_HOME"), "");
    assert!(
        std::env::var_os(CHILD).is_none(),
        "the parent's variables are gone"
    );
    assert!(std::env::current_dir().unwrap().starts_with(&root));

    // The second line of defence. Broadcast first: it is harmless if it were to get through.
    let refused = |r: rigg_core::Result<()>| {
        let e = r.expect_err("refused while developer mode is on");
        assert!(e.to_string().contains("developer mode"), "{e}");
    };
    refused(platform::broadcast_env_change());
    refused(platform::write_user_path(r"C:\x"));
    refused(platform::add_dir_to_user_path(&root).map(|_| ()));
    refused(platform::uninstall_msi("{00000000-0000-0000-0000-000000000000}").map(|_| ()));
    refused(platform::open_apps_settings());
    let exe = std::env::current_exe().unwrap();
    refused(platform::run_uninstaller(&exe, &["--list"]).map(|_| ()));
    refused(platform::run_program(&exe, &["--list"]).map(|_| ()));
    refused(platform::recycle(&root));
    refused(platform::remove_user_variable("NVM_HOME"));

    // A situation: reset, add, set up, switch failures on. No restart in between.
    sb.reset().unwrap();
    sb.add(SandboxKind::NodeInstaller, V, true, &support::fake_deps())
        .unwrap();
    let dir = root.join(r"Program Files\nodejs").display().to_string();
    assert!(
        platform::path_contains(&env("PATH"), &dir),
        "PATH was rebuilt"
    );
    // Checked before anything writes: setup sees machine.json, not the registry.
    let status = setup::real_status().unwrap();
    let machine = sb.load().unwrap();
    assert_eq!(status.user_path.current, machine.user_path);
    assert_eq!(status.shadowed_by.len(), 1, "{:?}", status.shadowed_by);
    assert_eq!(status.shadowed_by[0].dir, dir);
    assert_eq!(status.shadowed_by[0].source, InstallSource::NodeInstaller);

    // Both scans.
    let tools = detect::toolchains::scan_toolchains().unwrap();
    let node = tools
        .toolchains
        .iter()
        .find(|t| t.id == ToolchainId::Node)
        .unwrap();
    assert_eq!(node.installed.len(), 1, "{:?}", node.installed);
    assert_eq!(node.installed[0].version, V);
    assert!(node.installed[0].path.starts_with(&dir));
    let globals = detect::scan_global_tools().unwrap();
    assert_eq!(globals.node.unwrap().version, V);
    let shared = globals.shared_globals.unwrap();
    assert!(PathBuf::from(&shared.prefix).starts_with(&root));
    assert_eq!(shared.packages.len(), 2);

    // Setup writes only machine.json, and the process PATH follows.
    // The test binary has no rigg-shim next to it: put one there for as long as this runs.
    let _shim = setup::real_status()
        .unwrap()
        .shim_source
        .is_none()
        .then(|| {
            let exe = std::env::current_exe().unwrap();
            FakeShim::new(exe.with_file_name(rigg_core::shims::SHIM_SOURCE_NAME))
        });
    let applied = setup::real_apply(&machine.user_path).unwrap();
    assert!(applied.path_changed);
    let shims = root.join(r"home\bin").display().to_string();
    assert!(platform::path_contains(
        &sb.load().unwrap().user_path,
        &shims
    ));
    assert!(
        platform::path_contains(&env("PATH"), &shims),
        "PATH was rebuilt"
    );

    // Failures.
    sb.set_failures(Failures {
        copy: true,
        permission: true,
        offline: true,
    })
    .unwrap();
    assert_eq!(env("NPM_CONFIG_OFFLINE"), "true");
    let url = server();
    let e = http::get_bytes(&http::agent(), &url, 100).unwrap_err();
    assert!(e.to_string().starts_with("download failed: "), "{e}");
    assert!(e.to_string().contains("No such host"), "{e}");
    let dest = root.join("tmp").join("file");
    let e = http::download(
        &http::agent(),
        &url,
        &dest,
        Default::default(),
        &mut |_, _| {},
    )
    .unwrap_err();
    assert!(e.to_string().contains("No such host"), "{e}");
    assert!(!dest.exists());
    // A version that is not in the cache cannot be added without internet.
    let e = sb
        .add(SandboxKind::NvmWindows, "24", false, &AddDeps::real())
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Offline, "{}", e.message);

    let deps = AdoptDeps::new(
        |exe| {
            fs::read_to_string(exe.with_file_name("version.txt"))
                .map(|v| format!("v{v}"))
                .map_err(|e| e.to_string())
        },
        |_| None,
    );
    let home = paths::home().unwrap();
    let from = root.join(r"Program Files\nodejs");
    let e = adopt::adopt(&home, &from, &deps, &|_| {}, &CancelToken::new()).unwrap_err();
    assert!(e.to_string().contains("os error 112"), "{e}");
    assert!(!home.join(r"versions\node").join(V).exists());
    assert_eq!(
        fs::read_dir(home.join(r"versions\node")).unwrap().count(),
        0
    );

    sb.set_failures(Failures {
        permission: true,
        ..Failures::default()
    })
    .unwrap();
    assert_eq!(env("NPM_CONFIG_OFFLINE"), "");
    assert_eq!(
        http::get_bytes(&http::agent(), &url, 100).unwrap(),
        b"hello"
    );
    adopt::adopt(&home, &from, &deps, &|_| {}, &CancelToken::new()).unwrap();
    assert!(
        paths::version_dir_in(&home, Tool::Node, V)
            .unwrap()
            .join("node.exe")
            .is_file()
    );

    // Moving in, against the pretend machine. The pretend installer says "no" first.
    let mut job = ops::Env::new(home.clone());
    job.adopt_deps = deps.clone();
    let shim = FakeShim::new(real_home.join(rigg_core::shims::SHIM_SOURCE_NAME));
    job.shim_source = Some(shim.0.clone());
    let pc = movein::this_machine();
    let go = |job: &ops::Env, mode| {
        let id = movein::scan(pc.as_ref(), &home).unwrap().id;
        movein::run(job, pc.as_ref(), mode, &id, &CancelToken::new(), &|_| {}).unwrap()
    };
    let moved = go(&job, MoveMode::Everything);
    assert_eq!(moved.left.len(), 1, "{:?}", moved.left);
    assert_eq!(moved.left[0].reason, LeftReason::Declined);
    sb.set_failures(Failures::default()).unwrap();
    let moved = go(&job, MoveMode::Everything);
    assert_eq!(moved.left, []);
    assert!(!PathBuf::from(&dir).exists());
    assert!(!platform::path_contains(&env("PATH"), &dir));
    assert!(setup::real_status().unwrap().shadowed_by.is_empty());

    // Everything, from nvm.
    sb.reset().unwrap();
    sb.add(SandboxKind::NvmWindows, V, true, &support::fake_deps())
        .unwrap();
    let nvm = PathBuf::from(env("NVM_HOME"));
    let moved = go(&job, MoveMode::Everything);
    assert_eq!(moved.left, []);
    assert_eq!(moved.tools, ["cowsay", "semver"]);
    assert!(!nvm.exists());
    assert_eq!(env("NVM_HOME"), "");
    assert_eq!(env("NVM_SYMLINK"), "");
    assert!(!platform::path_contains(
        &sb.load().unwrap().user_path,
        "%NVM_HOME%"
    ));

    // Start fresh, from both. The latest release comes from a seeded cache.
    for kind in [SandboxKind::NvmWindows, SandboxKind::NodeInstaller] {
        sb.reset().unwrap();
        sb.add(kind, V, true, &support::fake_deps()).unwrap();
        fs::create_dir_all(home.join("cache")).unwrap();
        fs::write(
            home.join(r"cache\index.json"),
            format!(
                r#"[{{"version":"v{V}","date":"2025-01-01","files":["win-x64-zip"],"lts":false}}]"#
            ),
        )
        .unwrap();
        support::write_node(&paths::version_dir_in(&home, Tool::Node, V).unwrap(), V);
        let moved = go(&job, MoveMode::Fresh);
        assert_eq!(moved.left, [], "{kind:?}");
        assert!(movein::scan(pc.as_ref(), &home).unwrap().groups.is_empty());
    }

    // nvm variables appear and disappear with the machine.
    sb.add(SandboxKind::NvmWindows, V, false, &support::fake_deps())
        .unwrap();
    assert!(!env("NVM_HOME").is_empty());
    sb.reset().unwrap();
    assert_eq!(env("NVM_HOME"), "");
    assert_eq!(env("NVM_SYMLINK"), "");
    assert!(std::env::current_dir().unwrap().starts_with(&root));
    sb.add(SandboxKind::NodeInstaller, V, false, &support::fake_deps())
        .unwrap();

    fs::write(sb.dev_dir().join("child-done"), "").unwrap();
}
