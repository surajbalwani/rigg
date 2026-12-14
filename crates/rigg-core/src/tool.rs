//! Tool identifiers.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A tool rigg can manage or shim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Node,
    Npm,
    Npx,
    Pnpm,
    Yarn,
    Bun,
    Dotnet,
}

impl Tool {
    /// Every known tool.
    pub const ALL: [Tool; 7] = [
        Tool::Node,
        Tool::Npm,
        Tool::Npx,
        Tool::Pnpm,
        Tool::Yarn,
        Tool::Bun,
        Tool::Dotnet,
    ];

    /// Stable lowercase id, also the shim file stem.
    pub fn id(self) -> &'static str {
        match self {
            Tool::Node => "node",
            Tool::Npm => "npm",
            Tool::Npx => "npx",
            Tool::Pnpm => "pnpm",
            Tool::Yarn => "yarn",
            Tool::Bun => "bun",
            Tool::Dotnet => "dotnet",
        }
    }

    /// Parse an id (case-insensitive). Accepts `nodejs` as an alias of `node`.
    pub fn from_id(id: &str) -> Option<Tool> {
        match id.to_ascii_lowercase().as_str() {
            "node" | "nodejs" => Some(Tool::Node),
            "npm" => Some(Tool::Npm),
            "npx" => Some(Tool::Npx),
            "pnpm" => Some(Tool::Pnpm),
            "yarn" => Some(Tool::Yarn),
            "bun" => Some(Tool::Bun),
            "dotnet" => Some(Tool::Dotnet),
            _ => None,
        }
    }

    /// The tool whose installed versions this tool lives in.
    /// `npm` and `npx` ship inside the Node.js distribution.
    pub fn version_tool(self) -> Tool {
        match self {
            Tool::Npm | Tool::Npx => Tool::Node,
            other => other,
        }
    }

    /// Name of the env var that overrides the version, e.g. `RIGG_NODE_VERSION`.
    pub fn env_var(self) -> String {
        format!(
            "RIGG_{}_VERSION",
            self.version_tool().id().to_ascii_uppercase()
        )
    }

    /// Human readable name.
    pub fn display_name(self) -> &'static str {
        match self {
            Tool::Node => "Node.js",
            Tool::Npm => "npm",
            Tool::Npx => "npx",
            Tool::Pnpm => "pnpm",
            Tool::Yarn => "Yarn",
            Tool::Bun => "Bun",
            Tool::Dotnet => ".NET SDK",
        }
    }
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl FromStr for Tool {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Tool::from_id(s).ok_or_else(|| {
            let known: Vec<&str> = Tool::ALL.iter().map(|t| t.id()).collect();
            format!("unknown tool '{s}' (known: {})", known.join(", "))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashSet;

    #[test]
    fn round_trip_ids() {
        for t in Tool::ALL {
            assert_eq!(Tool::from_id(t.id()), Some(t));
        }
    }

    #[test]
    fn npm_uses_node_env_var() {
        assert_eq!(Tool::Npm.env_var(), "RIGG_NODE_VERSION");
        assert_eq!(Tool::Dotnet.env_var(), "RIGG_DOTNET_VERSION");
    }

    /// An exhaustive match: adding a variant without updating `ALL` fails to compile here.
    fn index_of(t: Tool) -> usize {
        match t {
            Tool::Node => 0,
            Tool::Npm => 1,
            Tool::Npx => 2,
            Tool::Pnpm => 3,
            Tool::Yarn => 4,
            Tool::Bun => 5,
            Tool::Dotnet => 6,
        }
    }

    #[test]
    fn all_lists_every_variant_exactly_once() {
        let idx: HashSet<usize> = Tool::ALL.iter().map(|t| index_of(*t)).collect();
        assert_eq!(idx.len(), Tool::ALL.len());
        assert_eq!(idx.len(), 7);
    }

    #[test]
    fn ids_are_unique_lowercase_and_stable() {
        let ids: Vec<&str> = Tool::ALL.iter().map(|t| t.id()).collect();
        assert_eq!(
            ids,
            ["node", "npm", "npx", "pnpm", "yarn", "bun", "dotnet"],
            "ids are part of the on-disk and wire format"
        );
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
        for id in ids {
            assert_eq!(id, id.to_ascii_lowercase());
        }
    }

    #[test]
    fn from_id_is_case_insensitive_and_knows_the_nodejs_alias() {
        assert_eq!(Tool::from_id("NODE"), Some(Tool::Node));
        assert_eq!(Tool::from_id("NodeJS"), Some(Tool::Node));
        assert_eq!(Tool::from_id("nodejs"), Some(Tool::Node));
        assert_eq!(Tool::from_id("DotNet"), Some(Tool::Dotnet));
    }

    #[test]
    fn from_id_rejects_unknown_and_padded_input() {
        for bad in [
            "",
            " ",
            "node ",
            " node",
            "node.exe",
            "deno",
            "no de",
            "nodejs2",
            "\u{feff}node",
        ] {
            assert_eq!(Tool::from_id(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn version_tool_maps_npm_and_npx_to_node_only() {
        assert_eq!(Tool::Npm.version_tool(), Tool::Node);
        assert_eq!(Tool::Npx.version_tool(), Tool::Node);
        for t in [Tool::Node, Tool::Pnpm, Tool::Yarn, Tool::Bun, Tool::Dotnet] {
            assert_eq!(t.version_tool(), t);
        }
    }

    #[test]
    fn env_var_names_for_every_tool() {
        let want = [
            (Tool::Node, "RIGG_NODE_VERSION"),
            (Tool::Npm, "RIGG_NODE_VERSION"),
            (Tool::Npx, "RIGG_NODE_VERSION"),
            (Tool::Pnpm, "RIGG_PNPM_VERSION"),
            (Tool::Yarn, "RIGG_YARN_VERSION"),
            (Tool::Bun, "RIGG_BUN_VERSION"),
            (Tool::Dotnet, "RIGG_DOTNET_VERSION"),
        ];
        for (t, v) in want {
            assert_eq!(t.env_var(), v);
        }
    }

    #[test]
    fn display_names() {
        let want = [
            (Tool::Node, "Node.js"),
            (Tool::Npm, "npm"),
            (Tool::Npx, "npx"),
            (Tool::Pnpm, "pnpm"),
            (Tool::Yarn, "Yarn"),
            (Tool::Bun, "Bun"),
            (Tool::Dotnet, ".NET SDK"),
        ];
        for (t, n) in want {
            assert_eq!(t.display_name(), n);
        }
    }

    #[test]
    fn display_is_the_id() {
        for t in Tool::ALL {
            assert_eq!(t.to_string(), t.id());
            assert_eq!(format!("{t}"), t.id());
        }
    }

    #[test]
    fn from_str_parses_and_reports_known_tools_on_error() {
        assert_eq!("Yarn".parse::<Tool>().unwrap(), Tool::Yarn);
        let err = "deno".parse::<Tool>().unwrap_err();
        assert!(err.contains("unknown tool 'deno'"), "{err}");
        for t in Tool::ALL {
            assert!(err.contains(t.id()), "{err} should list {t}");
        }
        assert!("".parse::<Tool>().is_err());
    }

    #[test]
    fn serde_uses_lowercase_ids() {
        for t in Tool::ALL {
            let json = serde_json::to_string(&t).unwrap();
            assert_eq!(json, format!("\"{}\"", t.id()));
            assert_eq!(serde_json::from_str::<Tool>(&json).unwrap(), t);
        }
        assert!(serde_json::from_str::<Tool>("\"Node\"").is_err());
        assert!(serde_json::from_str::<Tool>("\"nodejs\"").is_err());
    }

    #[test]
    fn ordering_and_hashing_follow_declaration_order() {
        let mut sorted = Tool::ALL.to_vec();
        sorted.sort();
        assert_eq!(sorted, Tool::ALL.to_vec());
        let set: HashSet<Tool> = Tool::ALL.into_iter().collect();
        assert_eq!(set.len(), 7);
    }

    proptest! {
        #[test]
        fn from_id_never_panics(s in any::<String>()) {
            let _ = Tool::from_id(&s);
            let _ = s.parse::<Tool>();
        }

        #[test]
        fn from_id_ignores_ascii_case(i in 0usize..7, mask in any::<u8>()) {
            let id = Tool::ALL[i].id();
            let mixed: String = id
                .chars()
                .enumerate()
                .map(|(k, c)| if mask >> (k % 8) & 1 == 1 { c.to_ascii_uppercase() } else { c })
                .collect();
            prop_assert_eq!(Tool::from_id(&mixed), Some(Tool::ALL[i]));
        }

        #[test]
        fn from_id_some_implies_known_id_or_alias(s in "[A-Za-z]{0,8}") {
            if let Some(t) = Tool::from_id(&s) {
                let l = s.to_ascii_lowercase();
                prop_assert!(l == t.id() || (l == "nodejs" && t == Tool::Node));
            }
        }
    }
}
