//! Mapping of every error an action can produce to a [`JobError`].

use super::types::{ErrorCode, JobError};
use crate::Error;
use crate::adopt::AdoptError;
use crate::globals::{GlobalError, NpmFailureKind};
use crate::install;
use crate::movein::MoveError;
use crate::ops::OpError;

const NETWORK_HINT: &str = "Check your internet connection and try again";
const VERIFY_HINT: &str = "The download was discarded. Try again; if it keeps failing, report it";

fn err(code: ErrorCode, message: impl Into<String>, hint: Option<&str>) -> JobError {
    JobError {
        code,
        message: message.into(),
        hint: hint.map(str::to_string),
    }
}

pub fn from_core(e: &Error) -> JobError {
    match e {
        Error::Io { .. } | Error::Config { .. } | Error::Detect(_) | Error::MissingShim(_) => {
            err(ErrorCode::Io, e.to_string(), None)
        }
        Error::NoDataDir => err(ErrorCode::Io, e.to_string(), Some("Set RIGG_HOME")),
        // A release index that does not parse is a bad download, not a bad archive.
        Error::Install(m) if m.starts_with("could not parse") => {
            err(ErrorCode::Network, e.to_string(), Some(NETWORK_HINT))
        }
        Error::Install(_) => err(ErrorCode::Extract, e.to_string(), None),
        Error::Download(_) => err(ErrorCode::Network, e.to_string(), Some(NETWORK_HINT)),
        Error::Verification(m) if m.contains("SHA-256") || m.contains("has no entry for") => {
            err(ErrorCode::Checksum, e.to_string(), Some(VERIFY_HINT))
        }
        Error::Verification(_) => err(ErrorCode::Signature, e.to_string(), Some(VERIFY_HINT)),
        Error::Resolve(_) => err(
            ErrorCode::NoMatch,
            e.to_string(),
            Some("Try lts/* or a listed version (rigg ls-remote)"),
        ),
        Error::InvalidVersion(_) => err(
            ErrorCode::InvalidSpec,
            e.to_string(),
            Some("Use a version like 22, 22.11.0 or lts/*"),
        ),
        Error::Unimplemented(_) => err(ErrorCode::Unsupported, e.to_string(), None),
        Error::Cancelled => err(ErrorCode::Cancelled, "Cancelled", None),
    }
}

pub fn from_op(e: &OpError) -> JobError {
    match e {
        OpError::NotInstalled { spec, .. } => err(
            ErrorCode::NotInstalled,
            e.to_string(),
            Some(&format!(
                "Run: {}",
                install::install_hint("node", spec, false)
            )),
        ),
        OpError::NotInstalledHint { spec, hint } => err(
            ErrorCode::NotInstalled,
            format!("node {spec} is not installed"),
            Some(&format!("Run: {hint}")),
        ),
        OpError::IsDefault { version } => err(
            ErrorCode::IsDefault,
            format!("node v{version} is the global default"),
            Some("Set another default first, or uninstall with force"),
        ),
        OpError::InvalidSpec(m) => err(
            ErrorCode::InvalidSpec,
            m.clone(),
            Some("Use a version like 22, 22.11.0 or lts/*"),
        ),
        OpError::IndexFetch(_) => err(ErrorCode::Network, e.to_string(), Some(NETWORK_HINT)),
        OpError::Core(c) => from_core(c),
    }
}

pub fn unsupported_toolchain(toolchain: &str) -> JobError {
    err(
        ErrorCode::Unsupported,
        format!("{toolchain} cannot be managed yet"),
        Some("Only node can be installed and changed for now"),
    )
}

pub fn from_adopt(e: &AdoptError) -> JobError {
    match e {
        AdoptError::InvalidPath(m) => err(
            ErrorCode::InvalidPath,
            m.clone(),
            Some("Pick the folder that contains node.exe (or node.exe itself)"),
        ),
        AdoptError::Io(m) => err(ErrorCode::Io, m.clone(), None),
        AdoptError::Cancelled => err(ErrorCode::Cancelled, "Cancelled", None),
    }
}

pub fn from_move(e: &MoveError) -> JobError {
    let error = match e {
        MoveError::Stale => err(
            ErrorCode::StalePreview,
            "What is installed on this PC has changed since it was shown, so nothing was changed",
            Some("Look at it again and confirm"),
        ),
        MoveError::Cancelled => err(ErrorCode::Cancelled, "Cancelled", None),
        MoveError::Adopt(e) => from_adopt(e),
        MoveError::Op(e) => from_op(e),
        MoveError::Core(e) => from_core(e),
        MoveError::Path(m) => err(ErrorCode::Io, m.clone(), None),
    };
    // ERROR_DISK_FULL and ERROR_HANDLE_DISK_FULL
    let full = ["(os error 112)", "(os error 39)"];
    if full.iter().any(|code| error.message.contains(code)) {
        return err(
            ErrorCode::Io,
            "There is not enough free space on this disk",
            Some("Free up some space and try again"),
        );
    }
    match error.code {
        ErrorCode::Network => JobError {
            message: "Node.js could not be downloaded".to_string(),
            ..error
        },
        _ => error,
    }
}

pub fn no_machine() -> JobError {
    err(
        ErrorCode::Unsupported,
        "Moving installs is not available here",
        None,
    )
}

pub fn from_global(e: &GlobalError) -> JobError {
    match e {
        GlobalError::NotInstalledNode { version } => err(
            ErrorCode::NotInstalled,
            format!("Node {version} is not installed by rigg"),
            Some(&format!("Run: rigg install node {version}")),
        ),
        GlobalError::NotInstalledPackage {
            package,
            node_version,
        } => err(
            ErrorCode::NotInstalled,
            format!("{package} is not installed for Node {node_version}"),
            Some(&format!(
                "Run: rigg global install {package} --node {node_version}"
            )),
        ),
        GlobalError::InvalidSpec(m) => err(ErrorCode::InvalidSpec, m.clone(), None),
        GlobalError::Npm(f) => {
            let code = match f.kind {
                NpmFailureKind::NoMatch => ErrorCode::NoMatch,
                NpmFailureKind::Network => ErrorCode::Network,
                NpmFailureKind::Other => ErrorCode::Io,
            };
            err(code, f.message.clone(), None)
        }
        GlobalError::Cancelled => err(ErrorCode::Cancelled, "Cancelled", None),
        GlobalError::Io(m) => err(ErrorCode::Io, m.clone(), None),
    }
}

pub fn busy(message: String) -> JobError {
    err(
        ErrorCode::Busy,
        message,
        Some("Wait for it to finish, or cancel it"),
    )
}

pub fn internal(message: String) -> JobError {
    err(ErrorCode::Io, message, None)
}
