//! Installing toolchain versions: download, verify, extract.
//!
//! Only Node.js is implemented ([`install_node`]); the pieces (`http`, `verify`, `extract`)
//! are provider-neutral so other tools can reuse them.
//!
//! Everything lives under the rigg home passed by the caller (`cache\` for downloads,
//! `versions\node\<ver>\` for installs), so tests never touch the real data directory.

pub mod cancel;
pub mod extract;
pub mod http;
pub mod index;
mod keys;
pub mod verify;

#[cfg(test)]
pub(crate) mod testutil;

pub use cancel::CancelToken;
pub use http::{DownloadOptions, Strategy};
pub use index::{NodeRelease, resolve_spec};

use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Base URL of the official Node.js distribution.
pub const NODE_DIST_URL: &str = "https://nodejs.org/dist";

/// Stage of an install, reported through [`Progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    FetchingIndex,
    /// Fetching and checking `SHASUMS256.txt` and its signature.
    VerifyingSignature,
    Downloading,
    /// Hashing the downloaded archive.
    VerifyingHash,
    Extracting,
    Done,
}

/// Progress update passed to the callback of [`install_node`].
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub stage: Stage,
    /// Bytes downloaded so far while `Downloading`; archive entries extracted so far while
    /// `Extracting`.
    pub downloaded: u64,
    /// Total download size in bytes (archive entries while `Extracting`), 0 when unknown.
    pub total: u64,
}

/// How long each phase of an install took.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timings {
    pub index: Duration,
    /// Fetching SHASUMS256.txt + .sig and checking the signature.
    pub signature: Duration,
    pub download: Duration,
    /// SHA-256 of the archive.
    pub hash: Duration,
    pub extract: Duration,
}

/// Result of a successful install.
#[derive(Debug, Clone)]
pub struct InstalledVersion {
    /// Version without the leading `v`, e.g. `24.12.0`.
    pub version: String,
    pub dir: PathBuf,
    /// `true` when the version was already installed and nothing was downloaded.
    pub already_installed: bool,
    pub archive_bytes: u64,
    pub strategy: Option<Strategy>,
    pub timings: Timings,
    /// Name of the release key file (its fingerprint) whose signature verified.
    pub signed_by: Option<String>,
}

/// A spec that is safe to paste into any shell unquoted: plain versions (`24`, `v24.11.0`,
/// `24.x`) and aliases (`lts/*`, `lts/krypton`, `latest`).
fn is_shell_safe_spec(spec: &str) -> bool {
    !spec.is_empty()
        && !spec.starts_with('-')
        && spec
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '*' | '+'))
}

/// Quote `s` as one PowerShell argument (single quotes, `'` doubled).
fn powershell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The command to suggest for installing `spec`, valid when pasted into a shell.
///
/// A plain version or alias gives `rigg install <tool> <spec>`. A range or anything a shell
/// would mangle (`>=20`, `^22`, `20 || 22`, spaces, quotes) is never pasted in raw:
/// - `from_project` (the spec came from the project's files or environment): plain
///   `rigg install`, which installs whatever the project asks for;
/// - otherwise (the user typed it): the spec quoted for PowerShell.
pub fn install_hint(tool: &str, spec: &str, from_project: bool) -> String {
    if is_shell_safe_spec(spec) {
        format!("rigg install {tool} {spec}")
    } else if from_project {
        "rigg install".to_string()
    } else {
        format!("rigg install {tool} {}", powershell_quote(spec))
    }
}

/// CPU architecture token used in Node.js artifact names.
pub fn host_node_arch() -> &'static str {
    if cfg!(windows) {
        let arch = std::env::var("PROCESSOR_ARCHITEW6432")
            .or_else(|_| std::env::var("PROCESSOR_ARCHITECTURE"))
            .unwrap_or_default();
        if arch.eq_ignore_ascii_case("ARM64") {
            return "arm64";
        }
    } else if cfg!(target_arch = "aarch64") {
        return "arm64";
    }
    "x64"
}

fn cache_dir(home: &Path) -> PathBuf {
    home.join("cache")
}

/// Install the Node.js version matching `spec` (see [`resolve_spec`]) under `home`.
///
/// Blocking. Verifies the OpenPGP signature of `SHASUMS256.txt` against the embedded Node.js
/// release keys and the archive's SHA-256 against it before extracting; a failed check deletes
/// the download and returns [`Error::Verification`].
pub fn install_node(
    spec: &str,
    home: &Path,
    progress: impl FnMut(Progress),
) -> Result<InstalledVersion> {
    install_node_from(
        NODE_DIST_URL,
        host_node_arch(),
        spec,
        home,
        DownloadOptions::default(),
        progress,
    )
}

/// Like [`install_node`] with an explicit distribution base URL (a mirror), architecture and
/// download options. Verification is identical whatever the base URL.
pub fn install_node_from(
    base_url: &str,
    arch: &str,
    spec: &str,
    home: &Path,
    opts: DownloadOptions,
    progress: impl FnMut(Progress),
) -> Result<InstalledVersion> {
    install_node_with(
        base_url,
        arch,
        spec,
        home,
        opts,
        &verify::verify_node_signature,
        progress,
    )
}

/// Signature check: `(signed data, signature) -> fingerprint of the signing key`.
pub(crate) type SignatureCheck = dyn Fn(&[u8], &[u8]) -> Result<String> + Send + Sync;

/// The signature check is a parameter so tests can exercise the whole pipeline with archives
/// they built themselves (the real check only accepts files signed by the Node.js keys).
fn install_node_with(
    base_url: &str,
    arch: &str,
    spec: &str,
    home: &Path,
    opts: DownloadOptions,
    verify_signature: &SignatureCheck,
    progress: impl FnMut(Progress),
) -> Result<InstalledVersion> {
    install_node_cancellable(
        base_url,
        arch,
        spec,
        home,
        opts,
        verify_signature,
        &CancelToken::new(),
        progress,
    )
}

/// [`install_node_with`] that stops with [`Error::Cancelled`] once `cancel` is raised: checked
/// between stages, between download chunks and between archive entries. A cancelled install
/// leaves no partial download and no version directory.
#[allow(clippy::too_many_arguments)]
pub(crate) fn install_node_cancellable(
    base_url: &str,
    arch: &str,
    spec: &str,
    home: &Path,
    opts: DownloadOptions,
    verify_signature: &SignatureCheck,
    cancel: &CancelToken,
    progress: impl FnMut(Progress),
) -> Result<InstalledVersion> {
    install_node_into(
        base_url,
        arch,
        spec,
        home,
        None,
        opts,
        verify_signature,
        cancel,
        progress,
    )
}

/// An install that keeps its downloads (index, signed sums and archive) in `keep`, so the
/// same version can be installed again without the internet. The signature and the hash are
/// checked every time, wherever the files came from. Developer mode's `sandbox_add` uses it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn install_node_keeping(
    base_url: &str,
    arch: &str,
    spec: &str,
    home: &Path,
    keep: &Path,
    opts: DownloadOptions,
    verify_signature: &SignatureCheck,
    progress: impl FnMut(Progress),
) -> Result<InstalledVersion> {
    install_node_into(
        base_url,
        arch,
        spec,
        home,
        Some(keep),
        opts,
        verify_signature,
        &CancelToken::new(),
        progress,
    )
}

/// The signed checksum list of `tag`, checked: `(text, key that signed it)`. With `keep`, a
/// copy that still verifies is used instead of fetching, and only verified ones are kept.
fn signed_sums(
    agent: &ureq::Agent,
    base: &str,
    tag: &str,
    keep: Option<&Path>,
    verify_signature: &SignatureCheck,
) -> Result<(Vec<u8>, String)> {
    let kept = keep.map(|dir| {
        (
            dir.join(format!("SHASUMS256-{tag}.txt")),
            dir.join(format!("SHASUMS256-{tag}.txt.sig")),
        )
    });
    if let Some((sums, sig)) = &kept
        && let (Ok(sums), Ok(sig)) = (std::fs::read(sums), std::fs::read(sig))
        && let Ok(signed_by) = verify_signature(&sums, &sig)
    {
        return Ok((sums, signed_by));
    }
    let sums_url = format!("{base}/{tag}/SHASUMS256.txt");
    let sums = http::get_bytes(agent, &sums_url, 1024 * 1024)?;
    let sig = http::get_bytes(agent, &format!("{sums_url}.sig"), 64 * 1024)?;
    let signed_by = verify_signature(&sums, &sig)?;
    if let Some((sums_file, sig_file)) = kept {
        // Only a cache: failing to write it just means fetching again next time.
        let _ = std::fs::write(sums_file, &sums).and_then(|()| std::fs::write(sig_file, &sig));
    }
    Ok((sums, signed_by))
}

#[allow(clippy::too_many_arguments)]
fn install_node_into(
    base_url: &str,
    arch: &str,
    spec: &str,
    home: &Path,
    keep: Option<&Path>,
    opts: DownloadOptions,
    verify_signature: &SignatureCheck,
    cancel: &CancelToken,
    mut progress: impl FnMut(Progress),
) -> Result<InstalledVersion> {
    let downloads = keep
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cache_dir(home));
    let base = base_url.trim_end_matches('/');
    let agent = http::agent();
    let mut timings = Timings::default();
    let mut report = |stage, downloaded, total| {
        progress(Progress {
            stage,
            downloaded,
            total,
        })
    };

    // 1. Release index.
    cancel.check()?;
    report(Stage::FetchingIndex, 0, 0);
    let t = Instant::now();
    let index = fetch_index_in(&agent, base, &downloads)?;
    timings.index = t.elapsed();
    cancel.check()?;

    let artifact = format!("win-{arch}-zip");
    let candidates: Vec<NodeRelease> = index
        .into_iter()
        .filter(|r| r.has_file(&artifact))
        .collect();
    let release = resolve_spec(spec, &candidates)?;
    let version = release.bare_version().to_string();
    let tag = release.version.clone();

    // The version comes from the (unsigned) release index: only a plain name may become a path.
    let final_dir = crate::paths::version_dir_in(home, crate::Tool::Node, &version)?;
    if final_dir.is_dir() {
        report(Stage::Done, 0, 0);
        return Ok(InstalledVersion {
            version,
            dir: final_dir,
            already_installed: true,
            archive_bytes: 0,
            strategy: None,
            timings,
            signed_by: None,
        });
    }

    // 2. Signed checksum list.
    report(Stage::VerifyingSignature, 0, 0);
    let t = Instant::now();
    let (sums, signed_by) = signed_sums(&agent, base, &tag, keep, verify_signature)?;
    let sums_text = std::str::from_utf8(&sums)
        .map_err(|_| Error::Verification("SHASUMS256.txt is not valid UTF-8".into()))?;
    let file_name = format!("node-{tag}-win-{arch}.zip");
    let expected = verify::expected_hash(sums_text, &file_name)?;
    timings.signature = t.elapsed();
    cancel.check()?;

    // 3. Archive: reuse a cached copy only if it hashes correctly, else download.
    let zip_path = downloads.join(&file_name);
    let mut strategy = None;
    let mut cached_ok = false;
    if zip_path.is_file() {
        report(Stage::VerifyingHash, 0, 0);
        let t = Instant::now();
        cached_ok = verify::sha256_file(&zip_path)? == expected;
        timings.hash += t.elapsed();
        if !cached_ok {
            let _ = std::fs::remove_file(&zip_path);
        }
    }
    if !cached_ok {
        let t = Instant::now();
        report(Stage::Downloading, 0, 0);
        let url = format!("{base}/{tag}/{file_name}");
        strategy = Some(http::download_cancellable(
            &agent,
            &url,
            &zip_path,
            opts,
            cancel,
            &mut |d, total| report(Stage::Downloading, d, total),
        )?);
        timings.download = t.elapsed();

        report(Stage::VerifyingHash, 0, 0);
        let t = Instant::now();
        check_archive_hash(&zip_path, &expected)?;
        timings.hash += t.elapsed();
    }
    let archive_bytes = std::fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);

    // 4. Extract. A cancel from here on also drops the downloaded archive, so a cancelled
    // install leaves nothing behind (the next install simply downloads again).
    let t = Instant::now();
    let extracted = cancel.check().and_then(|()| {
        report(Stage::Extracting, 0, 0);
        extract::extract_atomic_with(
            &zip_path,
            &final_dir,
            &format!("node-{tag}-win-{arch}"),
            cancel,
            &mut |done, total| report(Stage::Extracting, done, total),
        )
    });
    if let Err(Error::Cancelled) = extracted
        && keep.is_none()
    {
        let _ = std::fs::remove_file(&zip_path);
    }
    extracted?;
    timings.extract = t.elapsed();
    // The archive is only a download cache for an interrupted install; once extracted it is
    // 30+ MB of dead weight.
    if keep.is_none() {
        let _ = std::fs::remove_file(&zip_path);
    }

    report(Stage::Done, archive_bytes, archive_bytes);
    Ok(InstalledVersion {
        version,
        dir: final_dir,
        already_installed: false,
        archive_bytes,
        strategy,
        timings,
        signed_by: Some(signed_by),
    })
}

/// Name of the cached release index under `cache\` (shared with the CLI).
const INDEX_CACHE: &str = "index.json";
/// Older rigg builds cached the index under this name too; it is read as a fallback only and
/// deleted on the next successful fetch.
const LEGACY_INDEX_CACHE: &str = "node-index.json";

/// Fetch `index.json`, caching it as `cache\index.json`; falls back to the cached copy when
/// offline (the legacy `node-index.json` is used if it is all there is, and deleted on the
/// next successful fetch).
#[cfg(test)]
fn fetch_index(agent: &ureq::Agent, base: &str, home: &Path) -> Result<Vec<NodeRelease>> {
    fetch_index_in(agent, base, &cache_dir(home))
}

/// [`fetch_index`] with the cache folder given.
fn fetch_index_in(agent: &ureq::Agent, base: &str, dir: &Path) -> Result<Vec<NodeRelease>> {
    let cache = dir.join(INDEX_CACHE);
    let legacy = dir.join(LEGACY_INDEX_CACHE);
    match http::get_bytes(agent, &format!("{base}/index.json"), 16 * 1024 * 1024) {
        Ok(body) => {
            let parsed = index::parse_index(&body)?;
            let _ = std::fs::create_dir_all(dir);
            if std::fs::write(&cache, &body).is_ok() {
                let _ = std::fs::remove_file(&legacy);
            }
            Ok(parsed)
        }
        Err(net_err) => match std::fs::read(&cache).or_else(|_| std::fs::read(&legacy)) {
            Ok(body) => index::parse_index(&body),
            Err(_) => Err(net_err),
        },
    }
}

/// Compare the archive's SHA-256 with `expected`; on mismatch delete the file and fail.
pub fn check_archive_hash(path: &Path, expected: &str) -> Result<()> {
    let actual = verify::sha256_file(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        return Ok(());
    }
    let _ = std::fs::remove_file(path);
    Err(Error::Verification(format!(
        "SHA-256 mismatch for {}: expected {expected}, got {actual}; the download was deleted",
        path.file_name().unwrap_or_default().to_string_lossy()
    )))
}

#[cfg(test)]
mod tests {
    use super::testutil::{
        DEAD_URL, Reply, TestServer, make_zip, pseudo_random, serve, serve_with,
    };
    use super::*;
    use std::path::Path;

    const SUMS: &[u8] = include_bytes!("fixtures/SHASUMS256.txt");
    const SIG: &[u8] = include_bytes!("fixtures/SHASUMS256.txt.sig");

    // ---------------------------------------------------------------- small helpers

    #[test]
    fn install_hints_are_valid_shell_commands() {
        for ok in [
            "24",
            "v24.11.0",
            "24.x",
            "lts/*",
            "lts/krypton",
            "latest",
            "24.11",
        ] {
            assert_eq!(
                install_hint("node", ok, true),
                format!("rigg install node {ok}")
            );
            assert_eq!(
                install_hint("node", ok, false),
                format!("rigg install node {ok}")
            );
        }
        for bad in [
            ">=20", "<25", "^22", "~20.1", "20 || 22", ">=18 <21", "a|b", "", "-x",
        ] {
            assert_eq!(install_hint("node", bad, true), "rigg install", "{bad:?}");
        }
        assert_eq!(
            install_hint("node", ">=20", false),
            "rigg install node '>=20'"
        );
        assert_eq!(
            install_hint("node", "20 || 22", false),
            "rigg install node '20 || 22'"
        );
        assert_eq!(
            install_hint("node", "it's", false),
            "rigg install node 'it''s'"
        );
    }

    #[test]
    fn hash_mismatch_fails_closed() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("node-v1-win-x64.zip");
        std::fs::write(&p, b"abc").unwrap();
        let good = verify::sha256_hex(b"abc");
        check_archive_hash(&p, &good).unwrap();
        assert!(p.is_file());

        let err = check_archive_hash(&p, &"0".repeat(64)).unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
        assert!(err.to_string().contains("mismatch"));
        assert!(!p.exists(), "bad download must be deleted");
    }

    #[test]
    fn hash_comparison_ignores_case() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("a.zip");
        std::fs::write(&p, b"abc").unwrap();
        let upper = verify::sha256_hex(b"abc").to_ascii_uppercase();
        check_archive_hash(&p, &upper).unwrap();
        assert!(p.is_file());
    }

    #[test]
    fn hash_check_of_missing_file_is_an_io_error() {
        let t = tempfile::tempdir().unwrap();
        let err = check_archive_hash(&t.path().join("gone.zip"), &"0".repeat(64)).unwrap_err();
        assert!(matches!(err, Error::Io { .. }), "{err}");
    }

    #[test]
    fn host_arch_is_a_known_token() {
        assert!(["x64", "arm64"].contains(&host_node_arch()));
    }

    #[test]
    fn path_helpers_nest_under_home() {
        let home = Path::new("H");
        assert_eq!(cache_dir(home), Path::new("H").join("cache"));
    }

    #[test]
    fn stage_and_progress_are_plain_data() {
        let p = Progress {
            stage: Stage::Downloading,
            downloaded: 1,
            total: 2,
        };
        let q = p; // Copy
        assert_eq!(p.stage, q.stage);
        assert_ne!(Stage::Done, Stage::Extracting);
        assert!(format!("{p:?}").contains("Downloading"));
        let t = Timings::default();
        assert_eq!(t.download, Duration::ZERO);
    }

    // ---------------------------------------------------------------- download (via the test server)

    #[test]
    fn parallel_download_with_ranges() {
        let data = pseudo_random(1_000_003);
        let srv = serve(vec![("/f.bin".into(), data.clone())], true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f.bin");
        let mut last = (0, 0);
        let s = http::download(
            &http::agent(),
            &format!("{}/f.bin", srv.url),
            &dest,
            DownloadOptions {
                connections: 4,
                min_parallel_size: 1000,
            },
            &mut |d, tot| last = (d, tot),
        )
        .unwrap();
        assert_eq!(s, Strategy::Parallel(4));
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(last, (data.len() as u64, data.len() as u64));
        assert_eq!(
            std::fs::read_dir(t.path()).unwrap().count(),
            1,
            "no partials left"
        );
    }

    #[test]
    fn falls_back_to_single_stream_without_ranges() {
        let data = pseudo_random(300_000);
        let srv = serve(vec![("/f.bin".into(), data.clone())], false);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f.bin");
        let s = http::download(
            &http::agent(),
            &format!("{}/f.bin", srv.url),
            &dest,
            DownloadOptions {
                connections: 4,
                min_parallel_size: 1000,
            },
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(s, Strategy::Single);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn resumes_from_partial_files() {
        let data = pseudo_random(400_000);
        let srv = serve(vec![("/f.bin".into(), data.clone())], true);
        let url = format!("{}/f.bin", srv.url);
        let opts = DownloadOptions {
            connections: 4,
            min_parallel_size: 1000,
        };

        // Single stream: a leftover .part with the first 123_456 bytes.
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("single.bin");
        std::fs::write(t.path().join("single.bin.part"), &data[..123_456]).unwrap();
        let mut first = None;
        let s = http::download(
            &http::agent(),
            &url,
            &dest,
            DownloadOptions {
                connections: 1,
                ..opts
            },
            &mut |d, _| {
                first.get_or_insert(d);
            },
        )
        .unwrap();
        assert_eq!(s, Strategy::Single);
        assert_eq!(
            first,
            Some(123_456),
            "progress starts at the resumed offset"
        );
        assert_eq!(std::fs::read(&dest).unwrap(), data);

        // Parallel: chunk 1 half done, chunk 0 fully done.
        let dest = t.path().join("par.bin");
        let chunk = data.len().div_ceil(4);
        std::fs::write(t.path().join("par.bin.part.0"), &data[..chunk]).unwrap();
        std::fs::write(
            t.path().join("par.bin.part.1"),
            &data[chunk..chunk + chunk / 2],
        )
        .unwrap();
        let mut first = None;
        http::download(&http::agent(), &url, &dest, opts, &mut |d, _| {
            first.get_or_insert(d);
        })
        .unwrap();
        assert_eq!(first, Some((chunk + chunk / 2) as u64));
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn missing_file_is_a_clean_error() {
        let srv = serve(vec![], true);
        let t = tempfile::tempdir().unwrap();
        let err = http::download(
            &http::agent(),
            &format!("{}/nope", srv.url),
            &t.path().join("x"),
            DownloadOptions::default(),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
        assert!(err.to_string().contains("404"));
    }

    #[test]
    fn connection_closed_without_a_response_is_a_download_error() {
        let srv = serve_with(|_| Reply::Close);
        let err = http::get_bytes(&http::agent(), &format!("{}/x", srv.url), 10).unwrap_err();
        assert!(matches!(err, Error::Download(_)));
    }

    // ---------------------------------------------------------------- install_node_from, offline

    const TAG: &str = "v1.2.3";

    /// A fake distribution: index, signed-looking sums, and a real zip with a node.exe in it.
    struct Dist {
        files: Vec<(String, Vec<u8>)>,
        zip: Vec<u8>,
    }

    impl Dist {
        fn new(arch: &str) -> Dist {
            let top = format!("node-{TAG}-win-{arch}");
            let dir = format!("{top}/");
            let exe = format!("{top}/node.exe");
            let npm = format!("{top}/node_modules/npm/bin/npm-cli.js");
            Self::with_entries(arch, &[(&dir, b""), (&exe, b"EXE"), (&npm, b"//npm")])
        }

        fn with_entries(arch: &str, entries: &[(&str, &[u8])]) -> Dist {
            let t = tempfile::tempdir().unwrap();
            let zp = t.path().join("d.zip");
            make_zip(&zp, entries);
            let zip = std::fs::read(&zp).unwrap();
            let name = format!("node-{TAG}-win-{arch}.zip");
            let sums = format!("{}  {name}\n", verify::sha256_hex(&zip));
            let index = format!(
                r#"[
                  {{"version":"v1.3.0-rc.1","date":"2025-02-01","files":["win-{arch}-zip"],"lts":false}},
                  {{"version":"{TAG}","date":"2025-01-01","files":["win-{arch}-zip"],"lts":"Fake"}},
                  {{"version":"v1.2.2","date":"2024-12-01","files":["win-{arch}-zip"],"lts":false}},
                  {{"version":"v0.9.0","date":"2024-01-01","files":["linux-x64"],"lts":false}}
                ]"#
            );
            Dist {
                files: vec![
                    ("/index.json".into(), index.into_bytes()),
                    (format!("/{TAG}/SHASUMS256.txt"), sums.into_bytes()),
                    (format!("/{TAG}/SHASUMS256.txt.sig"), b"sig".to_vec()),
                    (format!("/{TAG}/{name}"), zip.clone()),
                ],
                zip,
            }
        }

        fn replace(&mut self, path: &str, body: Vec<u8>) {
            self.files.retain(|(p, _)| p != path);
            self.files.push((path.to_string(), body));
        }

        fn remove(&mut self, path: &str) {
            self.files.retain(|(p, _)| p != path);
        }

        fn serve(&self) -> TestServer {
            serve(self.files.clone(), true)
        }
    }

    fn accept_any(_data: &[u8], _sig: &[u8]) -> Result<String> {
        Ok("test-key".to_string())
    }

    fn install(
        srv: &TestServer,
        home: &Path,
        spec: &str,
        opts: DownloadOptions,
    ) -> (Result<InstalledVersion>, Vec<Progress>) {
        let mut seen = Vec::new();
        let r = install_node_with(&srv.url, "x64", spec, home, opts, &accept_any, |p| {
            seen.push(p)
        });
        (r, seen)
    }

    fn stages(seen: &[Progress]) -> Vec<Stage> {
        let mut out: Vec<Stage> = Vec::new();
        for p in seen {
            if out.last() != Some(&p.stage) {
                out.push(p.stage);
            }
        }
        out
    }

    #[test]
    fn full_install_reports_stages_in_order() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let (r, seen) = install(&srv, home.path(), "1.2.3", DownloadOptions::default());
        let v = r.unwrap();

        assert_eq!(v.version, "1.2.3");
        assert!(!v.already_installed);
        assert_eq!(v.signed_by.as_deref(), Some("test-key"));
        assert_eq!(v.strategy, Some(Strategy::Single));
        assert_eq!(v.archive_bytes, dist.zip.len() as u64);
        assert_eq!(v.dir, home.path().join("versions/node/1.2.3"));
        assert_eq!(std::fs::read(v.dir.join("node.exe")).unwrap(), b"EXE");
        assert!(v.dir.join("node_modules/npm/bin/npm-cli.js").is_file());

        assert_eq!(
            stages(&seen),
            vec![
                Stage::FetchingIndex,
                Stage::VerifyingSignature,
                Stage::Downloading,
                Stage::VerifyingHash,
                Stage::Extracting,
                Stage::Done
            ]
        );
        // Download progress never goes backwards and never exceeds the total.
        let dl: Vec<_> = seen
            .iter()
            .filter(|p| p.stage == Stage::Downloading)
            .collect();
        assert!(!dl.is_empty());
        assert!(dl.windows(2).all(|w| w[0].downloaded <= w[1].downloaded));
        assert!(dl.iter().all(|p| p.total == 0 || p.downloaded <= p.total));
        let last = seen.last().unwrap();
        assert_eq!(last.stage, Stage::Done);
        assert_eq!(
            (last.downloaded, last.total),
            (v.archive_bytes, v.archive_bytes)
        );

        // The index is cached for next time (under one name); the extracted archive is gone.
        assert!(home.path().join("cache/index.json").is_file());
        assert!(!home.path().join("cache/node-index.json").exists());
        assert!(!home.path().join("cache/node-v1.2.3-win-x64.zip").exists());
        let leftovers: Vec<_> = std::fs::read_dir(home.path().join("versions/node"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec!["1.2.3"]);
    }

    #[test]
    fn install_resolves_aliases_and_skips_prereleases() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        for spec in ["lts/*", "lts/fake", "1", "1.2", "latest", "v1.2.3"] {
            let home = tempfile::tempdir().unwrap();
            let (r, _) = install(&srv, home.path(), spec, DownloadOptions::default());
            assert_eq!(r.unwrap().version, "1.2.3", "spec {spec}");
        }
    }

    #[test]
    fn install_uses_the_parallel_strategy_when_configured() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let opts = DownloadOptions {
            connections: 3,
            min_parallel_size: 10,
        };
        let (r, _) = install(&srv, home.path(), "1.2.3", opts);
        let v = r.unwrap();
        assert_eq!(v.strategy, Some(Strategy::Parallel(3)));
        assert_eq!(std::fs::read(v.dir.join("node.exe")).unwrap(), b"EXE");
    }

    #[test]
    fn already_installed_downloads_nothing() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let existing = home.path().join("versions/node/1.2.3");
        std::fs::create_dir_all(&existing).unwrap();
        std::fs::write(existing.join("marker"), b"keep").unwrap();

        let (r, seen) = install(&srv, home.path(), "1.2.3", DownloadOptions::default());
        let v = r.unwrap();
        assert!(v.already_installed);
        assert_eq!(v.archive_bytes, 0);
        assert_eq!(v.strategy, None);
        assert_eq!(v.signed_by, None);
        assert_eq!(stages(&seen), vec![Stage::FetchingIndex, Stage::Done]);
        assert_eq!(srv.count("GET", &format!("/{TAG}/SHASUMS256.txt")), 0);
        assert_eq!(std::fs::read(existing.join("marker")).unwrap(), b"keep");
    }

    #[test]
    fn cached_archive_with_the_right_hash_is_not_downloaded_again() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let zip_path = format!("/{TAG}/node-{TAG}-win-x64.zip");
        // A verified archive left behind by an interrupted install (e.g. extraction failed).
        let cached = home
            .path()
            .join("cache")
            .join(format!("node-{TAG}-win-x64.zip"));
        std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
        std::fs::write(&cached, &dist.zip).unwrap();

        let (r, seen) = install(&srv, home.path(), "1.2.3", DownloadOptions::default());
        let v = r.unwrap();
        assert_eq!(v.strategy, None, "no download happened");
        assert!(!stages(&seen).contains(&Stage::Downloading));
        assert!(stages(&seen).contains(&Stage::VerifyingHash));
        assert_eq!(srv.count("GET", &zip_path), 0, "the cached copy was used");
        assert!(v.dir.join("node.exe").is_file());
        assert!(!cached.exists(), "deleted after a successful extract");
    }

    #[test]
    fn cached_archive_with_the_wrong_hash_is_replaced() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let cached = home
            .path()
            .join("cache")
            .join(format!("node-{TAG}-win-x64.zip"));
        std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
        std::fs::write(&cached, b"corrupt leftovers").unwrap();

        let (r, seen) = install(&srv, home.path(), "1.2.3", DownloadOptions::default());
        let v = r.unwrap();
        assert!(stages(&seen).contains(&Stage::Downloading));
        assert!(v.strategy.is_some());
        assert!(v.dir.join("node.exe").is_file());
        assert!(!cached.exists(), "deleted after a successful extract");
    }

    #[test]
    fn a_different_archive_than_the_signed_sums_is_rejected_and_deleted() {
        let mut dist = Dist::new("x64");
        dist.replace(
            &format!("/{TAG}/node-{TAG}-win-x64.zip"),
            b"not the archive that was signed".to_vec(),
        );
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let (r, seen) = install(&srv, home.path(), "1.2.3", DownloadOptions::default());
        let err = r.unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
        assert!(err.to_string().contains("mismatch"), "{err}");
        assert!(!home.path().join("cache/node-v1.2.3-win-x64.zip").exists());
        assert!(!home.path().join("versions/node/1.2.3").exists());
        assert_eq!(*stages(&seen).last().unwrap(), Stage::VerifyingHash);
    }

    #[test]
    fn sums_without_an_entry_for_the_archive_are_rejected() {
        let mut dist = Dist::new("x64");
        dist.replace(
            &format!("/{TAG}/SHASUMS256.txt"),
            format!("{}  node-{TAG}-linux-x64.tar.gz\n", "a".repeat(64)).into_bytes(),
        );
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let err = install(&srv, home.path(), "1.2.3", DownloadOptions::default())
            .0
            .unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
        assert!(err.to_string().contains("no entry"), "{err}");
        assert_eq!(
            srv.count("GET", &format!("/{TAG}/node-{TAG}-win-x64.zip")),
            0
        );
    }

    #[test]
    fn non_utf8_sums_are_rejected() {
        let mut dist = Dist::new("x64");
        dist.replace(&format!("/{TAG}/SHASUMS256.txt"), vec![0xff, 0xfe, 0xfd]);
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let err = install(&srv, home.path(), "1.2.3", DownloadOptions::default())
            .0
            .unwrap_err();
        assert!(err.to_string().contains("UTF-8"), "{err}");
    }

    #[test]
    fn a_failing_signature_check_stops_before_any_download() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let reject = |_: &[u8], _: &[u8]| -> Result<String> {
            Err(Error::Verification("bad signature".into()))
        };
        let err = install_node_with(
            &srv.url,
            "x64",
            "1.2.3",
            home.path(),
            DownloadOptions::default(),
            &reject,
            |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("bad signature"));
        assert_eq!(
            srv.count("GET", &format!("/{TAG}/node-{TAG}-win-x64.zip")),
            0
        );
        assert!(!home.path().join("versions").exists());
    }

    #[test]
    fn missing_sums_or_signature_files_are_download_errors() {
        for gone in ["SHASUMS256.txt", "SHASUMS256.txt.sig"] {
            let mut dist = Dist::new("x64");
            dist.remove(&format!("/{TAG}/{gone}"));
            let srv = dist.serve();
            let home = tempfile::tempdir().unwrap();
            let err = install(&srv, home.path(), "1.2.3", DownloadOptions::default())
                .0
                .unwrap_err();
            assert!(matches!(err, Error::Download(_)), "{gone}: {err}");
            assert!(err.to_string().contains("404"), "{gone}: {err}");
        }
    }

    #[test]
    fn unknown_spec_is_a_resolve_error() {
        let srv = Dist::new("x64").serve();
        let home = tempfile::tempdir().unwrap();
        for spec in ["99", "lts/nonesuch", "banana", "1.2.99"] {
            let err = install(&srv, home.path(), spec, DownloadOptions::default())
                .0
                .unwrap_err();
            assert!(matches!(err, Error::Resolve(_)), "{spec}: {err}");
        }
    }

    #[test]
    fn releases_without_a_zip_for_this_arch_are_not_candidates() {
        // Index only advertises x64; asking for arm64 finds nothing.
        let srv = Dist::new("x64").serve();
        let home = tempfile::tempdir().unwrap();
        let err = install_node_with(
            &srv.url,
            "arm64",
            "1.2.3",
            home.path(),
            DownloadOptions::default(),
            &accept_any,
            |_| {},
        )
        .unwrap_err();
        assert!(matches!(err, Error::Resolve(_)), "{err}");
    }

    #[test]
    fn arm64_uses_its_own_archive_and_top_folder() {
        let srv = Dist::new("arm64").serve();
        let home = tempfile::tempdir().unwrap();
        let v = install_node_with(
            &srv.url,
            "arm64",
            "1.2.3",
            home.path(),
            DownloadOptions::default(),
            &accept_any,
            |_| {},
        )
        .unwrap();
        assert!(v.dir.join("node.exe").is_file());
        assert!(!home.path().join("cache/node-v1.2.3-win-arm64.zip").exists());
    }

    #[test]
    fn trailing_slashes_on_the_base_url_are_ignored() {
        let srv = Dist::new("x64").serve();
        let home = tempfile::tempdir().unwrap();
        let v = install_node_with(
            &format!("{}//", srv.url),
            "x64",
            "1.2.3",
            home.path(),
            DownloadOptions::default(),
            &accept_any,
            |_| {},
        )
        .unwrap();
        assert!(v.dir.is_dir());
    }

    #[test]
    fn a_malicious_archive_with_a_valid_hash_is_still_refused() {
        let dist = Dist::with_entries(
            "x64",
            &[
                ("node-v1.2.3-win-x64/node.exe", b"EXE"),
                ("node-v1.2.3-win-x64/../../escape.txt", b"pwned"),
            ],
        );
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let err = install(&srv, home.path(), "1.2.3", DownloadOptions::default())
            .0
            .unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
        assert!(err.to_string().contains("unsafe path"), "{err}");
        assert!(!home.path().join("versions/node/1.2.3").exists());
        assert!(!home.path().join("versions/escape.txt").exists());
        assert!(!home.path().join("escape.txt").exists());
    }

    // ---------------------------------------------------------------- keeping the archive (developer mode)

    fn keeping(base: &str, home: &Path, keep: &Path) -> Result<InstalledVersion> {
        install_node_keeping(
            base,
            "x64",
            "1.2.3",
            home,
            keep,
            DownloadOptions::default(),
            &accept_any,
            |_| {},
        )
    }

    #[test]
    fn a_kept_archive_installs_again_with_no_internet() {
        let dist = Dist::new("x64");
        let t = tempfile::tempdir().unwrap();
        let keep = t.path().join("cache");
        let url = {
            let srv = dist.serve();
            keeping(&srv.url, &t.path().join("a"), &keep).unwrap();
            srv.url.clone()
        };
        assert!(keep.join("node-v1.2.3-win-x64.zip").is_file());
        assert!(keep.join("index.json").is_file());
        // The server is gone: everything comes from the kept folder, still verified.
        let v = keeping(&url, &t.path().join("b"), &keep).unwrap();
        assert_eq!(std::fs::read(v.dir.join("node.exe")).unwrap(), b"EXE");
        assert_eq!(v.signed_by.as_deref(), Some("test-key"));
        assert!(!t.path().join("b").join("cache").exists());
    }

    #[test]
    fn kept_sums_are_not_fetched_again_and_are_still_checked() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let t = tempfile::tempdir().unwrap();
        let keep = t.path().join("cache");
        keeping(&srv.url, &t.path().join("a"), &keep).unwrap();
        keeping(&srv.url, &t.path().join("b"), &keep).unwrap();
        assert_eq!(srv.count("GET", &format!("/{TAG}/SHASUMS256.txt")), 1);
        assert_eq!(
            srv.count("GET", &format!("/{TAG}/node-{TAG}-win-x64.zip")),
            1
        );
        // A failing signature check is never skipped for kept files.
        let e = install_node_keeping(
            &srv.url,
            "x64",
            "1.2.3",
            &t.path().join("c"),
            &keep,
            DownloadOptions::default(),
            &|_, _| Err(Error::Verification("bad signature".into())),
            |_| {},
        )
        .unwrap_err();
        assert!(matches!(e, Error::Verification(_)), "{e}");
    }

    #[test]
    fn damaged_kept_files_are_fetched_again_and_unverified_sums_are_not_kept() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let t = tempfile::tempdir().unwrap();
        let keep = t.path().join("cache");
        let reject: &SignatureCheck = &|_, _| Err(Error::Verification("no".into()));
        assert!(
            install_node_keeping(
                &srv.url,
                "x64",
                "1.2.3",
                &t.path().join("a"),
                &keep,
                DownloadOptions::default(),
                reject,
                |_| {},
            )
            .is_err()
        );
        assert!(!keep.join("SHASUMS256-v1.2.3.txt").exists());
        keeping(&srv.url, &t.path().join("b"), &keep).unwrap();
        std::fs::write(keep.join("SHASUMS256-v1.2.3.txt"), [0xff]).unwrap();
        std::fs::write(keep.join("node-v1.2.3-win-x64.zip"), b"damaged").unwrap();
        // Like the real check, this one refuses a changed file.
        let strict: &SignatureCheck = &|sums, _| match sums {
            [0xff] => Err(Error::Verification("changed".into())),
            _ => Ok("test-key".into()),
        };
        install_node_keeping(
            &srv.url,
            "x64",
            "1.2.3",
            &t.path().join("c"),
            &keep,
            DownloadOptions::default(),
            strict,
            |_| {},
        )
        .unwrap();
        assert_eq!(srv.count("GET", &format!("/{TAG}/SHASUMS256.txt")), 3);
        assert_eq!(
            srv.count("GET", &format!("/{TAG}/node-{TAG}-win-x64.zip")),
            2
        );
    }

    #[test]
    fn nothing_kept_and_no_internet_is_a_download_error() {
        let t = tempfile::tempdir().unwrap();
        let url = {
            let srv = Dist::new("x64").serve();
            srv.url.clone()
        };
        let e = keeping(&url, &t.path().join("a"), &t.path().join("cache")).unwrap_err();
        assert!(matches!(e, Error::Download(_)), "{e}");
    }

    // ---------------------------------------------------------------- release index fetching

    #[test]
    fn index_falls_back_to_the_cached_copy_when_the_fetch_fails() {
        let mut dist = Dist::new("x64");
        let index = dist.files[0].1.clone();
        dist.remove("/index.json"); // server answers 404
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("cache")).unwrap();
        std::fs::write(home.path().join("cache/index.json"), &index).unwrap();
        let (r, _) = install(&srv, home.path(), "1.2.3", DownloadOptions::default());
        assert_eq!(r.unwrap().version, "1.2.3");
    }

    #[test]
    fn index_fetch_failure_without_a_cache_reports_the_network_error() {
        let mut dist = Dist::new("x64");
        dist.remove("/index.json");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let err = install(&srv, home.path(), "1.2.3", DownloadOptions::default())
            .0
            .unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
        assert!(err.to_string().contains("404"), "{err}");
    }

    #[test]
    fn unreachable_server_uses_the_cache_or_fails_cleanly() {
        // A port nobody listens on.
        let dead = DEAD_URL;
        let home = tempfile::tempdir().unwrap();
        let agent = http::agent();
        let err = fetch_index(&agent, dead, home.path()).unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");

        std::fs::create_dir_all(home.path().join("cache")).unwrap();
        std::fs::write(
            home.path().join("cache/index.json"),
            br#"[{"version":"v1.0.0","date":"2025-01-01","files":[],"lts":false}]"#,
        )
        .unwrap();
        let idx = fetch_index(&agent, dead, home.path()).unwrap();
        assert_eq!(idx[0].version, "v1.0.0");
    }

    #[test]
    fn a_corrupt_index_body_is_an_install_error_and_is_not_cached() {
        let mut dist = Dist::new("x64");
        dist.replace("/index.json", b"<html>captive portal</html>".to_vec());
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        let err = install(&srv, home.path(), "1.2.3", DownloadOptions::default())
            .0
            .unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
        assert!(!home.path().join("cache/index.json").exists());
    }

    #[test]
    fn an_index_entry_that_is_a_path_is_never_installed() {
        let mut dist = Dist::new("x64");
        dist.replace(
            "/index.json",
            br#"[{"version":"v..\\..\\evil","date":"2025-01-01","files":["win-x64-zip"],"lts":false},
                {"version":"v../../evil","date":"2025-01-01","files":["win-x64-zip"],"lts":false}]"#
                .to_vec(),
        );
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("evil")).unwrap();
        for spec in [r"..\..\evil", "../../evil"] {
            let err = install(&srv, home.path(), spec, DownloadOptions::default())
                .0
                .unwrap_err();
            assert!(matches!(err, Error::InvalidVersion(_)), "{spec}: {err}");
        }
        assert!(home.path().join("evil").is_dir());
        assert!(!home.path().join("versions").exists());
        assert_eq!(srv.count("GET", &format!("/{TAG}/SHASUMS256.txt")), 0);
    }

    #[test]
    fn a_corrupt_cached_index_is_an_error_when_offline() {
        let mut dist = Dist::new("x64");
        dist.remove("/index.json");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("cache")).unwrap();
        std::fs::write(home.path().join("cache/index.json"), b"{{{").unwrap();
        let err = fetch_index(&http::agent(), &srv.url, home.path()).unwrap_err();
        assert!(matches!(err, Error::Install(_)), "{err}");
    }

    #[test]
    fn index_is_rewritten_on_every_successful_fetch() {
        let dist = Dist::new("x64");
        let srv = dist.serve();
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("cache")).unwrap();
        std::fs::write(home.path().join("cache/index.json"), b"[]").unwrap();
        let idx = fetch_index(&http::agent(), &srv.url, home.path()).unwrap();
        assert_eq!(idx.len(), 4);
        let cached = std::fs::read(home.path().join("cache/index.json")).unwrap();
        assert_eq!(cached, dist.files[0].1);
    }

    #[test]
    fn the_legacy_index_name_is_a_fallback_and_is_deleted_after_a_fetch() {
        let dist = Dist::new("x64");
        let index = dist.files[0].1.clone();
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("node-index.json"), &index).unwrap();

        // Offline: the legacy copy is still readable.
        let idx = fetch_index(&http::agent(), DEAD_URL, home.path()).unwrap();
        assert_eq!(idx.len(), 4);
        assert!(!cache.join("index.json").exists());

        // Online: written under the one name, the legacy file is removed.
        let srv = dist.serve();
        fetch_index(&http::agent(), &srv.url, home.path()).unwrap();
        assert!(cache.join("index.json").is_file());
        assert!(!cache.join("node-index.json").exists());
    }

    // ---------------------------------------------------------------- with the REAL signature check

    fn real_dist(sums: Vec<u8>, sig: Vec<u8>) -> TestServer {
        // The fixture sums list node-v24.12.0-win-x64.zip; the archive served is a fake.
        let index = br#"[{"version":"v24.12.0","date":"2025-12-10","files":["win-x64-zip"],"lts":"Krypton"}]"#;
        serve(
            vec![
                ("/index.json".into(), index.to_vec()),
                ("/v24.12.0/SHASUMS256.txt".into(), sums),
                ("/v24.12.0/SHASUMS256.txt.sig".into(), sig),
                (
                    "/v24.12.0/node-v24.12.0-win-x64.zip".into(),
                    b"definitely not node".to_vec(),
                ),
            ],
            true,
        )
    }

    fn real_install(srv: &TestServer, home: &Path) -> Result<InstalledVersion> {
        install_node_from(
            &srv.url,
            "x64",
            "24.12.0",
            home,
            DownloadOptions::default(),
            |_| {},
        )
    }

    #[test]
    fn genuine_signature_passes_but_a_fake_archive_fails_the_hash() {
        let srv = real_dist(SUMS.to_vec(), SIG.to_vec());
        let home = tempfile::tempdir().unwrap();
        let err = real_install(&srv, home.path()).unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
        assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");
        assert_eq!(srv.count("GET", "/v24.12.0/node-v24.12.0-win-x64.zip"), 1);
        assert!(!home.path().join("cache/node-v24.12.0-win-x64.zip").exists());
    }

    #[test]
    fn tampered_sums_never_reach_the_download() {
        let mut bad = SUMS.to_vec();
        let i = bad.iter().position(|b| *b == b'9').unwrap();
        bad[i] = b'8';
        let srv = real_dist(bad, SIG.to_vec());
        let home = tempfile::tempdir().unwrap();
        let err = real_install(&srv, home.path()).unwrap_err();
        assert!(matches!(err, Error::Verification(_)), "{err}");
        assert!(err.to_string().contains("signature"), "{err}");
        assert_eq!(srv.count("GET", "/v24.12.0/node-v24.12.0-win-x64.zip"), 0);
    }

    #[test]
    fn garbage_or_missing_signature_never_reaches_the_download() {
        for sig in [
            b"garbage".to_vec(),
            Vec::new(),
            SIG[..SIG.len() / 2].to_vec(),
        ] {
            let srv = real_dist(SUMS.to_vec(), sig);
            let home = tempfile::tempdir().unwrap();
            let err = real_install(&srv, home.path()).unwrap_err();
            assert!(matches!(err, Error::Verification(_)), "{err}");
            assert_eq!(srv.count("GET", "/v24.12.0/node-v24.12.0-win-x64.zip"), 0);
        }
    }

    #[test]
    fn oversized_sums_are_rejected() {
        let srv = real_dist(vec![b'a'; 1024 * 1024 + 10], SIG.to_vec());
        let home = tempfile::tempdir().unwrap();
        let err = real_install(&srv, home.path()).unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
        assert!(err.to_string().contains("larger than"), "{err}");
    }

    /// Real network run: `cargo test -p rigg-core install_real -- --ignored --nocapture`
    #[test]
    #[ignore = "downloads ~35 MB from nodejs.org"]
    fn install_real() {
        let home = tempfile::tempdir().unwrap();
        // Everything is rooted at `home`; RIGG_HOME is also set for anything reading paths::home().
        // SAFETY: set before any other thread in this test starts; the ignored test runs alone.
        unsafe { std::env::set_var("RIGG_HOME", home.path()) };

        let mut last_stage = None;
        let mut last_print = Instant::now();
        let v = install_node("24", home.path(), |p| {
            if last_stage != Some(p.stage) {
                println!("stage: {:?}", p.stage);
                last_stage = Some(p.stage);
            }
            if p.stage == Stage::Downloading
                && p.total > 0
                && last_print.elapsed() > Duration::from_millis(500)
            {
                println!("  {} / {} bytes", p.downloaded, p.total);
                last_print = Instant::now();
            }
        })
        .expect("install failed");

        let mb = v.archive_bytes as f64 / 1_048_576.0;
        let dl = v.timings.download.as_secs_f64();
        println!("installed {} at {}", v.version, v.dir.display());
        println!("signed by key file: {:?}", v.signed_by);
        println!("strategy: {:?}", v.strategy);
        println!("index fetch:     {:?}", v.timings.index);
        println!("signature check: {:?}", v.timings.signature);
        println!(
            "download:        {:?} ({mb:.1} MB, {:.1} MB/s)",
            v.timings.download,
            mb / dl.max(0.001)
        );
        println!("sha256:          {:?}", v.timings.hash);
        println!("extract:         {:?}", v.timings.extract);

        let node = v.dir.join("node.exe");
        assert!(node.is_file(), "node.exe missing in {}", v.dir.display());
        let out = std::process::Command::new(&node)
            .arg("-v")
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&out.stdout).trim().to_string();
        println!("node -v => {printed}");
        assert_eq!(printed, format!("v{}", v.version));
        assert!(v.version.starts_with("24."));

        // Second install is a no-op.
        let again = install_node("24", home.path(), |_| {}).unwrap();
        assert!(again.already_installed);
    }
}
