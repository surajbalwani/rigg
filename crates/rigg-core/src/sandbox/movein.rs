//! The pretend machine behind moving installs in (`docs/api/move.md`, `docs/api/sandbox.md`).
//! Nothing outside the sandbox is ever run or deleted.

use super::{Sandbox, SandboxStore, lookup};
use crate::movein::{InstallRecord, Machine, Product, RecycleError};
use crate::setup::PathStore;
use crate::{Error, Result, platform};
use std::path::Path;

/// `machine.json` and the sandbox's folders as a [`Machine`].
pub struct SandboxMachine<'a> {
    sandbox: &'a Sandbox,
    store: SandboxStore<'a>,
}

impl Sandbox {
    pub fn machine(&self) -> SandboxMachine<'_> {
        SandboxMachine {
            sandbox: self,
            store: SandboxStore(self),
        }
    }
}

impl SandboxMachine<'_> {
    fn inside(&self, path: &Path) -> bool {
        super::check_target(self.sandbox.root(), path).is_ok()
    }
}

fn no_program(program: &Path) -> Error {
    Error::Detect(format!(
        "developer mode has no pretend program at {}",
        program.display()
    ))
}

impl Machine for SandboxMachine<'_> {
    fn env(&self, name: &str) -> Option<String> {
        let machine = self.sandbox.load().ok()?;
        let environment = self.sandbox.environment(&machine, std::env::vars_os());
        lookup(&environment, name).filter(|v| !v.is_empty())
    }

    fn paths(&self) -> &dyn PathStore {
        &self.store
    }

    fn products(&self) -> Result<Vec<Product>> {
        Ok(self
            .sandbox
            .load()?
            .products
            .into_iter()
            .map(|p| Product {
                code: p.code,
                name: p.name,
                version: p.version,
                uninstall: p.uninstall,
                per_user: false,
            })
            .collect())
    }

    fn records(&self) -> Result<Vec<InstallRecord>> {
        Ok(self
            .sandbox
            .load()?
            .records
            .into_iter()
            .map(|r| InstallRecord {
                dir: r.dir,
                version: r.version,
            })
            .collect())
    }

    fn run_msi(&self, code: &str) -> Result<Option<i32>> {
        let machine = self.sandbox.load()?;
        // Windows Installer's own codes: the user said no, and nothing to uninstall.
        if machine.failures.permission {
            return Ok(Some(1602));
        }
        let Some(product) = machine.products.iter().find(|p| p.code == code) else {
            return Ok(Some(1605));
        };
        let dirs: Vec<&str> = machine
            .records
            .iter()
            .filter(|r| r.version == product.version)
            .map(|r| r.dir.as_str())
            .collect();
        for dir in &dirs {
            self.sandbox.delete(Path::new(dir))?;
        }
        self.sandbox.update(|m| {
            for dir in &dirs {
                m.machine_path = platform::remove_path_entry(&m.machine_path, dir);
            }
            m.records.retain(|r| r.version != product.version);
            m.products.retain(|p| p.code != code);
        })?;
        Ok(Some(0))
    }

    fn run_uninstaller(&self, exe: &Path, _args: &[&str]) -> Result<Option<i32>> {
        Err(no_program(exe))
    }

    fn run_manager(&self, program: &Path, _args: &[&str]) -> Result<Option<i32>> {
        Err(no_program(program))
    }

    fn recycle(&self, folder: &Path) -> std::result::Result<(), RecycleError> {
        self.sandbox
            .delete(folder)
            .map_err(|e| RecycleError::Failed(e.to_string()))
    }

    fn remove_link(&self, link: &Path) -> Result<()> {
        // The guarded delete removes a link without following it.
        self.sandbox.delete(link)
    }

    fn remove_variable(&self, name: &str) -> Result<()> {
        self.sandbox.update(|m| {
            m.env.retain(|k, _| !k.eq_ignore_ascii_case(name));
        })
    }

    fn node_version(&self, exe: &Path) -> Option<String> {
        if !self.inside(exe) {
            return None;
        }
        let out = crate::adopt::real_node_version(exe).ok()?;
        crate::adopt::parse_node_version(&out)
    }
}
