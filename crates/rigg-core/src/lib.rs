//! rigg-core: shared logic for the rigg CLI, shim and desktop app.

pub mod adopt;
pub mod config;
pub mod detect;
pub mod doctor;
pub mod globals;
pub mod install;
pub mod install_pages;
pub mod installer;
pub mod jobs;
pub mod movein;
pub mod ops;
pub mod paths;
pub mod platform;
pub mod projects;
pub mod provider;
pub mod resolve;
pub mod sandbox;
pub mod setup;
pub mod shims;
pub mod tool;

pub use resolve::{Resolved, Source};
pub use tool::Tool;

/// Errors produced by rigg-core.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error on {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not determine the local data directory (set RIGG_HOME)")]
    NoDataDir,
    #[error("invalid config file {path}: {message}")]
    Config {
        path: std::path::PathBuf,
        message: String,
    },
    /// A version that cannot be a folder name under `versions\<tool>` (a path, `..`, ...).
    #[error("{0:?} is not a valid version name")]
    InvalidVersion(String),
    #[error("{0}")]
    Detect(String),
    #[error("install failed: {0}")]
    Install(String),
    #[error("download failed: {0}")]
    Download(String),
    #[error("verification failed: {0}")]
    Verification(String),
    #[error("{0}")]
    Resolve(String),
    /// `rigg-shim.exe` is not next to the running executable.
    #[error("{0}")]
    MissingShim(String),
    #[error("not implemented: {0}")]
    Unimplemented(&'static str),
    /// The operation was cancelled through its [`install::CancelToken`].
    #[error("cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;
