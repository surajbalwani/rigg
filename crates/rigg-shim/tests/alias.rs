//! The shim must resolve alias specs (`lts/*`, `lts/<codename>`, `latest`) from `.nvmrc`
//! through the cached release index. The fake "node" exits with the major version taken from
//! its own directory name, so the exit code shows which installed version was launched.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const SHIM: &str = env!("CARGO_BIN_EXE_rigg-shim");

struct Sandbox {
    home: TempDir,
    work: TempDir,
}

impl Sandbox {
    /// A RIGG_HOME with a shims dir holding `node.exe` (the shim) and the fake versions.
    fn new(fake_exe: &Path, versions: &[&str], with_index: bool) -> Self {
        let s = Sandbox {
            home: TempDir::new().unwrap(),
            work: TempDir::new().unwrap(),
        };
        let shims = s.home.path().join("shims");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::copy(SHIM, shims.join("node.exe")).unwrap();
        for v in versions {
            let dir = s.home.path().join("versions").join("node").join(v);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(fake_exe, dir.join("node.exe")).unwrap();
        }
        if with_index {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../rigg-core/src/install/fixtures/index.json");
            let cache = s.home.path().join("cache");
            std::fs::create_dir_all(&cache).unwrap();
            std::fs::copy(fixture, cache.join("index.json")).unwrap();
        }
        s
    }

    fn pin(&self, spec: &str) {
        std::fs::write(self.work.path().join(".nvmrc"), format!("{spec}\n")).unwrap();
    }

    fn run(&self) -> Output {
        Command::new(self.home.path().join("shims").join("node.exe"))
            .current_dir(self.work.path())
            .env("RIGG_HOME", self.home.path())
            .env_remove("RIGG_NODE_VERSION")
            .output()
            .unwrap()
    }
}

/// Compile the fake node once per test (tiny; avoids a cross-package binary dependency).
fn build_fake(dir: &Path) -> PathBuf {
    let src = dir.join("fake.rs");
    std::fs::write(
        &src,
        r#"fn main() {
            let exe = std::env::current_exe().unwrap();
            let name = exe.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
            let major: i32 = name.split('.').next().unwrap().parse().unwrap();
            std::process::exit(major);
        }"#,
    )
    .unwrap();
    let out = dir.join("fake-node.exe");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let st = Command::new(rustc)
        .args(["--edition", "2021", "-O", "-o"])
        .arg(&out)
        .arg(&src)
        .status()
        .expect("rustc available");
    assert!(st.success());
    out
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn aliases_resolve_through_cached_index() {
    let tools = TempDir::new().unwrap();
    let fake = build_fake(tools.path());
    // Fixture: 24.12.0 Krypton, 22.12.0 Jod, 25.0.0 is not LTS.
    let s = Sandbox::new(&fake, &["24.12.0", "22.12.0", "25.0.0"], true);

    s.pin("lts/*");
    assert_eq!(code(&s.run()), 24, "lts/* is the newest LTS");
    s.pin("lts/jod");
    assert_eq!(code(&s.run()), 22);
    s.pin("LTS/Krypton");
    assert_eq!(code(&s.run()), 24);
    s.pin("latest");
    assert_eq!(code(&s.run()), 25);
    // Numeric specs still work.
    s.pin("22");
    assert_eq!(code(&s.run()), 22);
}

#[test]
fn unknown_codename_is_not_installed() {
    let tools = TempDir::new().unwrap();
    let fake = build_fake(tools.path());
    let s = Sandbox::new(&fake, &["24.12.0"], true);
    s.pin("lts/jod");
    let o = s.run();
    assert_eq!(code(&o), 1);
    assert!(stderr(&o).contains("not installed"), "{}", stderr(&o));
}

#[test]
fn without_index_lts_star_uses_newest_installed_and_codename_fails() {
    let tools = TempDir::new().unwrap();
    let fake = build_fake(tools.path());
    let s = Sandbox::new(&fake, &["22.12.0", "24.12.0"], false);
    s.pin("lts/*");
    assert_eq!(code(&s.run()), 24);
    s.pin("lts/jod");
    let o = s.run();
    assert_eq!(code(&o), 1);
    assert!(stderr(&o).contains("not installed"), "{}", stderr(&o));
}
