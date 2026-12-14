//! The built-in tool catalog. Order matters: it is the display order.

use super::{ToolGroup, ToolKind};

pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub package: Option<&'static str>,
    pub bin: &'static str,
    pub group: ToolGroup,
    pub kind: ToolKind,
}

const fn e(
    id: &'static str,
    name: &'static str,
    package: Option<&'static str>,
    bin: &'static str,
    group: ToolGroup,
    kind: ToolKind,
) -> CatalogEntry {
    CatalogEntry {
        id,
        name,
        package,
        bin,
        group,
        kind,
    }
}

use ToolGroup::{Framework as F, Runtime as R, Utility as U};
use ToolKind::{Bundled as B, NpmGlobal as G, Runtime as RT, Standalone as S};

pub static CATALOG: &[CatalogEntry] = &[
    e("node", "Node.js", None, "node", R, RT),
    e("npm", "npm", Some("npm"), "npm", R, B),
    e("npx", "npx", Some("npm"), "npx", R, B),
    e("corepack", "Corepack", Some("corepack"), "corepack", R, B),
    e("pnpm", "pnpm", Some("pnpm"), "pnpm", R, S),
    e("yarn", "Yarn", Some("yarn"), "yarn", R, S),
    e("bun", "Bun", None, "bun", R, RT),
    e("deno", "Deno", None, "deno", R, RT),
    e(
        "angular-cli",
        "Angular CLI",
        Some("@angular/cli"),
        "ng",
        F,
        G,
    ),
    e("nest-cli", "Nest CLI", Some("@nestjs/cli"), "nest", F, G),
    e("vercel", "Vercel CLI", Some("vercel"), "vercel", F, G),
    e(
        "netlify",
        "Netlify CLI",
        Some("netlify-cli"),
        "netlify",
        F,
        G,
    ),
    e(
        "firebase",
        "Firebase CLI",
        Some("firebase-tools"),
        "firebase",
        F,
        G,
    ),
    e("nx", "Nx", Some("nx"), "nx", F, G),
    e("typescript", "TypeScript", Some("typescript"), "tsc", U, G),
    e("tsx", "tsx", Some("tsx"), "tsx", U, G),
    e("nodemon", "nodemon", Some("nodemon"), "nodemon", U, G),
    e("pm2", "PM2", Some("pm2"), "pm2", U, G),
    e(
        "ncu",
        "npm-check-updates",
        Some("npm-check-updates"),
        "ncu",
        U,
        G,
    ),
    e("serve", "serve", Some("serve"), "serve", U, G),
    e(
        "http-server",
        "http-server",
        Some("http-server"),
        "http-server",
        U,
        G,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_and_bins_are_unique_non_empty_and_clean() {
        let mut ids = HashSet::new();
        let mut bins = HashSet::new();
        for c in CATALOG {
            assert!(ids.insert(c.id), "duplicate id {}", c.id);
            assert!(bins.insert(c.bin), "duplicate bin {}", c.bin);
            for s in [c.id, c.name, c.bin] {
                assert!(!s.is_empty());
                assert_eq!(s, s.trim());
            }
            assert!(!c.id.contains(char::is_whitespace), "{}", c.id);
            assert!(
                !c.bin.contains(['\\', '/', '.']),
                "bin is a bare command: {}",
                c.bin
            );
            if let Some(p) = c.package {
                assert!(!p.is_empty() && p == p.trim());
            }
        }
    }

    #[test]
    fn npm_global_entries_have_packages_and_runtimes_do_not() {
        for c in CATALOG {
            match c.kind {
                ToolKind::NpmGlobal => assert!(c.package.is_some(), "{} needs a package", c.id),
                ToolKind::Runtime => assert!(c.package.is_none(), "{} has no npm package", c.id),
                ToolKind::Bundled | ToolKind::Standalone => {}
            }
        }
    }

    #[test]
    fn display_order_groups_runtimes_then_frameworks_then_utilities() {
        let rank = |g: ToolGroup| match g {
            ToolGroup::Runtime => 0,
            ToolGroup::Framework => 1,
            ToolGroup::Utility => 2,
        };
        let ranks: Vec<i32> = CATALOG.iter().map(|c| rank(c.group)).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
        assert_eq!(CATALOG[0].id, "node");
    }

    #[test]
    fn well_known_entries() {
        let get = |id: &str| CATALOG.iter().find(|c| c.id == id).unwrap();
        assert_eq!(get("node").kind, ToolKind::Runtime);
        assert_eq!(get("npm").kind, ToolKind::Bundled);
        assert_eq!(get("npx").package, Some("npm"));
        assert_eq!(get("pnpm").kind, ToolKind::Standalone);
        assert_eq!(get("yarn").kind, ToolKind::Standalone);
        assert_eq!(get("bun").kind, ToolKind::Runtime);
        assert_eq!(get("angular-cli").bin, "ng");
        assert_eq!(get("angular-cli").package, Some("@angular/cli"));
        assert_eq!(get("typescript").bin, "tsc");
        // The UI contract indexes into the list: the first npm-global entry stays at position 8.
        assert_eq!(CATALOG[8].id, "angular-cli");
        assert_eq!(CATALOG.len(), 21);
    }

    #[test]
    fn rigg_managed_tools_are_in_the_catalog() {
        for t in crate::Tool::ALL {
            if matches!(t, crate::Tool::Dotnet) {
                continue; // not detected as a global tool
            }
            assert!(
                CATALOG.iter().any(|c| c.id == t.id()),
                "{t} missing from the catalog"
            );
        }
    }
}
