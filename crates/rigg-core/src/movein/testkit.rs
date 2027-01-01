//! A pretend PC in a temporary folder, for the tests of the inventory and the job.

use super::roots::NvmSettings;
use super::{InstallRecord, Machine, Product, RecycleError};
use crate::setup::{MemoryPathStore, PathStore};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const NODE_CODE: &str = "{5A4D0B0C-0000-4000-8000-00000000C0DE}";

#[derive(Default)]
pub struct State {
    pub env: BTreeMap<String, String>,
    pub products: Vec<Product>,
    pub records: Vec<InstallRecord>,
    pub nvm: NvmSettings,
    /// Every change asked of the machine, in order.
    pub calls: Vec<String>,
    /// Exit codes by kind of run (`msi`, `uninstaller`, `manager`); missing means 0.
    pub exit: BTreeMap<&'static str, Option<i32>>,
    /// Folders a run removes when it succeeds, by kind.
    pub removes: BTreeMap<&'static str, Vec<PathBuf>>,
    /// The user PATH an uninstaller leaves behind.
    pub path_after: Option<String>,
    /// `recycle` answers this for folders ending in the key.
    pub recycle_fails: BTreeMap<String, RecycleError>,
}

pub struct Fake {
    pub temp: tempfile::TempDir,
    pub store: MemoryPathStore,
    pub state: Mutex<State>,
}

pub fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A folder with a `node.exe` that "reports" `version`.
pub fn node(dir: &Path, version: &str) {
    write(&dir.join("node.exe"), &format!("EXE-{version}"));
}

pub fn package(node_modules: &Path, name: &str, version: &str) {
    write(
        &node_modules.join(name).join("package.json"),
        &format!(r#"{{"name":"{name}","version":"{version}","bin":{{"{name}":"cli.js"}}}}"#),
    );
    write(&node_modules.join(name).join("cli.js"), "//");
}

impl Fake {
    /// A PC with its usual folders and nothing installed.
    pub fn new() -> Fake {
        let temp = tempfile::tempdir().unwrap();
        let fake = Fake {
            store: MemoryPathStore::new(None, None),
            state: Mutex::new(State::default()),
            temp,
        };
        for (name, dir) in [
            ("USERPROFILE", r"user"),
            ("APPDATA", r"user\AppData\Roaming"),
            ("LOCALAPPDATA", r"user\AppData\Local"),
            ("ProgramFiles", r"Program Files"),
        ] {
            let path = fake.dir(dir);
            std::fs::create_dir_all(&path).unwrap();
            fake.set_env(name, &path.to_string_lossy());
        }
        std::fs::create_dir_all(fake.home()).unwrap();
        fake
    }

    pub fn dir(&self, rel: &str) -> PathBuf {
        self.temp.path().join(rel)
    }

    pub fn home(&self) -> PathBuf {
        self.dir("rigg")
    }

    pub fn set_env(&self, name: &str, value: &str) {
        self.state
            .lock()
            .unwrap()
            .env
            .insert(name.to_ascii_uppercase(), value.to_string());
    }

    pub fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }

    fn call(&self, what: String) {
        self.state.lock().unwrap().calls.push(what);
    }

    fn ran(&self, kind: &'static str) -> Option<i32> {
        let (code, removes) = {
            let s = self.state.lock().unwrap();
            let code = s.exit.get(kind).copied().unwrap_or(Some(0));
            (code, s.removes.get(kind).cloned().unwrap_or_default())
        };
        if code == Some(0) {
            let path_after = self.state.lock().unwrap().path_after.clone();
            if let Some(path) = path_after {
                self.store.set_user(&path);
            }
            for dir in removes {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        code
    }

    /// nvm-windows with these versions; `node` on PATH is `active`, through a folder entry.
    pub fn nvm(&self, versions: &[&str]) -> PathBuf {
        let root = self.dir(r"user\AppData\Roaming\nvm");
        for v in versions {
            node(&root.join(format!("v{v}")), v);
        }
        write(&root.join("settings.txt"), "root: here\r\n");
        self.set_env("NVM_HOME", &root.to_string_lossy());
        root
    }

    /// nvm-windows 2, installed for this user, with its stand-in `node` on PATH.
    pub fn nvm2(&self, versions: &[&str], active: &str) -> PathBuf {
        let root = self.dir(r"user\AppData\Local\Author Software\nvm");
        let installs = root.join("installs");
        for v in versions {
            node(&installs.join(format!("v{v}")), v);
        }
        for file in ["nvm.exe", "proxy.exe", "unins000.exe", r".nodejs\node.exe"] {
            write(&root.join(file), "x");
        }
        self.set_env("NVM_HOME", &root.to_string_lossy());
        self.store
            .set_user(&format!(r"{0};{0}\.nodejs", root.display()));
        let mut s = self.state.lock().unwrap();
        s.nvm = NvmSettings {
            install_root: Some(installs),
            active: Some(active.into()),
        };
        s.products.push(Product {
            code: "nvm_is1".into(),
            name: "NVM for Windows".into(),
            version: "2.1.0".into(),
            uninstall: format!("\"{}\"", root.join("unins000.exe").display()),
            per_user: true,
        });
        root
    }

    /// The Node.js installer: its folder, its record and its product.
    pub fn installer(&self, version: &str) -> PathBuf {
        let dir = self.dir(r"Program Files\nodejs");
        node(&dir, version);
        let mut s = self.state.lock().unwrap();
        s.records.push(InstallRecord {
            dir: format!(r"{}\", dir.display()),
            version: version.into(),
        });
        s.products.push(Product {
            code: NODE_CODE.into(),
            name: "Node.js".into(),
            version: version.into(),
            uninstall: format!("MsiExec.exe /I{NODE_CODE}"),
            per_user: false,
        });
        s.removes.insert("msi", vec![dir.clone()]);
        dir
    }
}

impl Machine for Fake {
    fn env(&self, name: &str) -> Option<String> {
        self.state
            .lock()
            .unwrap()
            .env
            .get(&name.to_ascii_uppercase())
            .cloned()
    }
    fn paths(&self) -> &dyn PathStore {
        &self.store
    }
    fn products(&self) -> crate::Result<Vec<Product>> {
        Ok(self.state.lock().unwrap().products.clone())
    }
    fn records(&self) -> crate::Result<Vec<InstallRecord>> {
        Ok(self.state.lock().unwrap().records.clone())
    }
    fn nvm_settings(&self) -> NvmSettings {
        self.state.lock().unwrap().nvm.clone()
    }
    fn run_msi(&self, code: &str) -> crate::Result<Option<i32>> {
        self.call(format!("msi {code}"));
        Ok(self.ran("msi"))
    }
    fn run_uninstaller(&self, exe: &Path, args: &[&str]) -> crate::Result<Option<i32>> {
        self.call(format!("uninstaller {} {}", exe.display(), args.join(" ")));
        Ok(self.ran("uninstaller"))
    }
    fn run_manager(&self, program: &Path, args: &[&str]) -> crate::Result<Option<i32>> {
        let name = program.file_stem().unwrap().to_string_lossy().into_owned();
        self.call(format!("{name} {}", args.join(" ")));
        Ok(self.ran("manager"))
    }
    fn recycle(&self, folder: &Path) -> Result<(), RecycleError> {
        self.call(format!("recycle {}", folder.display()));
        let failure = {
            let s = self.state.lock().unwrap();
            let path = folder.to_string_lossy();
            s.recycle_fails
                .iter()
                .find(|(end, _)| path.ends_with(end.as_str()))
                .map(|(_, e)| e.clone())
        };
        match failure {
            Some(e) => Err(e),
            None => {
                std::fs::remove_dir_all(folder).map_err(|e| RecycleError::Failed(e.to_string()))
            }
        }
    }
    fn remove_link(&self, link: &Path) -> crate::Result<()> {
        self.call(format!("unlink {}", link.display()));
        let _ = std::fs::remove_dir(link);
        Ok(())
    }
    fn remove_variable(&self, name: &str) -> crate::Result<()> {
        self.call(format!("unset {name}"));
        self.state
            .lock()
            .unwrap()
            .env
            .remove(&name.to_ascii_uppercase());
        Ok(())
    }
    fn node_version(&self, exe: &Path) -> Option<String> {
        let text = std::fs::read_to_string(exe).ok()?;
        text.strip_prefix("EXE-").map(str::to_string)
    }
}
