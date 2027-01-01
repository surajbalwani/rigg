//! Test-only helpers: a small programmable HTTP/1.1 server and a zip builder.
//!
//! The server runs on a loopback port picked by the OS, so tests never touch the network.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A server address that always refuses. Nothing can listen on port 0 (binding it picks another
/// port), unlike a port that was bound and released, which a parallel test can be given.
pub(crate) const DEAD_URL: &str = "http://127.0.0.1:0";

/// One parsed request, as seen by a handler and recorded in [`TestServer::requests`].
#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    /// Lowercased header name -> value.
    pub headers: HashMap<String, String>,
    /// `Range: bytes=a-b` as `(a, Some(b))`, or `(a, None)` for an open end.
    pub range: Option<(u64, Option<u64>)>,
    /// How many requests with the same method and path came before this one.
    pub nth: usize,
}

/// What the server does with a request.
pub(crate) enum Reply {
    /// A normal response; `Content-Length` and `Connection: close` are added.
    Ok {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// Declare `declared` bytes but send only `sent`, then close (a connection drop).
    Truncated {
        status: u16,
        headers: Vec<(String, String)>,
        declared: usize,
        sent: Vec<u8>,
    },
    /// Bytes written verbatim (for responses without `Content-Length`).
    Raw(Vec<u8>),
    /// Close the connection without answering.
    Close,
}

impl Reply {
    pub fn status(status: u16) -> Reply {
        Reply::Ok {
            status,
            headers: vec![],
            body: vec![],
        }
    }

    pub fn bytes(body: Vec<u8>) -> Reply {
        Reply::Ok {
            status: 200,
            headers: vec![],
            body,
        }
    }
}

/// The usual file responder: `HEAD` and `GET`, optional `Accept-Ranges` / `206` support.
pub(crate) fn file_reply(data: &[u8], req: &Request, ranges: bool) -> Reply {
    let mut headers = Vec::new();
    if ranges {
        headers.push(("Accept-Ranges".to_string(), "bytes".to_string()));
    }
    match req.range {
        Some((a, b)) if ranges && req.method == "GET" => {
            let len = data.len() as u64;
            if a >= len {
                return Reply::status(416);
            }
            let b = b.unwrap_or(len - 1).min(len - 1);
            headers.push(("Content-Range".to_string(), format!("bytes {a}-{b}/{len}")));
            Reply::Ok {
                status: 206,
                headers,
                body: data[a as usize..=b as usize].to_vec(),
            }
        }
        _ => Reply::Ok {
            status: 200,
            headers,
            body: data.to_vec(),
        },
    }
}

pub(crate) struct TestServer {
    pub url: String,
    stop: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<Request>>>,
}

impl TestServer {
    /// Every request received so far, in arrival order.
    pub fn requests(&self) -> Vec<Request> {
        self.log.lock().unwrap().clone()
    }

    /// Requests with this method and path.
    pub fn count(&self, method: &str, path: &str) -> usize {
        self.requests()
            .iter()
            .filter(|r| r.method == method && r.path == path)
            .count()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake the accept loop so the thread ends.
        let _ = std::net::TcpStream::connect(self.url.trim_start_matches("http://"));
    }
}

/// Start a server that answers every request with `handler(request)`.
pub(crate) fn serve_with(
    handler: impl Fn(&Request) -> Reply + Send + Sync + 'static,
) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(Vec::<Request>::new()));
    let handler = Arc::new(handler);
    let (stop2, log2) = (stop.clone(), log.clone());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if stop2.load(Ordering::Relaxed) {
                break;
            }
            let Ok(mut s) = conn else { continue };
            let (handler, log) = (handler.clone(), log2.clone());
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut b = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&b[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf).to_string();
                let mut lines = head.lines();
                let first = lines.next().unwrap_or_default();
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or_default().to_string();
                let path = parts.next().unwrap_or_default().to_string();
                let headers: HashMap<String, String> = lines
                    .filter_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
                    })
                    .collect();
                let range = headers
                    .get("range")
                    .and_then(|r| r.strip_prefix("bytes="))
                    .and_then(|r| {
                        let (a, b) = r.split_once('-')?;
                        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()))
                    });
                let req = {
                    let mut log = log.lock().unwrap();
                    let nth = log
                        .iter()
                        .filter(|r| r.method == method && r.path == path)
                        .count();
                    let req = Request {
                        method,
                        path,
                        headers,
                        range,
                        nth,
                    };
                    log.push(req.clone());
                    req
                };
                let head_only = req.method == "HEAD";
                let write_head = |s: &mut std::net::TcpStream,
                                  status: u16,
                                  headers: &[(String, String)],
                                  len: usize| {
                    let mut h = format!("HTTP/1.1 {status} X\r\nContent-Length: {len}\r\n");
                    for (k, v) in headers {
                        h.push_str(&format!("{k}: {v}\r\n"));
                    }
                    h.push_str("Connection: close\r\n\r\n");
                    let _ = s.write_all(h.as_bytes());
                };
                match handler(&req) {
                    Reply::Ok {
                        status,
                        headers,
                        body,
                    } => {
                        write_head(&mut s, status, &headers, body.len());
                        if !head_only {
                            let _ = s.write_all(&body);
                        }
                    }
                    Reply::Truncated {
                        status,
                        headers,
                        declared,
                        sent,
                    } => {
                        write_head(&mut s, status, &headers, declared);
                        let _ = s.write_all(&sent);
                    }
                    Reply::Raw(bytes) => {
                        let _ = s.write_all(&bytes);
                    }
                    Reply::Close => {}
                }
                let _ = s.flush();
            });
        }
    });
    TestServer { url, stop, log }
}

/// Serve fixed `files` (path -> bytes), 404 for anything else.
pub(crate) fn serve(files: Vec<(String, Vec<u8>)>, ranges: bool) -> TestServer {
    serve_with(
        move |req| match files.iter().find(|(p, _)| *p == req.path) {
            Some((_, data)) => file_reply(data, req, ranges),
            None => Reply::status(404),
        },
    )
}

/// Deterministic pseudo-random bytes.
pub(crate) fn pseudo_random(n: usize) -> Vec<u8> {
    let mut x: u32 = 12345;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            (x >> 24) as u8
        })
        .collect()
}

/// Write a zip with the given entries (names ending in `/` are directories).
pub(crate) fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new(File::create(path).unwrap());
    for (name, data) in entries {
        if name.ends_with('/') {
            z.add_directory(*name, SimpleFileOptions::default())
                .unwrap();
        } else {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
    }
    z.finish().unwrap();
}
