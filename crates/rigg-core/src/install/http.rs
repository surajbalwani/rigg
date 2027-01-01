//! Blocking HTTP helpers: small fetches and large resumable, optionally parallel downloads.

use super::CancelToken;
use crate::{Error, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Tuning knobs for [`download`].
#[derive(Debug, Clone, Copy)]
pub struct DownloadOptions {
    /// Number of parallel ranged connections (1 disables parallel mode).
    pub connections: usize,
    /// Files smaller than this are always fetched on a single connection.
    pub min_parallel_size: u64,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            connections: 4,
            min_parallel_size: 8 * 1024 * 1024,
        }
    }
}

/// Which strategy [`download`] ended up using (for reporting and tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// Parallel ranged download over this many connections.
    Parallel(usize),
    /// One stream (server has no range support, size unknown, or file is small).
    Single,
}

pub fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .user_agent(concat!("rigg/", env!("CARGO_PKG_VERSION")))
        .build();
    ureq::Agent::new_with_config(config)
}

fn dl_err(url: &str, e: impl std::fmt::Display) -> Error {
    Error::Download(format!("{url}: {e}"))
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Developer mode's "no internet" switch (`docs/api/sandbox.md`): fail as a machine without
/// a connection would, before anything is sent.
fn online(url: &str) -> Result<()> {
    if crate::sandbox::offline() {
        return Err(dl_err(url, "io: No such host is known. (os error 11001)"));
    }
    Ok(())
}

/// GET a small resource into memory (at most `max` bytes). Requires HTTP 200.
pub fn get_bytes(agent: &ureq::Agent, url: &str, max: u64) -> Result<Vec<u8>> {
    online(url)?;
    let mut resp = agent.get(url).call().map_err(|e| dl_err(url, e))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(dl_err(url, format!("HTTP {status}")));
    }
    let mut buf = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|e| dl_err(url, e))?;
    if buf.len() as u64 > max {
        return Err(dl_err(url, format!("response larger than {max} bytes")));
    }
    Ok(buf)
}

struct Probe {
    total: Option<u64>,
    ranges: bool,
}

fn probe(agent: &ureq::Agent, url: &str) -> Result<Probe> {
    let resp = agent.head(url).call().map_err(|e| dl_err(url, e))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(dl_err(url, format!("HTTP {status}")));
    }
    let h = resp.headers();
    let total = h
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n > 0);
    let ranges = h
        .get("accept-ranges")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));
    Ok(Probe { total, ranges })
}

fn suffixed(dest: &Path, suffix: &str) -> PathBuf {
    let mut n = dest.file_name().unwrap_or_default().to_os_string();
    n.push(suffix);
    dest.with_file_name(n)
}

fn file_len(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Remove the `.part` file and any chunk files belonging to `dest`.
pub fn clean_partials(dest: &Path) {
    let _ = fs::remove_file(suffixed(dest, ".part"));
    for i in 0..64 {
        let _ = fs::remove_file(suffixed(dest, &format!(".part.{i}")));
    }
}

/// Download `url` to `dest`, resuming from `.part` files left by an earlier attempt.
///
/// Uses parallel ranged requests when the server advertises `Accept-Ranges: bytes` and the
/// file is large enough, otherwise one stream. `progress(downloaded, total)` runs on the
/// calling thread (total is 0 when unknown). Returns the strategy used.
pub fn download(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    opts: DownloadOptions,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Strategy> {
    download_cancellable(agent, url, dest, opts, &CancelToken::new(), progress)
}

/// [`download`] that stops with [`Error::Cancelled`] shortly after `cancel` is raised (checked
/// between chunks). A cancelled download removes its `.part` files: nothing is left behind.
pub fn download_cancellable(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    opts: DownloadOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Strategy> {
    let r = download_inner(agent, url, dest, opts, cancel, progress);
    if matches!(r, Err(Error::Cancelled)) {
        clean_partials(dest);
    }
    r
}

fn download_inner(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    opts: DownloadOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Strategy> {
    cancel.check()?;
    online(url)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(io_err(parent))?;
    }
    let _ = fs::remove_file(dest);
    let p = probe(agent, url)?;
    cancel.check()?;
    let part = suffixed(dest, ".part");

    match p.total {
        Some(total) if p.ranges && opts.connections > 1 && total >= opts.min_parallel_size => {
            let _ = fs::remove_file(&part);
            let n = opts.connections.min(16);
            parallel(agent, url, dest, &part, total, n, cancel, progress)?;
            Ok(Strategy::Parallel(n))
        }
        _ => {
            single(agent, url, &part, p.total, p.ranges, cancel, progress)?;
            fs::rename(&part, dest).map_err(io_err(dest))?;
            Ok(Strategy::Single)
        }
    }
}

fn single(
    agent: &ureq::Agent,
    url: &str,
    part: &Path,
    total: Option<u64>,
    ranges: bool,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let mut existing = file_len(part);
    if existing > 0 && (!ranges || total.is_none_or(|t| existing > t)) {
        let _ = fs::remove_file(part);
        existing = 0;
    }
    let counter = AtomicU64::new(existing);
    let abort = AtomicBool::new(false);
    let t = total.unwrap_or(0);
    progress(existing, t);
    if total != Some(existing) {
        // Run the transfer on this thread; progress is reported from the read loop.
        fetch_to_file(
            agent,
            url,
            part,
            0,
            None,
            ranges,
            &counter,
            &abort,
            cancel,
            Some((progress, t)),
        )?;
    }
    let got = file_len(part);
    if let Some(t) = total
        && got != t
    {
        return Err(dl_err(url, format!("received {got} bytes, expected {t}")));
    }
    progress(got, t);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn parallel(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    part: &Path,
    total: u64,
    n: usize,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let chunk = total.div_ceil(n as u64);
    let jobs: Vec<(PathBuf, u64, u64)> = (0..n as u64)
        .map(|i| (i * chunk, ((i + 1) * chunk).min(total)))
        .filter(|(s, e)| s < e)
        .enumerate()
        .map(|(i, (s, e))| (suffixed(dest, &format!(".part.{i}")), s, e - 1))
        .collect();

    let mut initial = 0;
    for (path, s, e) in &jobs {
        let want = e - s + 1;
        let have = file_len(path);
        if have > want {
            let _ = fs::remove_file(path);
        } else {
            initial += have;
        }
    }
    let counter = AtomicU64::new(initial);
    let abort = AtomicBool::new(false);
    // The error of the chunk that failed first: every other chunk then fails with "aborted",
    // which would hide the root cause.
    let first_error: std::sync::Mutex<Option<Error>> = std::sync::Mutex::new(None);
    progress(initial, total);

    let results: Vec<Result<()>> = std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .iter()
            .map(|(path, s, e)| {
                let (counter, abort, first_error) = (&counter, &abort, &first_error);
                scope.spawn(move || {
                    let r = fetch_to_file(
                        agent,
                        url,
                        path,
                        *s,
                        Some(*e),
                        true,
                        counter,
                        abort,
                        cancel,
                        None,
                    );
                    match r {
                        Ok(()) => Ok(()),
                        Err(err) => {
                            // Only the chunk that raises the flag first has a real error.
                            if abort.swap(true, Ordering::SeqCst) {
                                Err(err)
                            } else {
                                *first_error.lock().unwrap_or_else(|p| p.into_inner()) = Some(err);
                                Err(dl_err(url, "aborted"))
                            }
                        }
                    }
                })
            })
            .collect();
        while handles.iter().any(|h| !h.is_finished()) {
            std::thread::sleep(Duration::from_millis(100));
            progress(counter.load(Ordering::Relaxed), total);
        }
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(dl_err(url, "download thread panicked")))
            })
            .collect()
    });
    if let Some(e) = first_error.into_inner().unwrap_or_else(|p| p.into_inner()) {
        return Err(e);
    }
    for r in results {
        r?;
    }

    // Merge the chunks into the .part file, then move it into place.
    {
        let mut out = File::create(part).map_err(io_err(part))?;
        for (path, s, e) in &jobs {
            let mut f = File::open(path).map_err(io_err(path))?;
            let copied = std::io::copy(&mut f, &mut out).map_err(io_err(part))?;
            if copied != e - s + 1 {
                return Err(dl_err(
                    url,
                    format!("chunk {} has wrong size", path.display()),
                ));
            }
        }
        out.flush().map_err(io_err(part))?;
    }
    for (path, _, _) in &jobs {
        let _ = fs::remove_file(path);
    }
    let got = file_len(part);
    if got != total {
        let _ = fs::remove_file(part);
        return Err(dl_err(
            url,
            format!("received {got} bytes, expected {total}"),
        ));
    }
    fs::rename(part, dest).map_err(io_err(dest))?;
    progress(total, total);
    Ok(())
}

type Report<'a> = Option<(&'a mut dyn FnMut(u64, u64), u64)>;

/// Append bytes `[start + existing .. end]` (inclusive; whole body when `end` is `None`) of
/// `url` to `path`, retrying and resuming on transient errors. `counter` is the shared
/// downloaded-bytes total.
#[allow(clippy::too_many_arguments)]
fn fetch_to_file(
    agent: &ureq::Agent,
    url: &str,
    path: &Path,
    start: u64,
    end: Option<u64>,
    ranged: bool,
    counter: &AtomicU64,
    abort: &AtomicBool,
    cancel: &CancelToken,
    mut report: Report<'_>,
) -> Result<()> {
    const ATTEMPTS: u32 = 4;
    // Unit tests retry without the real-world pause.
    const RETRY_BACKOFF_MS: u64 = if cfg!(test) { 1 } else { 500 };
    let mut last_err = None;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(RETRY_BACKOFF_MS * u64::from(attempt)));
        }
        match fetch_once(
            agent,
            url,
            path,
            start,
            end,
            ranged,
            counter,
            abort,
            cancel,
            &mut report,
        ) {
            Ok(()) => return Ok(()),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e @ Error::Download(_)) if abort.load(Ordering::Relaxed) => return Err(e),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| dl_err(url, "download failed")))
}

#[allow(clippy::too_many_arguments)]
fn fetch_once(
    agent: &ureq::Agent,
    url: &str,
    path: &Path,
    start: u64,
    end: Option<u64>,
    ranged: bool,
    counter: &AtomicU64,
    abort: &AtomicBool,
    cancel: &CancelToken,
    report: &mut Report<'_>,
) -> Result<()> {
    let existing = file_len(path);
    let pos = start + existing;
    if let Some(e) = end
        && pos > e
    {
        return Ok(());
    }
    let mut req = agent.get(url);
    if ranged && (pos > 0 || end.is_some()) {
        let range = match end {
            Some(e) => format!("bytes={pos}-{e}"),
            None => format!("bytes={pos}-"),
        };
        req = req.header("Range", &range);
    }
    let mut resp = req.call().map_err(|e| dl_err(url, e))?;
    let status = resp.status().as_u16();
    let partial = status == 206;
    if !(partial || status == 200 && pos == start) {
        if status == 200 && existing > 0 && end.is_none() {
            // Server ignored the Range header: restart this stream from scratch.
            counter.fetch_sub(existing, Ordering::Relaxed);
            let _ = fs::remove_file(path);
            return Err(dl_err(url, "server ignored Range; restarting"));
        }
        return Err(dl_err(url, format!("HTTP {status}")));
    }
    if status == 200 && end.is_some() {
        return Err(dl_err(url, "server ignored the Range header"));
    }
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(io_err(path))?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 64 * 1024];
    let mut remaining = end.map(|e| e - pos + 1);
    let mut last_report = Instant::now();
    loop {
        cancel.check()?;
        if abort.load(Ordering::Relaxed) {
            return Err(dl_err(url, "aborted"));
        }
        let want = match remaining {
            Some(0) => break,
            Some(r) => buf.len().min(r as usize),
            None => buf.len(),
        };
        let n = reader.read(&mut buf[..want]).map_err(|e| dl_err(url, e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(io_err(path))?;
        counter.fetch_add(n as u64, Ordering::Relaxed);
        if let Some(r) = remaining.as_mut() {
            *r -= n as u64;
        }
        if let Some((cb, total)) = report.as_mut()
            && last_report.elapsed() >= Duration::from_millis(100)
        {
            cb(counter.load(Ordering::Relaxed), *total);
            last_report = Instant::now();
        }
    }
    out.flush().map_err(io_err(path))?;
    if remaining.is_some_and(|r| r > 0) {
        return Err(dl_err(url, "connection closed early"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{
        DEAD_URL, Reply, Request, TestServer, file_reply, pseudo_random, serve, serve_with,
    };
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    fn opts(connections: usize, min_parallel_size: u64) -> DownloadOptions {
        DownloadOptions {
            connections,
            min_parallel_size,
        }
    }

    type Outcome = (Result<Strategy>, Vec<(u64, u64)>);

    fn run(srv: &TestServer, path: &str, dest: &Path, o: DownloadOptions) -> Outcome {
        let mut calls = Vec::new();
        let r = download(
            &agent(),
            &format!("{}{path}", srv.url),
            dest,
            o,
            &mut |d, t| calls.push((d, t)),
        );
        (r, calls)
    }

    fn one_file(data: &[u8], ranges: bool) -> TestServer {
        serve(vec![("/f.bin".into(), data.to_vec())], ranges)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    // ---------------------------------------------------------------- get_bytes

    #[test]
    fn get_bytes_returns_the_body() {
        let srv = serve(vec![("/a".into(), b"hello".to_vec())], false);
        let got = get_bytes(&agent(), &format!("{}/a", srv.url), 100).unwrap();
        assert_eq!(got, b"hello");
    }

    #[test]
    fn get_bytes_sends_a_rigg_user_agent() {
        let srv = serve(vec![("/a".into(), b"x".to_vec())], false);
        get_bytes(&agent(), &format!("{}/a", srv.url), 100).unwrap();
        let ua = srv.requests()[0].headers["user-agent"].clone();
        assert_eq!(ua, concat!("rigg/", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn get_bytes_accepts_an_empty_body_and_an_exact_limit() {
        let srv = serve(
            vec![("/empty".into(), vec![]), ("/ten".into(), vec![7; 10])],
            false,
        );
        assert!(
            get_bytes(&agent(), &format!("{}/empty", srv.url), 10)
                .unwrap()
                .is_empty()
        );
        let got = get_bytes(&agent(), &format!("{}/ten", srv.url), 10).unwrap();
        assert_eq!(got.len(), 10);
    }

    #[test]
    fn get_bytes_rejects_bodies_over_the_limit() {
        let srv = serve(vec![("/big".into(), vec![0; 11])], false);
        let err = get_bytes(&agent(), &format!("{}/big", srv.url), 10).unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
        assert!(err.to_string().contains("larger than 10"), "{err}");
    }

    #[test]
    fn get_bytes_reports_http_errors_with_the_url() {
        let srv = serve_with(|req| match req.path.as_str() {
            "/missing" => Reply::status(404),
            "/boom" => Reply::status(500),
            "/other" => Reply::status(204),
            _ => Reply::status(403),
        });
        for (path, code) in [("/missing", "404"), ("/boom", "500"), ("/other", "204")] {
            let url = format!("{}{path}", srv.url);
            let err = get_bytes(&agent(), &url, 10).unwrap_err();
            assert!(matches!(err, Error::Download(_)), "{err}");
            let text = err.to_string();
            assert!(
                text.contains(&format!("HTTP {code}")) && text.contains(&url),
                "{text}"
            );
        }
    }

    #[test]
    fn get_bytes_follows_redirects() {
        let srv = serve_with(|req| match req.path.as_str() {
            "/old" => Reply::Ok {
                status: 302,
                headers: vec![("Location".into(), "/new".into())],
                body: vec![],
            },
            "/new" => Reply::bytes(b"moved".to_vec()),
            _ => Reply::status(404),
        });
        assert_eq!(
            get_bytes(&agent(), &format!("{}/old", srv.url), 10).unwrap(),
            b"moved"
        );
    }

    #[test]
    fn get_bytes_survives_a_dropped_connection_as_an_error() {
        let srv = serve_with(|_| Reply::Close);
        let err = get_bytes(&agent(), &format!("{}/x", srv.url), 10).unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
    }

    #[test]
    fn get_bytes_reports_a_truncated_body() {
        let srv = serve_with(|_| Reply::Truncated {
            status: 200,
            headers: vec![],
            declared: 100,
            sent: vec![1; 10],
        });
        let err = get_bytes(&agent(), &format!("{}/x", srv.url), 1000).unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
    }

    #[test]
    fn get_bytes_to_a_closed_port_is_a_download_error() {
        let dead = format!("{DEAD_URL}/x");
        let err = get_bytes(&agent(), &dead, 10).unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
        assert!(err.to_string().contains(&dead), "{err}");
    }

    // ---------------------------------------------------------------- small helpers

    #[test]
    fn suffixed_appends_to_the_file_name() {
        assert_eq!(
            suffixed(Path::new("dir/a.zip"), ".part"),
            Path::new("dir/a.zip.part")
        );
        assert_eq!(suffixed(Path::new("a"), ".part.3"), Path::new("a.part.3"));
    }

    #[test]
    fn clean_partials_removes_only_this_files_partials() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("a.zip");
        for n in [
            "a.zip.part",
            "a.zip.part.0",
            "a.zip.part.7",
            "a.zip.part.63",
        ] {
            fs::write(t.path().join(n), b"x").unwrap();
        }
        for keep in ["a.zip", "b.zip.part", "a.zip.part.64", "a.zip.other"] {
            fs::write(t.path().join(keep), b"x").unwrap();
        }
        clean_partials(&d);
        assert_eq!(
            names(t.path()),
            vec!["a.zip", "a.zip.other", "a.zip.part.64", "b.zip.part"]
        );
        clean_partials(&d); // idempotent, nothing to remove
    }

    #[test]
    fn default_options_are_four_connections_from_8_mib() {
        let o = DownloadOptions::default();
        assert_eq!((o.connections, o.min_parallel_size), (4, 8 * 1024 * 1024));
    }

    // ---------------------------------------------------------------- strategy selection

    #[test]
    fn small_files_use_one_stream_even_with_ranges() {
        let data = pseudo_random(5_000);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(4, 10_000));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn one_connection_disables_parallel_mode() {
        let data = pseudo_random(50_000);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let (r, _) = run(&srv, "/f.bin", &t.path().join("f"), opts(1, 10));
        assert_eq!(r.unwrap(), Strategy::Single);
        let (r, _) = run(&srv, "/f.bin", &t.path().join("g"), opts(0, 10));
        assert_eq!(r.unwrap(), Strategy::Single);
    }

    #[test]
    fn connections_are_capped_at_sixteen() {
        let data = pseudo_random(100_000);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(100, 10));
        assert_eq!(r.unwrap(), Strategy::Parallel(16));
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(srv.count("GET", "/f.bin"), 16);
    }

    #[test]
    fn more_connections_than_bytes_still_downloads_everything() {
        let data = b"abc".to_vec();
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(4, 1));
        assert_eq!(r.unwrap(), Strategy::Parallel(4));
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn parallel_ranges_tile_the_file_exactly() {
        let data = pseudo_random(10_001);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        run(&srv, "/f.bin", &t.path().join("f"), opts(4, 10))
            .0
            .unwrap();
        let mut ranges: Vec<(u64, u64)> = srv
            .requests()
            .into_iter()
            .filter(|r| r.method == "GET")
            .map(|r| {
                let (a, b) = r.range.expect("every chunk request is ranged");
                (a, b.expect("with an explicit end"))
            })
            .collect();
        ranges.sort();
        assert_eq!(ranges.first().unwrap().0, 0);
        assert_eq!(ranges.last().unwrap().1, 10_000);
        for w in ranges.windows(2) {
            assert_eq!(w[0].1 + 1, w[1].0, "no gap or overlap: {ranges:?}");
        }
    }

    #[test]
    fn chunks_are_merged_in_order_even_when_the_first_finishes_last() {
        let data = pseudo_random(40_000);
        let served = Arc::new(AtomicUsize::new(0));
        let (d2, s2) = (data.clone(), served.clone());
        let srv = serve_with(move |req| {
            let reply = file_reply(&d2, req, true);
            if req.method == "GET" {
                if req.range.map(|r| r.0) == Some(0) {
                    // Hold the first chunk back until all the others have been answered.
                    let start = Instant::now();
                    while s2.load(Ordering::SeqCst) < 3 && start.elapsed() < Duration::from_secs(10)
                    {
                        std::thread::yield_now();
                    }
                } else {
                    s2.fetch_add(1, Ordering::SeqCst);
                }
            }
            reply
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        run(&srv, "/f.bin", &dest, opts(4, 10)).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn unknown_length_downloads_on_one_stream() {
        let data = pseudo_random(30_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| {
            let mut raw =
                b"HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n".to_vec();
            if req.method == "GET" {
                raw.extend_from_slice(&d2);
            }
            Reply::Raw(raw)
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, calls) = run(&srv, "/f.bin", &dest, opts(4, 10));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert!(
            calls.iter().all(|c| c.1 == 0),
            "total stays unknown: {calls:?}"
        );
    }

    #[test]
    fn empty_remote_file_produces_an_empty_file() {
        let srv = one_file(b"", true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(4, 1));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap().len(), 0);
    }

    #[test]
    fn redirects_are_followed_for_probe_and_download() {
        let data = pseudo_random(20_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| match req.path.as_str() {
            "/latest" => Reply::Ok {
                status: 302,
                headers: vec![("Location".into(), "/f.bin".into())],
                body: vec![],
            },
            "/f.bin" => file_reply(&d2, req, true),
            _ => Reply::status(404),
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/latest", &dest, opts(2, 10));
        assert_eq!(r.unwrap(), Strategy::Parallel(2));
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    // ---------------------------------------------------------------- destination handling

    #[test]
    fn creates_missing_parent_directories() {
        let srv = one_file(b"data", false);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("a").join("b").join("f");
        run(&srv, "/f.bin", &dest, opts(1, 1)).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"data");
    }

    #[test]
    fn an_existing_destination_is_replaced() {
        let srv = one_file(b"new", true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(&dest, b"old and longer").unwrap();
        run(&srv, "/f.bin", &dest, opts(1, 1)).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
    }

    #[test]
    fn a_failed_probe_removes_the_old_destination_and_leaves_no_partials() {
        let srv = serve(vec![], true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(&dest, b"old").unwrap();
        let (r, calls) = run(&srv, "/nope", &dest, opts(4, 1));
        assert!(r.is_err());
        assert!(calls.is_empty(), "no progress before the probe succeeds");
        assert!(names(t.path()).is_empty(), "{:?}", names(t.path()));
    }

    #[test]
    fn head_errors_are_reported() {
        for status in [404u16, 500, 301] {
            let srv = serve_with(move |req| {
                if req.method == "HEAD" {
                    Reply::status(status)
                } else {
                    Reply::bytes(b"x".to_vec())
                }
            });
            let t = tempfile::tempdir().unwrap();
            let (r, _) = run(&srv, "/f.bin", &t.path().join("f"), opts(1, 1));
            let err = r.unwrap_err();
            assert!(matches!(err, Error::Download(_)), "{err}");
        }
    }

    // ---------------------------------------------------------------- resume

    #[test]
    fn a_complete_part_file_is_published_without_another_get() {
        let data = pseudo_random(5_000);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(t.path().join("f.part"), &data).unwrap();
        let (r, calls) = run(&srv, "/f.bin", &dest, opts(1, 1));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(srv.count("GET", "/f.bin"), 0);
        assert_eq!(calls.first(), Some(&(5_000, 5_000)));
        assert_eq!(calls.last(), Some(&(5_000, 5_000)));
    }

    #[test]
    fn an_oversized_part_file_is_discarded() {
        let data = pseudo_random(5_000);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(t.path().join("f.part"), vec![9u8; 9_000]).unwrap();
        run(&srv, "/f.bin", &dest, opts(1, 1)).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn a_part_file_is_discarded_when_the_server_has_no_ranges() {
        let data = pseudo_random(5_000);
        let srv = one_file(&data, false);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(t.path().join("f.part"), &data[..1_000]).unwrap();
        let (r, calls) = run(&srv, "/f.bin", &dest, opts(1, 1));
        r.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(calls.first(), Some(&(0, 5_000)), "restarted from zero");
        assert!(srv.requests().iter().all(|r| r.range.is_none()));
    }

    #[test]
    fn a_stale_oversized_chunk_file_is_discarded() {
        let data = pseudo_random(8_000);
        let srv = one_file(&data, true);
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(t.path().join("f.part.0"), vec![9u8; 5_000]).unwrap(); // chunk is 2000
        run(&srv, "/f.bin", &dest, opts(4, 10)).0.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), data);
    }

    #[test]
    fn a_server_that_advertises_ranges_but_ignores_them_restarts_a_resumed_stream() {
        let data = pseudo_random(20_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| {
            let mut r = file_reply(&d2, req, true);
            if let Reply::Ok {
                status,
                headers,
                body,
            } = &mut r
                && *status == 206
            {
                // Pretend the Range header was not understood.
                *status = 200;
                headers.retain(|(k, _)| k != "Content-Range");
                *body = d2.clone();
            }
            r
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        fs::write(t.path().join("f.part"), &data[..4_000]).unwrap();
        let (r, calls) = run(&srv, "/f.bin", &dest, opts(1, 1));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(calls.first(), Some(&(4_000, 20_000)));
        assert_eq!(calls.last(), Some(&(20_000, 20_000)));
    }

    #[test]
    fn parallel_mode_fails_cleanly_when_ranges_are_advertised_but_ignored() {
        let data = pseudo_random(20_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| match file_reply(&d2, req, true) {
            Reply::Ok { headers, .. } if req.method == "GET" => Reply::Ok {
                status: 200,
                headers: headers
                    .into_iter()
                    .filter(|(k, _)| k != "Content-Range")
                    .collect(),
                body: d2.clone(),
            },
            other => other,
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(4, 10));
        let err = r.unwrap_err();
        assert!(matches!(err, Error::Download(_)), "{err}");
        assert!(!dest.exists(), "no half-written destination");
    }

    // ---------------------------------------------------------------- failures and retries

    #[test]
    fn persistent_server_errors_fail_after_the_retries() {
        let srv = serve_with(|req| {
            if req.method == "HEAD" {
                let data = vec![0u8; 1000];
                file_reply(&data, req, true)
            } else {
                Reply::status(500)
            }
        });
        let t = tempfile::tempdir().unwrap();
        for o in [opts(1, 1), opts(4, 10)] {
            let dest = t.path().join("f");
            let (r, _) = run(&srv, "/f.bin", &dest, o);
            let err = r.unwrap_err();
            assert!(matches!(err, Error::Download(_)), "{err}");
            assert!(err.to_string().contains("HTTP 500"), "{err}");
            assert!(!dest.exists());
        }
    }

    #[test]
    fn a_transient_server_error_is_retried() {
        let data = pseudo_random(10_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| {
            if req.method == "GET" && req.nth == 0 {
                Reply::status(503)
            } else {
                file_reply(&d2, req, true)
            }
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(1, 1));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert_eq!(srv.count("GET", "/f.bin"), 2);
    }

    #[test]
    fn single_stream_resumes_after_the_connection_drops_mid_download() {
        let data = pseudo_random(300_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| {
            if req.method == "GET" && req.nth == 0 {
                Reply::Truncated {
                    status: 200,
                    headers: vec![("Accept-Ranges".into(), "bytes".into())],
                    declared: d2.len(),
                    sent: d2[..100_000].to_vec(),
                }
            } else {
                file_reply(&d2, req, true)
            }
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, calls) = run(&srv, "/f.bin", &dest, opts(1, 1));
        assert_eq!(r.unwrap(), Strategy::Single);
        assert_eq!(fs::read(&dest).unwrap(), data);

        let gets: Vec<Request> = srv
            .requests()
            .into_iter()
            .filter(|r| r.method == "GET")
            .collect();
        assert_eq!(gets.len(), 2);
        let (resume_from, open_end) = gets[1].range.expect("second attempt resumes with Range");
        assert!(resume_from > 0 && resume_from <= 100_000, "{resume_from}");
        assert_eq!(open_end, None);
        // Progress never goes backwards across the retry.
        assert!(calls.windows(2).all(|w| w[0].0 <= w[1].0), "{calls:?}");
        assert_eq!(names(t.path()), vec!["f"]);
    }

    #[test]
    fn parallel_chunk_resumes_after_the_connection_drops() {
        let data = pseudo_random(80_000);
        let d2 = data.clone();
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let srv = serve_with(move |req| {
            // Chunk 1 starts at 20_000: drop its first connection after 5_000 bytes.
            if req.method == "GET"
                && req.range.map(|r| r.0) == Some(20_000)
                && !dropped.swap(true, Ordering::SeqCst)
            {
                let end = 39_999usize;
                return Reply::Truncated {
                    status: 206,
                    headers: vec![
                        ("Accept-Ranges".into(), "bytes".into()),
                        (
                            "Content-Range".into(),
                            format!("bytes 20000-{end}/{}", d2.len()),
                        ),
                    ],
                    declared: end - 20_000 + 1,
                    sent: d2[20_000..25_000].to_vec(),
                };
            }
            file_reply(&d2, req, true)
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(4, 10));
        assert_eq!(r.unwrap(), Strategy::Parallel(4));
        assert_eq!(fs::read(&dest).unwrap(), data);
        let resumed: Vec<u64> = srv
            .requests()
            .iter()
            .filter(|r| r.method == "GET")
            .filter_map(|r| r.range.map(|x| x.0))
            .filter(|a| (20_000..40_000).contains(a))
            .collect();
        assert_eq!(resumed.len(), 2, "chunk 1 was fetched twice: {resumed:?}");
        assert_eq!(names(t.path()), vec!["f"], "no partial files left behind");
    }

    #[test]
    fn a_connection_that_always_drops_is_an_error_and_keeps_the_partial_for_resuming() {
        let data = pseudo_random(50_000);
        let d2 = data.clone();
        let srv = serve_with(move |req| match file_reply(&d2, req, true) {
            // Every GET delivers at most 1_000 bytes of what it promised, then hangs up.
            Reply::Ok {
                status,
                headers,
                body,
            } if req.method == "GET" => Reply::Truncated {
                status,
                headers,
                declared: body.len(),
                sent: body[..1_000.min(body.len())].to_vec(),
            },
            other => other,
        });
        let t = tempfile::tempdir().unwrap();
        let dest = t.path().join("f");
        let (r, _) = run(&srv, "/f.bin", &dest, opts(1, 1));
        assert!(matches!(r.unwrap_err(), Error::Download(_)));
        assert!(!dest.exists());
        // The bytes that did arrive stay as a .part so the next run can resume.
        assert!(t.path().join("f.part").is_file());
        clean_partials(&dest);
        assert!(names(t.path()).is_empty());
    }

    #[test]
    fn parallel_failure_reports_the_root_cause_not_the_abort() {
        let data = pseudo_random(40_000);
        let d2 = data.clone();
        let failures = Arc::new(AtomicUsize::new(0));
        let f2 = failures.clone();
        let srv = serve_with(move |req| {
            let start = req.range.map(|r| r.0);
            if req.method == "GET" && start == Some(10_000) {
                f2.fetch_add(1, Ordering::SeqCst);
                return Reply::status(500);
            }
            if req.method == "GET" && start == Some(0) {
                // Chunk 0 answers only after chunk 1 has used up its retries.
                let t = Instant::now();
                while f2.load(Ordering::SeqCst) < 4 && t.elapsed() < Duration::from_secs(10) {
                    std::thread::yield_now();
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            file_reply(&d2, req, true)
        });
        let t = tempfile::tempdir().unwrap();
        let (r, _) = run(&srv, "/f.bin", &t.path().join("f"), opts(4, 10));
        let err = r.unwrap_err().to_string();
        assert!(err.contains("HTTP 500"), "root cause lost: {err}");
    }

    // ---------------------------------------------------------------- progress

    #[test]
    fn progress_starts_at_the_resume_point_and_ends_at_the_total() {
        let data = pseudo_random(200_000);
        let srv = one_file(&data, true);
        for (conns, min) in [(1usize, 1u64), (4, 10)] {
            let t = tempfile::tempdir().unwrap();
            let dest = t.path().join("f");
            let (r, calls) = run(&srv, "/f.bin", &dest, opts(conns, min));
            r.unwrap();
            assert_eq!(calls.first(), Some(&(0, 200_000)));
            assert_eq!(calls.last(), Some(&(200_000, 200_000)));
            assert!(calls.iter().all(|c| c.1 == 200_000), "constant total");
            assert!(
                calls.windows(2).all(|w| w[0].0 <= w[1].0),
                "monotonic: {calls:?}"
            );
            assert!(calls.iter().all(|c| c.0 <= c.1));
        }
    }
}
