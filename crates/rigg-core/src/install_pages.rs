//! The official download page of every toolchain (`docs/api/setup.md`, `open_install_page`).

use crate::Result;
use crate::detect::toolchains::ToolchainId;

/// The addresses live here, so the UI can only name a toolchain and never open anything else.
pub fn install_page(id: ToolchainId) -> &'static str {
    match id {
        ToolchainId::Node => "https://nodejs.org/en/download",
        ToolchainId::Dotnet => "https://dotnet.microsoft.com/download",
        ToolchainId::Python => "https://www.python.org/downloads/",
        ToolchainId::Java => "https://adoptium.net/",
        ToolchainId::Go => "https://go.dev/dl/",
        ToolchainId::Rust => "https://www.rust-lang.org/tools/install",
        ToolchainId::Bun => "https://bun.sh/",
        ToolchainId::Deno => "https://deno.com/",
    }
}

/// Open the page in the user's browser.
pub fn open(id: ToolchainId) -> Result<()> {
    crate::platform::open_web_page(install_page(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_toolchain_has_its_own_secure_page() {
        let pages: Vec<_> = ToolchainId::ALL
            .iter()
            .map(|id| install_page(*id))
            .collect();
        for page in &pages {
            assert!(page.starts_with("https://"), "{page}");
        }
        let unique: std::collections::HashSet<_> = pages.iter().collect();
        assert_eq!(unique.len(), pages.len());
    }
}
