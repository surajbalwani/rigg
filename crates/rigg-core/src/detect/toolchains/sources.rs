//! Install-source classification for toolchains, purely from the path.

use super::types::{InstallSource, ToolchainId};
use crate::detect::source::norm;

/// Environment values relevant to classification.
#[derive(Debug, Default, Clone)]
pub struct SourceCtx<'a> {
    pub rigg_home: Option<&'a str>,
    pub nvm_home: Option<&'a str>,
    pub nvm_symlink: Option<&'a str>,
}

fn under(path: &str, dir: Option<&str>) -> bool {
    let Some(dir) = dir.map(norm) else {
        return false;
    };
    let dir = dir.trim_end_matches('\\');
    !dir.is_empty() && path.starts_with(dir) && path[dir.len()..].starts_with('\\')
}

/// Classify where an install of `tc` at `path` came from.
pub fn classify_install(tc: ToolchainId, path: &str, ctx: &SourceCtx) -> InstallSource {
    let p = norm(path);
    if under(&p, ctx.rigg_home) {
        return InstallSource::Rigg;
    }
    if tc == ToolchainId::Rust {
        return InstallSource::Rustup;
    }
    // Package managers own their directories regardless of toolchain.
    if p.contains("\\chocolatey\\") {
        return InstallSource::Chocolatey;
    }
    if p.contains("\\scoop\\") {
        return InstallSource::Scoop;
    }
    if p.contains("\\winget\\") {
        return InstallSource::Winget;
    }
    match tc {
        ToolchainId::Node => {
            if p.contains("\\program files\\nodejs\\")
                || p.contains("\\program files (x86)\\nodejs\\")
            {
                InstallSource::NodeInstaller
            } else if under(&p, ctx.nvm_home) || under(&p, ctx.nvm_symlink) || p.contains("\\nvm\\")
            {
                InstallSource::NvmWindows
            } else if p.contains("\\fnm") {
                InstallSource::Fnm
            } else if p.contains("\\volta\\") {
                InstallSource::Volta
            } else {
                InstallSource::Other
            }
        }
        ToolchainId::Dotnet => {
            if p.contains("\\microsoft visual studio\\") {
                InstallSource::VisualStudio
            } else if p.contains("\\program files\\dotnet\\")
                || p.contains("\\program files (x86)\\dotnet\\")
            {
                InstallSource::DotnetInstaller
            } else {
                InstallSource::Other
            }
        }
        ToolchainId::Python => {
            if p.contains("\\windowsapps\\pythonsoftwarefoundation") {
                InstallSource::MicrosoftStore
            } else if p.contains("\\uv\\python\\") {
                InstallSource::Uv
            } else if p.contains("\\.pyenv\\") {
                InstallSource::PyenvWin
            } else if [
                "\\anaconda3\\",
                "\\miniconda3\\",
                "\\miniforge3\\",
                "\\mambaforge\\",
            ]
            .iter()
            .any(|d| p.contains(d))
            {
                InstallSource::Conda
            } else if p.contains("\\programs\\python\\") || is_all_users_python(&p) {
                InstallSource::PythonOrg
            } else {
                InstallSource::Other
            }
        }
        _ => InstallSource::Other,
    }
}

/// `C:\Program Files\Python312\python.exe`, the python.org "install for all users" layout.
fn is_all_users_python(p: &str) -> bool {
    for marker in ["\\program files\\python", "\\program files (x86)\\python"] {
        if let Some(i) = p.find(marker) {
            let rest = &p[i + marker.len()..];
            return rest.starts_with(|c: char| c.is_ascii_digit());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use InstallSource::*;
    use ToolchainId::*;
    use proptest::prelude::*;

    fn ctx() -> SourceCtx<'static> {
        SourceCtx {
            rigg_home: Some(r"C:\Users\me\AppData\Local\rigg"),
            nvm_home: Some(r"D:\nvmhome"),
            nvm_symlink: Some(r"D:\nodelink"),
        }
    }

    #[test]
    fn every_rule() {
        let c = ctx();
        let cases = [
            (
                Node,
                r"C:\Users\me\AppData\Local\rigg\versions\node\24.1.0\node.exe",
                Rigg,
            ),
            (
                Python,
                r"C:\Users\me\AppData\Local\rigg\versions\python\3.13\python.exe",
                Rigg,
            ),
            (Node, r"C:\Program Files\nodejs\node.exe", NodeInstaller),
            (Node, r"D:\nvmhome\v20.1.0\node.exe", NvmWindows),
            (Node, r"D:\nodelink\node.exe", NvmWindows),
            (
                Node,
                r"C:\Users\me\AppData\Roaming\nvm\v18\node.exe",
                NvmWindows,
            ),
            (
                Node,
                r"C:\Users\me\AppData\Local\fnm_multishells\1\node.exe",
                Fnm,
            ),
            (
                Node,
                r"C:\Users\me\AppData\Local\Volta\tools\node.exe",
                Volta,
            ),
            (Node, r"C:\tools\node.exe", Other),
            (
                Dotnet,
                r"C:\Program Files\dotnet\sdk\10.0.401",
                DotnetInstaller,
            ),
            (
                Dotnet,
                r"C:\Program Files (x86)\dotnet\sdk\8.0.100",
                DotnetInstaller,
            ),
            (Dotnet, r"C:\Users\me\.dotnet\sdk\9.0.100", Other),
            (
                Dotnet,
                r"C:\Program Files\Microsoft Visual Studio\2022\Community\dotnet\dotnet.exe",
                VisualStudio,
            ),
            (
                Python,
                r"C:\Users\me\AppData\Local\Programs\Python\Python312\python.exe",
                PythonOrg,
            ),
            (Python, r"C:\Program Files\Python313\python.exe", PythonOrg),
            (
                Python,
                r"C:\Users\me\AppData\Roaming\uv\python\cpython-3.14.7-windows-x86_64-none\python.exe",
                Uv,
            ),
            (
                Python,
                r"C:\Users\me\.pyenv\pyenv-win\versions\3.11.9\python.exe",
                PyenvWin,
            ),
            (Python, r"C:\Users\me\anaconda3\python.exe", Conda),
            (Python, r"C:\ProgramData\miniconda3\python.exe", Conda),
            (
                Python,
                r"C:\Program Files\WindowsApps\PythonSoftwareFoundation.Python.3.12_3.12.2800.0_x64__qbz5n2kfra8p0\python.exe",
                MicrosoftStore,
            ),
            (Python, r"C:\tools\py\python.exe", Other),
            (
                Rust,
                r"C:\Users\me\.rustup\toolchains\stable-x86_64-pc-windows-msvc",
                Rustup,
            ),
            (Go, r"C:\Program Files\Go\bin\go.exe", Other),
            (Bun, r"C:\Users\me\.bun\bin\bun.exe", Other),
            (Deno, r"C:\Users\me\.deno\bin\deno.exe", Other),
            (
                Java,
                r"C:\ProgramData\chocolatey\lib\temurin\java.exe",
                Chocolatey,
            ),
            (Go, r"C:\Users\me\scoop\apps\go\current\bin\go.exe", Scoop),
            (
                Bun,
                r"C:\Users\me\AppData\Local\Microsoft\WinGet\Links\bun.exe",
                Winget,
            ),
        ];
        for (tc, path, want) in cases {
            assert_eq!(classify_install(tc, path, &c), want, "{tc:?} {path}");
        }
    }

    #[test]
    fn case_and_slash_insensitive() {
        let c = ctx();
        assert_eq!(
            classify_install(
                Python,
                "c:/users/ME/appdata/local/PROGRAMS/python/python312/python.exe",
                &c
            ),
            PythonOrg
        );
        assert_eq!(
            classify_install(Node, r"\\?\C:\Program Files\nodejs\node.exe", &c),
            NodeInstaller
        );
    }

    #[test]
    fn python_prefix_lookalikes_are_not_python_org() {
        let c = SourceCtx::default();
        assert_eq!(
            classify_install(Python, r"C:\Program Files\PythonTools\python.exe", &c),
            Other
        );
        assert_eq!(classify_install(Python, "", &c), Other);
        // Without a rigg home nothing is rigg-managed.
        assert_eq!(
            classify_install(Node, r"C:\Users\me\AppData\Local\rigg\x\node.exe", &c),
            Other
        );
    }

    proptest! {
        #[test]
        fn classification_never_panics(s in "\\PC{0,80}", i in 0usize..8) {
            let c = ctx();
            let _ = classify_install(ToolchainId::ALL[i], &s, &c);
            let _ = classify_install(ToolchainId::ALL[i], &s, &SourceCtx::default());
        }

        #[test]
        fn rust_is_always_rustup_without_a_rigg_home(s in "[a-zA-Z0-9:\\\\._ -]{0,60}") {
            let c = SourceCtx::default();
            prop_assert_eq!(classify_install(ToolchainId::Rust, &s, &c), InstallSource::Rustup);
        }
    }
}
