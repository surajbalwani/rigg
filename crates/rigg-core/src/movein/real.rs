//! This PC, through `platform::*`. In developer mode the sandbox's pretend machine instead.

use super::roots::NvmSettings;
use super::{InstallRecord, Machine, Product, RecycleError};
use crate::platform;
use crate::setup::{PathStore, RealPathStore};
use std::path::Path;
use std::sync::Arc;

struct RealMachine;

/// Windows' "in use by another program" errors.
fn recycle_error(e: crate::Error) -> RecycleError {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    match &e {
        crate::Error::Io { source, .. }
            if matches!(
                source.raw_os_error(),
                Some(SHARING_VIOLATION | LOCK_VIOLATION)
            ) =>
        {
            RecycleError::InUse
        }
        _ => RecycleError::Failed(e.to_string()),
    }
}

impl Machine for RealMachine {
    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    fn paths(&self) -> &dyn PathStore {
        &RealPathStore
    }
    fn products(&self) -> crate::Result<Vec<Product>> {
        platform::installed_products()
    }
    fn records(&self) -> crate::Result<Vec<InstallRecord>> {
        platform::node_installer_records()
    }
    fn nvm_settings(&self) -> NvmSettings {
        platform::nvm_settings()
    }
    fn run_msi(&self, product_code: &str) -> crate::Result<Option<i32>> {
        platform::uninstall_msi(product_code)
    }
    fn run_uninstaller(&self, exe: &Path, args: &[&str]) -> crate::Result<Option<i32>> {
        platform::run_uninstaller(exe, args)
    }
    fn run_manager(&self, program: &Path, args: &[&str]) -> crate::Result<Option<i32>> {
        platform::run_program(program, args)
    }
    fn recycle(&self, folder: &Path) -> Result<(), RecycleError> {
        platform::recycle(folder).map_err(recycle_error)
    }
    fn remove_link(&self, link: &Path) -> crate::Result<()> {
        let io = |source| crate::Error::Io {
            path: link.to_path_buf(),
            source,
        };
        let meta = std::fs::symlink_metadata(link).map_err(io)?;
        if !platform::is_reparse_point(&meta) {
            return Err(io(std::io::Error::other("it is not a link")));
        }
        // Removes the link itself; a folder with contents would be refused.
        std::fs::remove_dir(link).map_err(io)
    }
    fn remove_variable(&self, name: &str) -> crate::Result<()> {
        platform::remove_user_variable(name)
    }
    fn node_version(&self, exe: &Path) -> Option<String> {
        crate::adopt::real_node_version(exe)
            .ok()
            .and_then(|out| crate::adopt::parse_node_version(&out))
    }
}

/// The machine to move installs on: this PC, or the sandbox while developer mode is on.
pub fn this_machine() -> Arc<dyn Machine> {
    match crate::sandbox::active() {
        Some(sandbox) => Arc::new(sandbox.machine()),
        None => Arc::new(RealMachine),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn error(code: i32) -> crate::Error {
        crate::Error::Io {
            path: "x".into(),
            source: io::Error::from_raw_os_error(code),
        }
    }

    #[test]
    fn a_file_held_open_is_in_use_and_anything_else_failed() {
        assert_eq!(recycle_error(error(32)), RecycleError::InUse);
        assert_eq!(recycle_error(error(33)), RecycleError::InUse);
        assert!(matches!(recycle_error(error(5)), RecycleError::Failed(_)));
    }

    #[test]
    fn only_a_link_is_removed_as_a_link() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().join("real");
        std::fs::create_dir(&real).unwrap();
        assert!(RealMachine.remove_link(&real).is_err());
        assert!(real.is_dir());
        #[cfg(windows)]
        {
            std::fs::write(real.join("f"), "x").unwrap();
            let link = t.path().join("link");
            platform::create_junction(&link, &real).unwrap();
            RealMachine.remove_link(&link).unwrap();
            assert!(!link.exists() && real.join("f").is_file());
        }
    }
}
