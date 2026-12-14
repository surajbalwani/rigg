//! Cached Node.js release index (`<home>\cache\index.json`).

use anyhow::Result;
use rigg_core::install::{NODE_DIST_URL, NodeRelease};
use rigg_core::{ops, paths};
use std::time::Duration;

/// How long a cached index counts as fresh.
pub const MAX_AGE: Duration = Duration::from_secs(3600);

pub use rigg_core::ops::LoadedIndex as Loaded;

/// The cached index of any age, never touching the network (see
/// `rigg_core::resolve::load_cached_index`).
pub fn cached_any() -> Option<Vec<NodeRelease>> {
    rigg_core::resolve::load_cached_index()
}

/// The release index: the cache when younger than `max_age`, otherwise fetched (and cached).
/// Offline with a cached copy: that copy, plus a note. See `rigg_core::ops::load_index`.
pub fn load(max_age: Duration) -> Result<Loaded> {
    Ok(ops::load_index(
        &paths::home()?,
        NODE_DIST_URL,
        max_age,
        &mut || {},
    )?)
}

/// LTS codename of `version` (bare, no `v`) from the cached index.
pub fn lts_name(index: &[NodeRelease], version: &str) -> Option<String> {
    index
        .iter()
        .find(|r| r.bare_version() == version)
        .and_then(|r| r.lts.clone())
}
