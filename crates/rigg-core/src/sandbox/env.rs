//! The environment of an active sandbox (`docs/api/sandbox.md`, "Isolation").

use super::{Machine, Sandbox};
use std::collections::BTreeMap;
use std::ffi::OsString;

/// Variables of the real environment that survive, besides the prefixes below.
const ALLOWED: [&str; 9] = [
    "SystemRoot",
    "windir",
    "SystemDrive",
    "ComSpec",
    "PATHEXT",
    "OS",
    "NUMBER_OF_PROCESSORS",
    "COMPUTERNAME",
    "USERNAME",
];
const ALLOWED_PREFIXES: [&str; 4] = ["PROCESSOR_", "WEBVIEW2_", "TAURI_", "RUST_"];
/// Would put the window's storage somewhere else than asked, so it never keeps its value.
const WEBVIEW_FOLDER: &str = "WEBVIEW2_USER_DATA_FOLDER";
pub(super) const OFFLINE: &str = "NPM_CONFIG_OFFLINE";

fn allowed(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ALLOWED.iter().any(|a| a.eq_ignore_ascii_case(name))
        || ALLOWED_PREFIXES.iter().any(|p| upper.starts_with(p))
}

/// Environment variables by name, ignoring case like Windows does.
#[derive(Default)]
struct Vars(BTreeMap<String, (String, OsString)>);

impl Vars {
    fn set(&mut self, name: &str, value: impl Into<OsString>) {
        self.0
            .insert(name.to_ascii_uppercase(), (name.to_string(), value.into()));
    }

    fn get(&self, name: &str) -> Option<String> {
        self.0
            .get(&name.to_ascii_uppercase())
            .map(|(_, v)| v.to_string_lossy().into_owned())
    }
}

/// Replace `%NAME%` like `ExpandEnvironmentStrings`: an unknown name stays as written, and its
/// closing `%` may open the next one.
pub fn expand(value: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            rest = &rest[start..];
            break;
        };
        let name = &after[..end];
        match (!name.is_empty()).then(|| lookup(name)).flatten() {
            Some(found) => {
                out.push_str(&found);
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                out.push_str(name);
                rest = &after[end..];
            }
        }
    }
    out.push_str(rest);
    out
}

impl Sandbox {
    /// The whole environment of this sandbox, given the real one: the allowlist, the sandbox
    /// folders, the machine's extra variables and the pretend PATH.
    pub fn environment(
        &self,
        machine: &Machine,
        parent: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Vec<(String, OsString)> {
        let mut vars = Vars::default();
        for (name, value) in parent {
            if let Some(name) = name.to_str()
                && allowed(name)
            {
                vars.set(name, value);
            }
        }
        if vars.get(WEBVIEW_FOLDER).is_some() {
            vars.set(WEBVIEW_FOLDER, self.webview_dir());
        }
        // The machine's own first: they can never override a sandbox folder.
        for (name, value) in &machine.env {
            if !name.is_empty() && !name.contains(['=', '\0']) && !value.contains('\0') {
                vars.set(name, value);
            }
        }
        let user = self.user_dir();
        let app_data = user.join("AppData");
        vars.set("RIGG_HOME", self.home_dir());
        vars.set("USERPROFILE", &user);
        vars.set("HOME", &user);
        vars.set("APPDATA", app_data.join("Roaming"));
        vars.set("LOCALAPPDATA", app_data.join("Local"));
        vars.set("ProgramFiles", self.program_files());
        vars.set("ProgramFiles(x86)", self.root().join("Program Files (x86)"));
        vars.set("TEMP", self.temp_dir());
        vars.set("TMP", self.temp_dir());
        vars.set("NPM_CONFIG_CACHE", self.cache_dir().join("npm"));
        if machine.failures.offline {
            vars.set(OFFLINE, "true");
        }

        let windows = vars
            .get("SystemRoot")
            .unwrap_or_else(|| r"C:\Windows".into());
        let lookup = |name: &str| vars.get(name);
        let mut path: Vec<String> = [&machine.machine_path, &machine.user_path]
            .iter()
            .flat_map(|p| p.split(';'))
            .filter(|e| !e.trim().is_empty())
            .map(|e| expand(e, &lookup))
            .filter(|e| !e.trim().is_empty() && !e.contains('\0'))
            .collect();
        path.push(format!(r"{windows}\System32"));
        path.push(windows);
        vars.set("PATH", path.join(";"));
        vars.0.into_values().collect()
    }
}
