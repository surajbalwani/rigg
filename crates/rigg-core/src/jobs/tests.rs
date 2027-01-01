use super::*;
use crate::Error;
use crate::adopt::{AdoptDeps, AdoptError};
use crate::install::DownloadOptions;
use crate::install::testutil::{TestServer, make_zip, pseudo_random, serve};
use crate::install::verify;
use crate::movein::MoveError;
use serde_json::json;
use std::path::PathBuf;
use std::sync::mpsc;

const TAG: &str = "v1.2.3";
const WAIT: Duration = Duration::from_secs(60);
const DEAD: &str = "http://127.0.0.1:1";

// ---------------------------------------------------------------- fixtures

fn dist_files(entries: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    let t = tempfile::tempdir().unwrap();
    let zp = t.path().join("d.zip");
    make_zip(&zp, entries);
    let zip = std::fs::read(&zp).unwrap();
    let name = format!("node-{TAG}-win-x64.zip");
    let sums = format!("{}  {name}\n", verify::sha256_hex(&zip));
    let index = format!(
        r#"[
          {{"version":"{TAG}","date":"2025-01-01","files":["win-x64-zip"],"lts":"Fake"}},
          {{"version":"v1.2.2","date":"2024-12-01","files":["win-x64-zip"],"lts":false}}
        ]"#
    );
    vec![
        ("/index.json".into(), index.into_bytes()),
        (format!("/{TAG}/SHASUMS256.txt"), sums.into_bytes()),
        (format!("/{TAG}/SHASUMS256.txt.sig"), b"sig".to_vec()),
        (format!("/{TAG}/{name}"), zip),
    ]
}

fn good_entries(pad: &[u8]) -> Vec<(String, Vec<u8>)> {
    let top = format!("node-{TAG}-win-x64");
    vec![
        (format!("{top}/"), vec![]),
        (format!("{top}/node.exe"), b"EXE".to_vec()),
        (
            format!("{top}/node_modules/npm/bin/npm-cli.js"),
            b"//npm".to_vec(),
        ),
        (format!("{top}/pad.bin"), pad.to_vec()),
    ]
}

fn dist(pad: usize) -> Vec<(String, Vec<u8>)> {
    let owned = good_entries(&pseudo_random(pad));
    let entries: Vec<(&str, &[u8])> = owned
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    dist_files(&entries)
}

fn test_env(home: &Path, url: &str, opts: DownloadOptions) -> Env {
    let mut e = Env::new(home.to_path_buf());
    e.dist_url = url.to_string();
    e.arch = "x64".into();
    e.download = opts;
    e.verify = Arc::new(|_, _| Ok("test-key".to_string()));
    e
}

struct Rig {
    srv: TestServer,
    home: tempfile::TempDir,
    sink: Arc<RecordingSink>,
    q: JobQueue,
}

impl Rig {
    fn new(files: Vec<(String, Vec<u8>)>) -> Rig {
        Self::with(files, DownloadOptions::default(), PROGRESS_INTERVAL)
    }

    fn with(files: Vec<(String, Vec<u8>)>, opts: DownloadOptions, interval: Duration) -> Rig {
        let srv = serve(files, true);
        let home = tempfile::tempdir().unwrap();
        let sink = Arc::new(RecordingSink::new());
        let env = test_env(home.path(), &srv.url, opts);
        let q = JobQueue::with_progress_interval(env, sink.clone(), interval);
        Rig { srv, home, sink, q }
    }

    fn run(&self, req: JobRequest) -> JobSummary {
        let id = self.q.submit(req).unwrap();
        self.q.wait(&id, WAIT).expect("job settles")
    }

    fn version_dir(&self) -> PathBuf {
        self.home.path().join("versions").join("node").join("1.2.3")
    }

    fn assert_nothing_left(&self) {
        assert!(!self.version_dir().exists(), "no version dir");
        let versions = self.home.path().join("versions/node");
        if versions.is_dir() {
            for e in std::fs::read_dir(&versions).unwrap() {
                let n = e.unwrap().file_name().to_string_lossy().into_owned();
                assert!(!n.starts_with(".tmp-"), "temp dir left: {n}");
            }
        }
        let cache = self.home.path().join("cache");
        if cache.is_dir() {
            for e in std::fs::read_dir(&cache).unwrap() {
                let n = e.unwrap().file_name().to_string_lossy().into_owned();
                assert!(!n.contains(".part"), "partial left: {n}");
            }
        }
    }
}

fn install(spec: &str) -> JobRequest {
    JobRequest::Install {
        toolchain: "node".into(),
        spec: spec.into(),
    }
}

fn set_default(version: &str) -> JobRequest {
    JobRequest::SetDefault {
        toolchain: "node".into(),
        version: version.into(),
    }
}

fn uninstall(version: &str, force: Option<bool>) -> JobRequest {
    JobRequest::Uninstall {
        toolchain: "node".into(),
        version: version.into(),
        force,
    }
}

fn adopt(toolchain: &str) -> JobRequest {
    JobRequest::Adopt {
        toolchain: toolchain.into(),
        path: "C:\\x".into(),
    }
}

fn stage_order(events: &[JobEvent]) -> Vec<StageName> {
    events
        .iter()
        .filter_map(|e| match e {
            JobEvent::Stage { stage, .. } => Some(*stage),
            _ => None,
        })
        .collect()
}

fn states(events: &[JobEvent]) -> Vec<JobState> {
    events
        .iter()
        .filter_map(|e| match e {
            JobEvent::State { state, .. } => Some(*state),
            _ => None,
        })
        .collect()
}

fn code_of(s: &JobSummary) -> ErrorCode {
    s.error.as_ref().expect("an error").code
}

/// Blocks the emitting thread at `job-N`'s `running` event until `release` is called.
struct Gate {
    tx: mpsc::Sender<()>,
}

impl Gate {
    fn on(sink: &RecordingSink, job_id: &'static str) -> Gate {
        let (tx, rx) = mpsc::channel::<()>();
        let rx = Mutex::new(rx);
        sink.set_hook(move |e| {
            if let Event::Job(JobEvent::State {
                job_id: id,
                state: JobState::Running,
                ..
            }) = e
                && id == job_id
            {
                let _ = rx.lock().unwrap().recv();
            }
        });
        Gate { tx }
    }

    fn release(&self) {
        self.tx.send(()).unwrap();
    }
}

/// Cancels the job as soon as an event matching `pred` is seen.
fn cancel_when(rig: &Rig, pred: impl Fn(&JobEvent) -> bool + Send + Sync + 'static) {
    let q = rig.q.clone();
    rig.sink.set_hook(move |e| {
        if let Event::Job(j) = e
            && pred(j)
        {
            q.cancel(j.job_id());
        }
    });
}

// ---------------------------------------------------------------- move

fn move_request(mode: crate::movein::MoveMode, scan: &str) -> JobRequest {
    JobRequest::Move {
        toolchain: "node".into(),
        mode,
        scan: scan.into(),
    }
}

/// A queue whose machine is a pretend PC with nvm on it.
fn move_rig() -> (
    Arc<crate::movein::testkit::Fake>,
    Arc<RecordingSink>,
    JobQueue,
) {
    let fake = Arc::new(crate::movein::testkit::Fake::new());
    fake.nvm(&["20.1.0"]);
    let src = fake.dir(crate::shims::SHIM_SOURCE_NAME);
    crate::movein::testkit::write(&src, "shim");
    let mut env = Env::new(fake.home());
    env.shim_source = Some(src);
    env.adopt_deps = AdoptDeps::new(
        |exe| {
            let s = std::fs::read_to_string(exe).map_err(|e| e.to_string())?;
            Ok(s.replace("EXE-", "v"))
        },
        |_| None,
    );
    env.machine = Some(fake.clone());
    let sink = Arc::new(RecordingSink::new());
    let q = JobQueue::new(env, sink.clone());
    (fake, sink, q)
}

fn move_id(fake: &crate::movein::testkit::Fake) -> String {
    crate::movein::scan(fake, &fake.home()).unwrap().id
}

fn finished(q: &JobQueue, req: JobRequest) -> JobSummary {
    let id = q.submit(req).unwrap();
    q.wait(&id, WAIT).expect("job settles")
}

#[test]
fn a_move_reports_each_step_and_what_it_did() {
    use crate::movein::MoveMode;
    let (fake, sink, q) = move_rig();
    let done = finished(&q, move_request(MoveMode::Everything, &move_id(&fake)));
    assert_eq!(done.state, JobState::Succeeded, "{:?}", done.error);
    assert_eq!(
        serde_json::to_value(done.result.unwrap()).unwrap(),
        json!({"kind": "move", "mode": "everything", "versions": ["20.1.0"], "tools": [], "left": []})
    );
    let steps: Vec<_> = sink
        .job_events(&done.job_id)
        .into_iter()
        .filter(|e| matches!(e, JobEvent::Step { .. }))
        .map(|e| serde_json::to_value(e).unwrap())
        .collect();
    assert_eq!(
        steps[0],
        json!({"type": "step", "jobId": done.job_id, "step": "copy", "name": "Node 20.1.0",
               "index": 1, "total": 3, "canStop": true})
    );
    assert_eq!(steps[2]["step"], "remove");
    assert_eq!(steps[2]["canStop"], false);
    assert!(
        sink.events()
            .iter()
            .any(|e| matches!(e, Event::Changed { toolchains } if toolchains == &["node"]))
    );
}

#[test]
fn a_stale_move_fails_and_still_says_node_changed() {
    use crate::movein::MoveMode;
    let (_fake, sink, q) = move_rig();
    let done = finished(&q, move_request(MoveMode::Fresh, "old"));
    assert_eq!(done.state, JobState::Failed);
    assert_eq!(code_of(&done), ErrorCode::StalePreview);
    assert_eq!(
        serde_json::to_value(ErrorCode::StalePreview).unwrap(),
        "stale-preview"
    );
    assert!(
        sink.events()
            .iter()
            .any(|e| matches!(e, Event::Changed { .. }))
    );
}

#[test]
fn a_move_can_be_cancelled_before_anything_is_removed() {
    use crate::movein::MoveMode;
    let (fake, sink, q) = move_rig();
    let queue = q.clone();
    sink.set_hook(move |e| {
        if let Event::Job(j @ JobEvent::Step { .. }) = e {
            queue.cancel(j.job_id());
        }
    });
    let done = finished(&q, move_request(MoveMode::Everything, &move_id(&fake)));
    assert_eq!(done.state, JobState::Cancelled);
    assert!(fake.calls().is_empty());
}

#[test]
fn one_move_at_a_time_and_only_with_a_machine() {
    use crate::movein::MoveMode;
    let (_fake, sink, q) = move_rig();
    let gate = Gate::on(&sink, "job-1");
    q.submit(move_request(MoveMode::Fresh, "a")).unwrap();
    let again = q.submit(move_request(MoveMode::Everything, "b"));
    assert_eq!(again.unwrap_err().code, ErrorCode::Busy);
    gate.release();

    let home = tempfile::tempdir().unwrap();
    let q = JobQueue::new(
        Env::new(home.path().to_path_buf()),
        Arc::new(RecordingSink::new()),
    );
    let done = finished(&q, move_request(MoveMode::Fresh, "a"));
    assert_eq!(code_of(&done), ErrorCode::Unsupported);

    let r: JobRequest = serde_json::from_value(
        json!({"kind": "move", "toolchain": "node", "mode": "everything", "scan": "x"}),
    )
    .unwrap();
    assert_eq!(r, move_request(MoveMode::Everything, "x"));
}

// ---------------------------------------------------------------- wire format

#[test]
fn requests_parse_from_the_contract_json() {
    let r: JobRequest =
        serde_json::from_value(json!({"kind":"install","toolchain":"node","spec":"lts/*"}))
            .unwrap();
    assert_eq!(r, install("lts/*"));
    let r: JobRequest = serde_json::from_value(
        json!({"kind":"uninstall","toolchain":"node","version":"22.1.0","force":true}),
    )
    .unwrap();
    assert_eq!(r, uninstall("22.1.0", Some(true)));
    let r: JobRequest =
        serde_json::from_value(json!({"kind":"uninstall","toolchain":"node","version":"22.1.0"}))
            .unwrap();
    assert_eq!(r, uninstall("22.1.0", None));
    let r: JobRequest =
        serde_json::from_value(json!({"kind":"set-default","toolchain":"node","version":"22.1.0"}))
            .unwrap();
    assert_eq!(r, set_default("22.1.0"));
    let r: JobRequest = serde_json::from_value(
        json!({"kind":"pin-project","toolchain":"node","dir":"C:\\p","spec":"22"}),
    )
    .unwrap();
    assert!(matches!(r, JobRequest::PinProject { .. }));
    let r: JobRequest =
        serde_json::from_value(json!({"kind":"adopt","toolchain":"node","path":"C:\\n"})).unwrap();
    assert_eq!(r.toolchain(), "node");
    assert!(serde_json::from_value::<JobRequest>(json!({"kind":"explode"})).is_err());
}

#[test]
fn events_and_summaries_serialize_as_the_contract_says() {
    let ev = |e: JobEvent| serde_json::to_value(e).unwrap();
    assert_eq!(
        ev(JobEvent::State {
            job_id: "j".into(),
            state: JobState::Running,
            result: None,
            error: None
        }),
        json!({"jobId":"j","type":"state","state":"running"})
    );
    assert_eq!(
        ev(JobEvent::Stage {
            job_id: "j".into(),
            stage: StageName::Signature
        }),
        json!({"jobId":"j","type":"stage","stage":"signature"})
    );
    assert_eq!(
        ev(JobEvent::Progress {
            job_id: "j".into(),
            stage: ProgressStage::Download,
            done: 5,
            total: None
        }),
        json!({"jobId":"j","type":"progress","stage":"download","done":5,"total":null})
    );
    assert_eq!(
        ev(JobEvent::Log {
            job_id: "j".into(),
            level: LogLevel::Warn,
            message: "m".into()
        }),
        json!({"jobId":"j","type":"log","level":"warn","message":"m"})
    );
    let done = ev(JobEvent::State {
        job_id: "j".into(),
        state: JobState::Succeeded,
        result: Some(JobResult::Install {
            version: "1.2.3".into(),
            path: "p".into(),
            already_installed: false,
            set_as_default: true,
        }),
        error: None,
    });
    assert_eq!(
        done["result"],
        json!({"kind":"install","version":"1.2.3","path":"p","alreadyInstalled":false,"setAsDefault":true})
    );
    let summary = JobSummary {
        job_id: "job-1".into(),
        request: install("22"),
        state: JobState::Failed,
        started_at: Some("t".into()),
        finished_at: None,
        result: None,
        error: Some(JobError {
            code: ErrorCode::NotInstalled,
            message: "m".into(),
            hint: None,
        }),
    };
    assert_eq!(
        serde_json::to_value(&summary).unwrap(),
        json!({"jobId":"job-1","request":{"kind":"install","toolchain":"node","spec":"22"},
               "state":"failed","startedAt":"t","finishedAt":null,"result":null,
               "error":{"code":"not-installed","message":"m","hint":null}})
    );
    for (c, s) in [
        (ErrorCode::IsDefault, "is-default"),
        (ErrorCode::NoMatch, "no-match"),
        (ErrorCode::InvalidSpec, "invalid-spec"),
        (ErrorCode::Busy, "busy"),
    ] {
        assert_eq!(serde_json::to_value(c).unwrap(), json!(s));
    }
    let r = JobResult::PinProject {
        file: "f".into(),
        spec: "s".into(),
        installed: true,
    };
    assert_eq!(serde_json::to_value(r).unwrap()["kind"], "pin-project");
    let r = JobResult::Adopt {
        version: "v".into(),
        from: "a".into(),
        to: "b".into(),
        already_installed: false,
        set_as_default: true,
    };
    assert_eq!(
        serde_json::to_value(r).unwrap(),
        json!({"kind":"adopt","version":"v","from":"a","to":"b","alreadyInstalled":false,"setAsDefault":true})
    );
    assert_eq!(
        serde_json::to_value(ErrorCode::InvalidPath).unwrap(),
        json!("invalid-path")
    );
    assert_eq!(
        serde_json::to_value(StageName::Copy).unwrap(),
        json!("copy")
    );
    assert_eq!(
        serde_json::to_value(JobEvent::Progress {
            job_id: "j".into(),
            stage: ProgressStage::Copy,
            done: 1,
            total: Some(2)
        })
        .unwrap(),
        json!({"jobId":"j","type":"progress","stage":"copy","done":1,"total":2})
    );
}

#[test]
fn iso8601_formats_utc() {
    assert_eq!(iso8601(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    let at = |s| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
    assert_eq!(iso8601(at(951_782_400)), "2000-02-29T00:00:00Z");
    assert_eq!(iso8601(at(1_700_000_000)), "2023-11-14T22:13:20Z");
    let now = iso8601(SystemTime::now());
    assert_eq!(now.len(), 20);
    assert!(now.ends_with('Z'));
}

// ---------------------------------------------------------------- throttle

#[test]
fn throttle_allows_ten_per_second() {
    let mut t = Throttle::new(Duration::from_millis(100));
    let base = Instant::now();
    let at = |ms| base + Duration::from_millis(ms);
    assert!(t.allow(at(0), false));
    assert!(!t.allow(at(50), false));
    assert!(!t.allow(at(99), false));
    assert!(t.allow(at(100), false));
    assert!(!t.allow(at(150), false));
    assert!(t.allow(at(160), true), "forced events always pass");
    assert!(!t.allow(at(200), false), "and restart the interval");
    t.reset();
    assert!(t.allow(at(201), false));
}

#[test]
fn the_emitter_throttles_progress_but_never_the_final_one() {
    let sink = Arc::new(RecordingSink::new());
    let em = Emitter::new("j", sink.clone(), Duration::from_secs(3600));
    for done in 0..=100u64 {
        em.progress(Progress {
            stage: Stage::Downloading,
            downloaded: done,
            total: 100,
        });
    }
    let ev = sink.job_events("j");
    let progress: Vec<u64> = ev
        .iter()
        .filter_map(|e| match e {
            JobEvent::Progress { done, .. } => Some(*done),
            _ => None,
        })
        .collect();
    assert_eq!(progress, vec![0, 100]);
    assert_eq!(stage_order(&ev), vec![StageName::Download]);
    // An unknown total is reported as null.
    em.progress(Progress {
        stage: Stage::Extracting,
        downloaded: 1,
        total: 0,
    });
    assert!(matches!(
        sink.job_events("j").last().unwrap(),
        JobEvent::Progress {
            stage: ProgressStage::Extract,
            total: None,
            ..
        }
    ));
}

// ---------------------------------------------------------------- install

#[test]
fn an_install_emits_state_stage_progress_and_changed_in_order() {
    let rig = Rig::new(dist(2000));
    let id = rig.q.submit(install("1.2.3")).unwrap();
    let s = rig.q.wait(&id, WAIT).unwrap();

    assert_eq!(s.state, JobState::Succeeded, "{s:?}");
    assert_eq!(
        s.result,
        Some(JobResult::Install {
            version: "1.2.3".into(),
            path: rig.version_dir().to_string_lossy().into_owned(),
            already_installed: false,
            set_as_default: true,
        })
    );
    assert!(s.started_at.is_some() && s.finished_at.is_some());
    assert_eq!(
        std::fs::read(rig.version_dir().join("node.exe")).unwrap(),
        b"EXE"
    );
    assert_eq!(
        crate::config::get_default(&rig.home.path().join("config.toml"), crate::Tool::Node)
            .unwrap()
            .as_deref(),
        Some("1.2.3")
    );

    let ev = rig.sink.job_events(&id);
    assert_eq!(
        stage_order(&ev),
        vec![
            StageName::Index,
            StageName::Signature,
            StageName::Download,
            StageName::Verify,
            StageName::Extract,
            StageName::Finalize
        ]
    );
    assert_eq!(
        states(&ev),
        vec![JobState::Queued, JobState::Running, JobState::Succeeded]
    );
    // queued, running first; the result rides on the last state event.
    assert!(matches!(
        &ev[0],
        JobEvent::State {
            state: JobState::Queued,
            ..
        }
    ));
    assert!(matches!(
        &ev[1],
        JobEvent::State {
            state: JobState::Running,
            ..
        }
    ));
    match ev.last().unwrap() {
        JobEvent::State {
            state: JobState::Succeeded,
            result: Some(_),
            error: None,
            ..
        } => {}
        other => panic!("last event: {other:?}"),
    }
    // Stage events come before the progress of their stage; stages never repeat.
    let first_dl = ev
        .iter()
        .position(|e| {
            matches!(
                e,
                JobEvent::Progress {
                    stage: ProgressStage::Download,
                    ..
                }
            )
        })
        .unwrap();
    let dl_stage = ev
        .iter()
        .position(|e| {
            matches!(
                e,
                JobEvent::Stage {
                    stage: StageName::Download,
                    ..
                }
            )
        })
        .unwrap();
    assert!(dl_stage < first_dl);
    let dl: Vec<(u64, Option<u64>)> = ev
        .iter()
        .filter_map(|e| match e {
            JobEvent::Progress {
                stage: ProgressStage::Download,
                done,
                total,
                ..
            } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(dl.first().unwrap().0, 0);
    let (done, total) = *dl.last().unwrap();
    assert_eq!(Some(done), total, "the final progress reaches the total");
    assert!(dl.windows(2).all(|w| w[0].0 <= w[1].0));
    assert!(ev.iter().any(|e| matches!(
        e,
        JobEvent::Progress { stage: ProgressStage::Extract, done, total: Some(t), .. } if done == t
    )));

    // `changed` follows the final state event, once.
    let all = rig.sink.events();
    assert_eq!(
        all.last().unwrap(),
        &Event::Changed {
            toolchains: vec!["node".into()]
        }
    );
    assert_eq!(
        all.iter()
            .filter(|e| matches!(e, Event::Changed { .. }))
            .count(),
        1
    );
}

#[test]
fn installing_again_is_a_no_op_that_says_so() {
    let rig = Rig::new(dist(100));
    rig.run(install("1.2.3"));
    let id = rig.q.submit(install("1")).unwrap();
    let s = rig.q.wait(&id, WAIT).unwrap();
    assert_eq!(s.state, JobState::Succeeded);
    match s.result.unwrap() {
        JobResult::Install {
            version,
            already_installed,
            set_as_default,
            ..
        } => {
            assert_eq!(version, "1.2.3");
            assert!(already_installed);
            assert!(!set_as_default, "a default already exists");
        }
        other => panic!("{other:?}"),
    }
    let ev = rig.sink.job_events(&id);
    assert!(!stage_order(&ev).contains(&StageName::Download));
    assert!(ev.iter().any(|e| matches!(
        e,
        JobEvent::Log { level: LogLevel::Info, message, .. } if message.contains("already installed")
    )));
}

#[test]
fn an_offline_index_note_is_logged_as_a_warning() {
    let rig = Rig::new(dist(100));
    rig.run(install("1.2.3"));
    // Make the cached index stale and the mirror unreachable.
    let idx = rig.home.path().join("cache/index.json");
    let f = std::fs::File::options().write(true).open(&idx).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(7200))
        .unwrap();
    drop(f);
    let env = test_env(rig.home.path(), DEAD, DownloadOptions::default());
    let sink = Arc::new(RecordingSink::new());
    let q = JobQueue::new(env, sink.clone());
    let id = q.submit(install("1")).unwrap();
    assert_eq!(q.wait(&id, WAIT).unwrap().state, JobState::Succeeded);
    assert!(sink.job_events(&id).iter().any(|e| matches!(
        e,
        JobEvent::Log { level: LogLevel::Warn, message, .. } if message.contains("using the cached copy")
    )));
}

#[test]
fn shim_trouble_is_a_warning_not_a_failure() {
    let mut rig = Rig::new(dist(100));
    let mut env = rig.q.env().clone();
    env.shim_source = Some(rig.home.path().join("no-such-shim.exe"));
    rig.q = JobQueue::new(env, rig.sink.clone());
    let id = rig.q.submit(install("1.2.3")).unwrap();
    assert_eq!(rig.q.wait(&id, WAIT).unwrap().state, JobState::Succeeded);
    assert!(rig.sink.job_events(&id).iter().any(|e| matches!(
        e,
        JobEvent::Log { level: LogLevel::Warn, message, .. } if message.starts_with("could not put rigg's files in place")
    )));
}

// ---------------------------------------------------------------- queue behaviour

#[test]
fn a_duplicate_install_is_rejected_as_busy_and_the_queue_keeps_order() {
    let rig = Rig::new(dist(100));
    let gate = Gate::on(&rig.sink, "job-1");
    let a = rig.q.submit(install("1.2.3")).unwrap();
    assert_eq!(a, "job-1");

    let busy = rig.q.submit(install(" 1.2.3 ")).unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);
    assert!(busy.message.contains("already being installed"), "{busy:?}");
    assert!(busy.hint.is_some());
    assert_eq!(rig.q.list().len(), 1, "a rejected request creates no job");

    // A different spec is accepted and waits its turn.
    let b = rig.q.submit(install("1.2")).unwrap();
    assert_eq!(rig.q.get(&b).unwrap().state, JobState::Queued);
    // So is an identical uninstall once, but not twice.
    let c = rig.q.submit(uninstall("1.2.3", None)).unwrap();
    assert_eq!(
        rig.q.submit(uninstall("1.2.3", None)).unwrap_err().code,
        ErrorCode::Busy
    );

    gate.release();
    for id in [&a, &b, &c] {
        rig.q.wait(id, WAIT).unwrap();
    }
    // The same install is accepted again once the first has finished.
    assert!(rig.q.submit(install("1.2.3")).is_ok());

    // Serialized in submission order: each job's `succeeded`/`failed` precedes the next `running`.
    let order: Vec<(String, JobState)> = rig
        .sink
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Job(JobEvent::State { job_id, state, .. })
                if state != JobState::Queued && job_id != "job-4" =>
            {
                Some((job_id, state))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        order[..6].to_vec(),
        vec![
            ("job-1".to_string(), JobState::Running),
            ("job-1".to_string(), JobState::Succeeded),
            ("job-2".to_string(), JobState::Running),
            ("job-2".to_string(), JobState::Succeeded),
            ("job-3".to_string(), JobState::Running),
            // 1.2.3 is the default (set by the first install), so the uninstall is refused.
            ("job-3".to_string(), JobState::Failed),
        ]
    );
    let s = rig.q.get(&c).unwrap();
    assert_eq!(code_of(&s), ErrorCode::IsDefault);
}

#[test]
fn toolchains_have_independent_lanes() {
    let rig = Rig::new(dist(100));
    let gate = Gate::on(&rig.sink, "job-1");
    let node = rig.q.submit(install("1.2.3")).unwrap();
    // The node lane is blocked inside job-1; another toolchain still runs.
    let py = rig.q.submit(adopt("python")).unwrap();
    let s = rig.q.wait(&py, WAIT).unwrap();
    assert_eq!(code_of(&s), ErrorCode::Unsupported);
    // The worker may not have picked up job-1 yet; wait until it is inside the gate.
    let deadline = Instant::now() + WAIT;
    while rig.q.get(&node).unwrap().state == JobState::Queued {
        assert!(Instant::now() < deadline, "job-1 never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(rig.q.get(&node).unwrap().state, JobState::Running);
    gate.release();
    assert_eq!(rig.q.wait(&node, WAIT).unwrap().state, JobState::Succeeded);
}

#[test]
fn a_queued_job_can_be_cancelled_and_never_runs() {
    let rig = Rig::new(dist(100));
    let gate = Gate::on(&rig.sink, "job-1");
    let a = rig.q.submit(install("1.2.3")).unwrap();
    let b = rig.q.submit(set_default("9")).unwrap();
    assert!(rig.q.cancel(&b));
    assert!(!rig.q.cancel(&b), "already finished");
    let s = rig.q.get(&b).unwrap();
    assert_eq!(s.state, JobState::Cancelled);
    assert_eq!(code_of(&s), ErrorCode::Cancelled);
    gate.release();
    rig.q.wait(&a, WAIT).unwrap();
    rig.q.wait(&b, WAIT).unwrap();
    let ev = rig.sink.job_events(&b);
    assert_eq!(states(&ev), vec![JobState::Queued, JobState::Cancelled]);
    assert_eq!(
        rig.sink
            .events()
            .iter()
            .filter(|e| matches!(e, Event::Changed { .. }))
            .count(),
        2,
        "every finished job, cancelled ones included, announces a change"
    );
}

#[test]
fn cancel_of_unknown_or_finished_jobs_is_false() {
    let rig = Rig::new(dist(100));
    assert!(!rig.q.cancel("job-404"));
    let s = rig.run(adopt("node"));
    assert!(!rig.q.cancel(&s.job_id));
    assert!(rig.q.wait("job-404", Duration::from_millis(10)).is_none());
    assert!(rig.q.get("job-404").is_none());
}

#[test]
fn wait_times_out_on_a_job_that_is_still_running() {
    let rig = Rig::new(dist(100));
    let gate = Gate::on(&rig.sink, "job-1");
    let a = rig.q.submit(install("1.2.3")).unwrap();
    assert!(rig.q.wait(&a, Duration::from_millis(30)).is_none());
    gate.release();
    assert!(rig.q.wait(&a, WAIT).is_some());
}

#[test]
fn only_the_last_twenty_finished_jobs_are_kept() {
    let rig = Rig::new(dist(100));
    let mut ids = vec![];
    for _ in 0..25 {
        ids.push(rig.run(adopt("node")).job_id);
    }
    let kept: Vec<String> = rig.q.list().into_iter().map(|s| s.job_id).collect();
    assert_eq!(kept.len(), KEEP_FINISHED);
    assert_eq!(kept, ids[5..].to_vec());
}

#[test]
fn list_shows_queued_running_and_finished_jobs() {
    let rig = Rig::new(dist(100));
    let gate = Gate::on(&rig.sink, "job-1");
    let a = rig.q.submit(install("1.2.3")).unwrap();
    let b = rig.q.submit(install("1.2")).unwrap();
    let listed = rig.q.list();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].job_id, a);
    assert_eq!(listed[1].state, JobState::Queued);
    gate.release();
    rig.q.wait(&b, WAIT).unwrap();
    assert!(rig.q.list().iter().all(|s| s.state.is_finished()));
}

// ---------------------------------------------------------------- cancellation

#[test]
fn cancelling_during_a_single_stream_download_leaves_nothing_behind() {
    let rig = Rig::with(dist(50_000), DownloadOptions::default(), Duration::ZERO);
    cancel_when(&rig, |e| {
        matches!(
            e,
            JobEvent::Progress {
                stage: ProgressStage::Download,
                ..
            }
        )
    });
    let s = rig.run(install("1.2.3"));
    assert_eq!(s.state, JobState::Cancelled, "{s:?}");
    assert_eq!(code_of(&s), ErrorCode::Cancelled);
    assert_eq!(s.result, None);
    rig.assert_nothing_left();
    let ev = rig.sink.job_events(&s.job_id);
    assert!(!stage_order(&ev).contains(&StageName::Extract));
    assert!(matches!(
        ev.last().unwrap(),
        JobEvent::State {
            state: JobState::Cancelled,
            error: Some(_),
            ..
        }
    ));
    // The queue is usable afterwards.
    rig.sink.set_hook(|_| {});
    let again = rig.run(install("1.2.3"));
    assert_eq!(again.state, JobState::Succeeded, "{again:?}");
}

#[test]
fn cancelling_during_a_parallel_download_leaves_nothing_behind() {
    let opts = DownloadOptions {
        connections: 4,
        min_parallel_size: 1000,
    };
    let rig = Rig::with(dist(400_000), opts, Duration::ZERO);
    cancel_when(&rig, |e| {
        matches!(
            e,
            JobEvent::Progress {
                stage: ProgressStage::Download,
                ..
            }
        )
    });
    let s = rig.run(install("1.2.3"));
    assert_eq!(s.state, JobState::Cancelled, "{s:?}");
    rig.assert_nothing_left();
}

#[test]
fn cancelling_during_extraction_leaves_no_partial_version() {
    let rig = Rig::with(dist(1000), DownloadOptions::default(), Duration::ZERO);
    cancel_when(&rig, |e| {
        matches!(
            e,
            JobEvent::Progress { stage: ProgressStage::Extract, done, .. } if *done >= 1
        )
    });
    let s = rig.run(install("1.2.3"));
    assert_eq!(s.state, JobState::Cancelled, "{s:?}");
    rig.assert_nothing_left();
    let ev = rig.sink.job_events(&s.job_id);
    assert!(stage_order(&ev).contains(&StageName::Extract));
    assert!(!stage_order(&ev).contains(&StageName::Finalize));
    assert_eq!(
        crate::config::get_default(&rig.home.path().join("config.toml"), crate::Tool::Node)
            .unwrap(),
        None,
        "no default is set by a cancelled install"
    );
}

#[test]
fn cancelling_during_extraction_removes_the_downloaded_archive() {
    // Bug E1: the verified zip used to stay in cache\ after a cancel that landed once the
    // download was done.
    let rig = Rig::with(dist(1000), DownloadOptions::default(), Duration::ZERO);
    cancel_when(&rig, |e| {
        matches!(
            e,
            JobEvent::Progress { stage: ProgressStage::Extract, done, .. } if *done >= 1
        )
    });
    let s = rig.run(install("1.2.3"));
    assert_eq!(s.state, JobState::Cancelled, "{s:?}");
    let cache = rig.home.path().join("cache");
    let zips: Vec<String> = std::fs::read_dir(&cache)
        .map(|rd| {
            rd.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".zip"))
                .collect()
        })
        .unwrap_or_default();
    assert!(zips.is_empty(), "archive left in cache: {zips:?}");
    rig.assert_nothing_left();
}

#[test]
fn cancelling_between_stages_is_noticed_too() {
    let rig = Rig::new(dist(100));
    cancel_when(&rig, |e| {
        matches!(
            e,
            JobEvent::Stage {
                stage: StageName::Signature,
                ..
            }
        )
    });
    let s = rig.run(install("1.2.3"));
    assert_eq!(s.state, JobState::Cancelled, "{s:?}");
    rig.assert_nothing_left();
}

// ---------------------------------------------------------------- failures and mapping

#[test]
fn install_failures_map_to_error_codes() {
    // no-match
    let rig = Rig::new(dist(100));
    let s = rig.run(install("99"));
    assert_eq!(s.state, JobState::Failed);
    assert_eq!(code_of(&s), ErrorCode::NoMatch);
    assert_eq!(
        rig.sink.events().last().unwrap(),
        &Event::Changed {
            toolchains: vec!["node".into()]
        }
    );

    // invalid-spec
    let s = rig.run(install("   "));
    assert_eq!(code_of(&s), ErrorCode::InvalidSpec);

    // network: nothing cached and nothing reachable
    let home = tempfile::tempdir().unwrap();
    let sink = Arc::new(RecordingSink::new());
    let q = JobQueue::new(
        test_env(home.path(), DEAD, DownloadOptions::default()),
        sink,
    );
    let id = q.submit(install("22")).unwrap();
    assert_eq!(code_of(&q.wait(&id, WAIT).unwrap()), ErrorCode::Network);

    // network: the archive is missing on the server
    let mut files = dist(100);
    files.retain(|(p, _)| !p.ends_with(".zip"));
    let rig = Rig::new(files);
    let s = rig.run(install("1.2.3"));
    assert_eq!(code_of(&s), ErrorCode::Network);
    rig.assert_nothing_left();

    // checksum: the archive differs from the signed sums
    let mut files = dist(100);
    for (p, body) in files.iter_mut() {
        if p.ends_with(".zip") {
            *body = b"not the archive".to_vec();
        }
    }
    let rig = Rig::new(files);
    let s = rig.run(install("1.2.3"));
    assert_eq!(code_of(&s), ErrorCode::Checksum, "{s:?}");
    rig.assert_nothing_left();

    // signature: the check fails
    let mut rig = Rig::new(dist(100));
    let mut env = rig.q.env().clone();
    env.verify = Arc::new(|_, _| Err(Error::Verification("bad signature".into())));
    rig.q = JobQueue::new(env, rig.sink.clone());
    let s = rig.run(install("1.2.3"));
    assert_eq!(code_of(&s), ErrorCode::Signature);
    rig.assert_nothing_left();

    // extract: a valid archive with the wrong layout
    let rig = Rig::new(dist_files(&[("elsewhere/node.exe", b"x")]));
    let s = rig.run(install("1.2.3"));
    assert_eq!(code_of(&s), ErrorCode::Extract, "{s:?}");
    rig.assert_nothing_left();
}

#[test]
fn a_panicking_action_fails_the_job_instead_of_killing_the_worker() {
    let mut rig = Rig::new(dist(100));
    let mut env = rig.q.env().clone();
    env.verify = Arc::new(|_, _| panic!("boom"));
    rig.q = JobQueue::new(env, rig.sink.clone());
    let s = rig.run(install("1.2.3"));
    assert_eq!(s.state, JobState::Failed);
    assert_eq!(code_of(&s), ErrorCode::Io);
    assert!(s.error.unwrap().message.contains("unexpectedly"));
    // The lane still works.
    assert_eq!(rig.run(adopt("node")).state, JobState::Failed);
}

#[test]
fn error_mapping_covers_every_core_error() {
    use std::io;
    let io_err = || io::Error::other("x");
    let cases: Vec<(Error, ErrorCode)> = vec![
        (
            Error::Io {
                path: "p".into(),
                source: io_err(),
            },
            ErrorCode::Io,
        ),
        (Error::NoDataDir, ErrorCode::Io),
        (
            Error::Config {
                path: "p".into(),
                message: "m".into(),
            },
            ErrorCode::Io,
        ),
        (Error::Detect("d".into()), ErrorCode::Io),
        (
            Error::Install("could not parse the Node.js release index: x".into()),
            ErrorCode::Network,
        ),
        (Error::Install("not a valid zip".into()), ErrorCode::Extract),
        (Error::Download("u: HTTP 500".into()), ErrorCode::Network),
        (
            Error::Verification("SHA-256 mismatch for a".into()),
            ErrorCode::Checksum,
        ),
        (
            Error::Verification("SHASUMS256.txt has no entry for a".into()),
            ErrorCode::Checksum,
        ),
        (
            Error::Verification("bad signature".into()),
            ErrorCode::Signature,
        ),
        (Error::Resolve("no match".into()), ErrorCode::NoMatch),
        (Error::Unimplemented("x"), ErrorCode::Unsupported),
        (Error::Cancelled, ErrorCode::Cancelled),
        (
            Error::InvalidVersion(r"..\x".into()),
            ErrorCode::InvalidSpec,
        ),
    ];
    for (e, code) in cases {
        let m = error_from_core(&e);
        assert_eq!(m.code, code, "{e}");
        assert!(!m.message.is_empty());
        // Wrapped in an OpError the mapping is the same.
        assert_eq!(error_from_op(&OpError::Core(e)).code, code);
    }
    assert!(error_from_core(&Error::Resolve("x".into())).hint.is_some());
    assert!(error_from_core(&Error::Download("x".into())).hint.is_some());
    assert!(error_from_core(&Error::NoDataDir).hint.is_some());
}

#[test]
fn error_mapping_covers_every_op_error() {
    let e = error_from_op(&OpError::NotInstalled {
        spec: "20".into(),
        have: vec!["22.1.0".into()],
    });
    assert_eq!(e.code, ErrorCode::NotInstalled);
    assert!(e.message.contains("Installed versions: v22.1.0"));
    assert_eq!(e.hint.as_deref(), Some("Run: rigg install node 20"));

    let e = error_from_op(&OpError::NotInstalled {
        spec: ">=20".into(),
        have: vec![],
    });
    assert_eq!(e.hint.as_deref(), Some("Run: rigg install node '>=20'"));

    let e = error_from_op(&OpError::NotInstalledHint {
        spec: "24".into(),
        hint: "rigg install node 24".into(),
    });
    assert_eq!(e.message, "node 24 is not installed");
    assert_eq!(e.hint.as_deref(), Some("Run: rigg install node 24"));

    let e = error_from_op(&OpError::IsDefault {
        version: "22.1.0".into(),
    });
    assert_eq!(e.code, ErrorCode::IsDefault);
    assert!(e.message.contains("v22.1.0"));
    assert!(e.hint.is_some());

    let e = error_from_op(&OpError::InvalidSpec("missing version spec".into()));
    assert_eq!(e.code, ErrorCode::InvalidSpec);
    let e = error_from_op(&OpError::IndexFetch("offline".into()));
    assert_eq!(e.code, ErrorCode::Network);
    assert!(e.message.starts_with("could not fetch the release index"));

    assert_eq!(error::busy("m".into()).code, ErrorCode::Busy);
    let e = error::from_adopt(&AdoptError::InvalidPath("no node.exe in C:\\x".into()));
    assert_eq!(e.code, ErrorCode::InvalidPath);
    assert_eq!(e.message, "no node.exe in C:\\x");
    assert!(e.hint.unwrap().contains("node.exe"));
    let e = error::from_adopt(&AdoptError::Io("not enough disk space".into()));
    assert_eq!(
        (e.code, e.message.as_str()),
        (ErrorCode::Io, "not enough disk space")
    );
    assert_eq!(
        error::from_adopt(&AdoptError::Cancelled).code,
        ErrorCode::Cancelled
    );
    // The move window is for everyone: no paths, addresses or error numbers for the two usual ones.
    let full = "C:\\nvm\\node.exe: There is not enough space on the disk. (os error 112)";
    let e = error::from_move(&MoveError::Adopt(AdoptError::Io(full.into())));
    assert_eq!(
        (e.code, e.message.as_str()),
        (ErrorCode::Io, "There is not enough free space on this disk")
    );
    assert!(e.hint.is_some());
    for offline in [
        MoveError::Op(OpError::IndexFetch("https://x: os error 11001".into())),
        MoveError::Core(Error::Download("https://x: os error 11001".into())),
    ] {
        let e = error::from_move(&offline);
        assert_eq!(
            (e.code, e.message.as_str()),
            (ErrorCode::Network, "Node.js could not be downloaded")
        );
        assert!(e.hint.is_some());
    }
    let e = error::from_move(&MoveError::Adopt(AdoptError::Io("x is a link".into())));
    assert_eq!(e.message, "x is a link");
    assert_eq!(
        error::unsupported_toolchain("go").code,
        ErrorCode::Unsupported
    );
    assert_eq!(error::internal("m".into()).code, ErrorCode::Io);
}

// ---------------------------------------------------------------- the other job kinds

#[test]
fn set_default_uninstall_and_pin_run_as_jobs() {
    let rig = Rig::new(dist(100));
    rig.run(install("1.2.3"));
    let home = rig.home.path();
    // A second version, faked on disk.
    let other = home.join("versions/node/1.2.2");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("node.exe"), b"x").unwrap();

    let s = rig.run(set_default("1.2.2"));
    assert_eq!(
        s.result,
        Some(JobResult::SetDefault {
            version: "1.2.2".into()
        })
    );
    let s = rig.run(set_default("7"));
    assert_eq!(code_of(&s), ErrorCode::NotInstalled);
    assert_eq!(
        s.error.unwrap().hint.as_deref(),
        Some("Run: rigg install node 7")
    );

    let s = rig.run(uninstall("1.2.2", None));
    assert_eq!(code_of(&s), ErrorCode::IsDefault);
    assert!(other.is_dir());
    let s = rig.run(uninstall("1.2.2", Some(true)));
    assert_eq!(
        s.result,
        Some(JobResult::Uninstall {
            version: "1.2.2".into(),
            cleared_default: true
        })
    );
    assert!(!other.exists());
    let s = rig.run(uninstall("1.2.3", Some(false)));
    assert_eq!(s.state, JobState::Succeeded);
    let s = rig.run(uninstall("1.2.3", None));
    assert_eq!(code_of(&s), ErrorCode::NotInstalled);

    let proj = tempfile::tempdir().unwrap();
    let pin = |spec: &str| JobRequest::PinProject {
        toolchain: "node".into(),
        dir: proj.path().to_string_lossy().into_owned(),
        spec: spec.into(),
    };
    let s = rig.run(pin(" 22 "));
    assert_eq!(
        s.result,
        Some(JobResult::PinProject {
            file: proj
                .path()
                .join(".node-version")
                .to_string_lossy()
                .into_owned(),
            spec: "22".into(),
            installed: false
        })
    );
    assert_eq!(code_of(&rig.run(pin(" "))), ErrorCode::InvalidSpec);
    let s = rig.run(JobRequest::PinProject {
        toolchain: "node".into(),
        dir: proj.path().join("gone").to_string_lossy().into_owned(),
        spec: "22".into(),
    });
    assert_eq!(code_of(&s), ErrorCode::Io);
}

#[test]
fn adopt_of_another_toolchain_and_other_actions_are_unsupported() {
    let rig = Rig::new(dist(100));
    for req in [
        adopt("python"),
        JobRequest::Install {
            toolchain: "python".into(),
            spec: "3.13".into(),
        },
        JobRequest::SetDefault {
            toolchain: "some-new-thing".into(),
            version: "1".into(),
        },
    ] {
        let s = rig.run(req);
        assert_eq!(code_of(&s), ErrorCode::Unsupported, "{s:?}");
    }
    assert_eq!(rig.srv.requests().len(), 0, "nothing touched the network");
}

#[test]
fn adopt_of_node_is_real_and_refuses_a_path_without_node() {
    let rig = Rig::new(dist(100));
    let s = rig.run(adopt("node"));
    assert_eq!(s.state, JobState::Failed);
    assert_eq!(code_of(&s), ErrorCode::InvalidPath);
    assert!(s.error.unwrap().message.starts_with("no node.exe in "));
    assert_eq!(rig.srv.requests().len(), 0, "adopt never uses the network");
}

// ---------------------------------------------------------------- adopt

const ADOPT_V: &str = "26.13.1";

fn write_file(p: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// A fake Node install whose `node.exe` holds `EXE-<version>`.
fn fake_node_dir(dir: &Path) {
    write_file(&dir.join("node.exe"), format!("EXE-{ADOPT_V}").as_bytes());
    write_file(&dir.join("lib").join("a.bin"), &[1u8; 3000]);
    write_file(&dir.join("lib").join("b.bin"), &[2u8; 4000]);
}

fn adopt_deps(free: Option<u64>) -> AdoptDeps {
    AdoptDeps::new(
        |exe| {
            let s = std::fs::read_to_string(exe).map_err(|e| e.to_string())?;
            s.strip_prefix("EXE-")
                .map(|v| format!("v{v}"))
                .ok_or_else(|| "not node".to_string())
        },
        move |_| free,
    )
}

struct AdoptRig {
    rig: Rig,
    _src_root: tempfile::TempDir,
    src: PathBuf,
}

impl AdoptRig {
    fn new() -> AdoptRig {
        Self::with(adopt_deps(None))
    }

    fn with(deps: AdoptDeps) -> AdoptRig {
        let mut rig = Rig::new(vec![]);
        let mut env = rig.q.env().clone();
        env.adopt_deps = deps;
        rig.q = JobQueue::with_progress_interval(env, rig.sink.clone(), Duration::ZERO);
        let src_root = tempfile::tempdir().unwrap();
        let src = src_root.path().join("nodejs");
        fake_node_dir(&src);
        AdoptRig {
            rig,
            _src_root: src_root,
            src,
        }
    }

    fn req(&self) -> JobRequest {
        adopt_at(&self.src)
    }

    fn to(&self) -> PathBuf {
        self.rig.home.path().join("versions/node").join(ADOPT_V)
    }
}

fn adopt_at(p: &Path) -> JobRequest {
    JobRequest::Adopt {
        toolchain: "node".into(),
        path: p.to_string_lossy().into_owned(),
    }
}

#[test]
fn an_adopt_job_copies_and_reports_verify_copy_finalize() {
    let a = AdoptRig::new();
    let s = a.rig.run(a.req());
    assert_eq!(s.state, JobState::Succeeded, "{s:?}");
    let Some(JobResult::Adopt {
        version,
        from,
        to,
        already_installed,
        set_as_default,
    }) = s.result
    else {
        panic!("no adopt result: {s:?}")
    };
    assert_eq!(version, ADOPT_V);
    assert!(from.to_lowercase().ends_with("nodejs"), "{from}");
    assert_eq!(PathBuf::from(&to), a.to());
    assert!(!already_installed);
    assert!(set_as_default);
    assert!(a.to().join("node.exe").is_file());
    assert_eq!(
        std::fs::read(a.to().join("lib/b.bin")).unwrap(),
        [2u8; 4000]
    );

    let ev = a.rig.sink.job_events(&s.job_id);
    assert_eq!(
        stage_order(&ev),
        vec![StageName::Verify, StageName::Copy, StageName::Finalize]
    );
    assert_eq!(
        states(&ev),
        vec![JobState::Queued, JobState::Running, JobState::Succeeded]
    );
    let copies: Vec<(u64, Option<u64>)> = ev
        .iter()
        .filter_map(|e| match e {
            JobEvent::Progress {
                stage: ProgressStage::Copy,
                done,
                total,
                ..
            } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    let total = format!("EXE-{ADOPT_V}").len() as u64 + 3000 + 4000;
    assert_eq!(copies.last(), Some(&(total, Some(total))), "{copies:?}");
    assert!(copies.len() >= 2, "{copies:?}");
    assert!(a.rig.sink.events().contains(&Event::Changed {
        toolchains: vec!["node".into()]
    }));
}

#[test]
fn adopting_the_same_install_again_is_a_no_op() {
    let a = AdoptRig::new();
    a.rig.run(a.req());
    let s = a.rig.run(a.req());
    assert_eq!(s.state, JobState::Succeeded, "{s:?}");
    let Some(JobResult::Adopt {
        already_installed,
        set_as_default,
        ..
    }) = s.result
    else {
        panic!("no adopt result")
    };
    assert!(already_installed);
    assert!(!set_as_default);
}

#[test]
fn adopt_refusals_become_job_errors() {
    let a = AdoptRig::new();
    let s = a.rig.run(adopt_at(&a.src.join("nope")));
    assert_eq!(code_of(&s), ErrorCode::InvalidPath);

    let tight = AdoptRig::with(adopt_deps(Some(10)));
    let s = tight.rig.run(tight.req());
    assert_eq!(s.state, JobState::Failed);
    assert_eq!(code_of(&s), ErrorCode::Io);
    assert!(
        s.error
            .unwrap()
            .message
            .starts_with("not enough disk space")
    );
    assert!(!tight.to().exists());
}

#[test]
fn a_second_adopt_of_the_same_source_is_busy_whatever_its_spelling() {
    let a = AdoptRig::new();
    let gate = Gate::on(&a.rig.sink, "job-1");
    let first = a.rig.q.submit(a.req()).unwrap();
    for same in [
        adopt_at(&a.src.join("node.exe")),
        adopt_at(&a.src.join("lib").join("..")),
    ] {
        let e = a.rig.q.submit(same).unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy, "{e:?}");
    }
    if cfg!(windows) {
        let shouted = PathBuf::from(a.src.to_string_lossy().to_uppercase());
        assert_eq!(
            a.rig.q.submit(adopt_at(&shouted)).unwrap_err().code,
            ErrorCode::Busy
        );
    }
    // Another folder is not the same adopt.
    let other = a.src.parent().unwrap().join("other");
    fake_node_dir(&other);
    let second = a.rig.q.submit(adopt_at(&other)).unwrap();
    gate.release();
    assert_eq!(
        a.rig.q.wait(&first, WAIT).unwrap().state,
        JobState::Succeeded
    );
    assert_eq!(
        a.rig.q.wait(&second, WAIT).unwrap().state,
        JobState::Succeeded
    );
    // Once finished, the same source may be submitted again.
    assert!(a.rig.q.submit(a.req()).is_ok());
}

#[test]
fn cancelling_an_adopt_mid_copy_leaves_no_trace() {
    let a = AdoptRig::new();
    cancel_when(&a.rig, |e| {
        matches!(
            e,
            JobEvent::Progress {
                stage: ProgressStage::Copy,
                done,
                ..
            } if *done > 0
        )
    });
    let s = a.rig.run(a.req());
    assert_eq!(s.state, JobState::Cancelled, "{s:?}");
    assert_eq!(code_of(&s), ErrorCode::Cancelled);
    assert!(!a.to().exists());
    let node_dir = a.rig.home.path().join("versions/node");
    let left: Vec<_> = std::fs::read_dir(&node_dir)
        .map(|rd| rd.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "temp dir left: {left:?}");
    assert!(
        a.src.join("node.exe").is_file(),
        "the original is untouched"
    );
}

#[test]
fn a_shim_problem_during_adopt_is_a_warn_log_not_a_failure() {
    let mut a = AdoptRig::new();
    let mut env = a.rig.q.env().clone();
    env.shim_source = Some(a.rig.home.path().join("no-such-shim.exe"));
    a.rig.q = JobQueue::with_progress_interval(env, a.rig.sink.clone(), Duration::ZERO);
    let s = a.rig.run(a.req());
    assert_eq!(s.state, JobState::Succeeded, "{s:?}");
    let ev = a.rig.sink.job_events(&s.job_id);
    assert!(ev.iter().any(|e| matches!(
        e,
        JobEvent::Log { level: LogLevel::Warn, message, .. } if message.starts_with("could not put rigg's files in place")
    )));
}

#[test]
fn resolve_spec_previews_from_the_cached_index() {
    let rig = Rig::new(dist(100));
    let p = rig.q.resolve_spec("node", "1");
    assert_eq!(p.version.as_deref(), Some("1.2.3"));
    assert_eq!(
        rig.srv.count("GET", "/index.json"),
        1,
        "empty cache: one fetch"
    );
    assert_eq!(
        rig.q.resolve_spec("node", "lts/*").version.as_deref(),
        Some("1.2.3")
    );
    assert_eq!(rig.srv.count("GET", "/index.json"), 1, "then the cache");
    assert!(rig.q.resolve_spec("node", "99").reason.is_some());
    let p = rig.q.resolve_spec("python", "3");
    assert_eq!(p.version, None);
    assert!(p.reason.unwrap().contains("python"));
}

#[test]
fn dropping_the_queue_stops_its_workers() {
    let rig = Rig::new(dist(100));
    rig.run(adopt("node"));
    let weak = Arc::downgrade(&rig.q.shared);
    let Rig { q, .. } = rig;
    drop(q);
    // The worker only holds a weak reference between jobs.
    for _ in 0..200 {
        if weak.upgrade().is_none() {
            return;
        }
        std::thread::yield_now();
    }
    assert!(weak.upgrade().is_none(), "the queue was leaked");
}

/// A real install through the queue (network). Run once by hand:
/// `cargo test -p rigg-core real_install_through_the_queue -- --ignored --nocapture`
#[test]
#[ignore]
fn real_install_through_the_queue() {
    let home = tempfile::tempdir().unwrap();
    let sink = Arc::new(RecordingSink::new());
    let q = JobQueue::new(Env::new(home.path().to_path_buf()), sink.clone());
    let id = q.submit(install("lts/*")).unwrap();
    let s = q.wait(&id, Duration::from_secs(600)).unwrap();
    println!("{s:#?}");
    assert_eq!(s.state, JobState::Succeeded, "{s:?}");
    let Some(JobResult::Install { path, .. }) = s.result else {
        panic!("no install result")
    };
    assert!(Path::new(&path).join("node.exe").is_file());
    let ev = sink.job_events(&id);
    assert!(stage_order(&ev).contains(&StageName::Download));
    assert!(ev.iter().any(|e| matches!(e, JobEvent::Progress { .. })));
}

// ---------------------------------------------------------------- npm globals (M2.6)

mod globals_jobs {
    use super::*;
    use crate::globals::{FnRunner, NpmRun, NpmRunError, NpmRunner};
    use std::sync::Mutex;

    struct GRig {
        home: tempfile::TempDir,
        sink: Arc<RecordingSink>,
        q: JobQueue,
    }

    fn write_pkg(vdir: &Path, name: &str, version: &str, bins: &str) {
        let d = vdir.join("node_modules").join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("package.json"),
            format!(r#"{{"name":"{name}","version":"{version}","bin":{bins}}}"#),
        )
        .unwrap();
    }

    impl GRig {
        fn new(runner: impl NpmRunner + 'static) -> GRig {
            let home = tempfile::tempdir().unwrap();
            let shim = home.path().join("src-shim.exe");
            std::fs::write(&shim, b"shim").unwrap();
            let mut env = test_env(home.path(), DEAD, DownloadOptions::default());
            env.shim_source = Some(shim);
            env.npm = Arc::new(runner);
            let sink = Arc::new(RecordingSink::new());
            let q = JobQueue::with_progress_interval(env, sink.clone(), Duration::ZERO);
            GRig { home, sink, q }
        }

        fn vdir(&self, v: &str) -> PathBuf {
            let d = self.home.path().join("versions/node").join(v);
            std::fs::create_dir_all(&d).unwrap();
            d
        }

        fn run(&self, req: JobRequest) -> (String, JobSummary) {
            let id = self.q.submit(req).unwrap();
            let s = self.q.wait(&id, WAIT).expect("settles");
            (id, s)
        }
    }

    fn g_install(v: &str, pkg: &str, spec: Option<&str>) -> JobRequest {
        JobRequest::GlobalInstall {
            toolchain: "node".into(),
            node_version: v.into(),
            package: pkg.into(),
            spec: spec.map(str::to_string),
        }
    }

    fn g_update(v: &str, pkg: &str) -> JobRequest {
        JobRequest::GlobalUpdate {
            toolchain: "node".into(),
            node_version: v.into(),
            package: pkg.into(),
        }
    }

    fn g_uninstall(v: &str, pkg: &str) -> JobRequest {
        JobRequest::GlobalUninstall {
            toolchain: "node".into(),
            node_version: v.into(),
            package: pkg.into(),
        }
    }

    fn ts_runner() -> impl NpmRunner {
        FnRunner(
            |vd: &Path, args: &[String], on_line: &mut dyn FnMut(&str), _: &CancelToken| {
                if args[0] == "uninstall" {
                    std::fs::remove_dir_all(vd.join("node_modules/typescript")).unwrap();
                } else {
                    write_pkg(vd, "typescript", "5.6.2", r#"{"tsc":"bin/tsc"}"#);
                }
                on_line("npm info one");
                on_line("npm info two");
                Ok(NpmRun {
                    code: Some(0),
                    ..NpmRun::default()
                })
            },
        )
    }

    #[test]
    fn requests_and_results_use_the_documented_json() {
        let r = g_install("22.1.0", "typescript", None);
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"kind":"global-install","toolchain":"node","nodeVersion":"22.1.0","package":"typescript","spec":null})
        );
        let back: JobRequest = serde_json::from_value(
            json!({"kind":"global-update","toolchain":"node","nodeVersion":"22.1.0","package":"x"}),
        )
        .unwrap();
        assert_eq!(back, g_update("22.1.0", "x"));
        assert_eq!(
            serde_json::to_value(JobResult::GlobalInstall {
                node_version: "22.1.0".into(),
                package: "typescript".into(),
                version: "5.6.2".into(),
                bins: vec!["tsc".into()]
            })
            .unwrap(),
            json!({"kind":"global-install","nodeVersion":"22.1.0","package":"typescript","version":"5.6.2","bins":["tsc"]})
        );
        assert_eq!(
            serde_json::to_value(JobResult::GlobalUninstall {
                node_version: "22.1.0".into(),
                package: "typescript".into(),
                removed_bins: vec!["tsc".into()]
            })
            .unwrap(),
            json!({"kind":"global-uninstall","nodeVersion":"22.1.0","package":"typescript","removedBins":["tsc"]})
        );
        assert_eq!(serde_json::to_value(StageName::Npm).unwrap(), json!("npm"));
        assert_eq!(r.toolchain(), "node");
    }

    #[test]
    fn install_update_uninstall_succeed_with_events_and_shims() {
        let rig = GRig::new(ts_runner());
        rig.vdir("22.1.0");
        let (id, s) = rig.run(g_install("22.1.0", "typescript", Some("5.6.2")));
        assert_eq!(s.state, JobState::Succeeded, "{s:?}");
        assert_eq!(
            s.result,
            Some(JobResult::GlobalInstall {
                node_version: "22.1.0".into(),
                package: "typescript".into(),
                version: "5.6.2".into(),
                bins: vec!["tsc".into()]
            })
        );
        let ev = rig.sink.job_events(&id);
        assert_eq!(stage_order(&ev), vec![StageName::Npm, StageName::Finalize]);
        let logs: Vec<&str> = ev
            .iter()
            .filter_map(|e| match e {
                JobEvent::Log {
                    level: LogLevel::Info,
                    message,
                    ..
                } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(logs, ["npm info one", "npm info two"]);
        assert!(!ev.iter().any(|e| matches!(e, JobEvent::Progress { .. })));
        assert!(rig.home.path().join("bin/tsc.exe").is_file());
        assert!(rig.sink.events().contains(&Event::Changed {
            toolchains: vec!["node".into()]
        }));

        let (_, s) = rig.run(g_update("22.1.0", "typescript"));
        assert!(
            matches!(s.result, Some(JobResult::GlobalUpdate { .. })),
            "{s:?}"
        );

        let (_, s) = rig.run(g_uninstall("22.1.0", "typescript"));
        assert_eq!(
            s.result,
            Some(JobResult::GlobalUninstall {
                node_version: "22.1.0".into(),
                package: "typescript".into(),
                removed_bins: vec!["tsc".into()]
            })
        );
        assert!(!rig.home.path().join("bin/tsc.exe").exists());
    }

    #[test]
    fn log_lines_are_throttled_like_progress() {
        let runner = FnRunner(
            |_: &Path, _: &[String], on_line: &mut dyn FnMut(&str), _: &CancelToken| {
                for i in 0..50 {
                    on_line(&format!("line {i}"));
                }
                Ok(NpmRun {
                    code: Some(1),
                    ..NpmRun::default()
                })
            },
        );
        let home = tempfile::tempdir().unwrap();
        let mut env = test_env(home.path(), DEAD, DownloadOptions::default());
        env.npm = Arc::new(runner);
        std::fs::create_dir_all(home.path().join("versions/node/22.1.0")).unwrap();
        let sink = Arc::new(RecordingSink::new());
        let q = JobQueue::with_progress_interval(env, sink.clone(), Duration::from_secs(3600));
        let id = q.submit(g_install("22.1.0", "typescript", None)).unwrap();
        q.wait(&id, WAIT).unwrap();
        let n = sink
            .job_events(&id)
            .iter()
            .filter(|e| matches!(e, JobEvent::Log { .. }))
            .count();
        assert_eq!(n, 1, "one line per interval");
    }

    #[test]
    fn errors_map_to_codes() {
        let rig = GRig::new(ts_runner());
        rig.vdir("22.1.0");
        let code = |req| rig.run(req).1.error.expect("an error").code;
        assert_eq!(
            code(g_install("20.0.0", "typescript", None)),
            ErrorCode::NotInstalled
        );
        assert_eq!(
            code(g_update("22.1.0", "typescript")),
            ErrorCode::NotInstalled
        );
        assert_eq!(
            code(g_uninstall("22.1.0", "typescript")),
            ErrorCode::NotInstalled
        );
        assert_eq!(
            code(g_install("22.1.0", "Bad Name", None)),
            ErrorCode::InvalidSpec
        );
        assert_eq!(
            code(g_install("22.1.0", "ok", Some("1 2"))),
            ErrorCode::InvalidSpec
        );
        let e = rig
            .run(g_install("20.0.0", "typescript", None))
            .1
            .error
            .unwrap();
        assert_eq!(e.message, "Node 20.0.0 is not installed by rigg");
        let s = rig.run(JobRequest::GlobalInstall {
            toolchain: "python".into(),
            node_version: "1".into(),
            package: "x".into(),
            spec: None,
        });
        assert_eq!(s.1.error.unwrap().code, ErrorCode::Unsupported);
    }

    #[test]
    fn npm_failures_map_to_codes_and_messages() {
        for (out, code, msg) in [
            (
                "npm error code E404\nnpm error 404 Not Found - GET x",
                ErrorCode::NoMatch,
                "404 Not Found - GET x",
            ),
            (
                "npm error code ENOTFOUND\nnpm error offline",
                ErrorCode::Network,
                "offline",
            ),
            ("npm error boom", ErrorCode::Io, "boom"),
        ] {
            let lines: Vec<String> = out.lines().map(str::to_string).collect();
            let runner = FnRunner(
                move |_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                    Ok(NpmRun {
                        code: Some(1),
                        stderr: lines.clone(),
                        ..NpmRun::default()
                    })
                },
            );
            let rig = GRig::new(runner);
            rig.vdir("22.1.0");
            let s = rig.run(g_install("22.1.0", "typescript", None));
            assert_eq!(s.1.state, JobState::Failed);
            let e = s.1.error.unwrap();
            assert_eq!((e.code, e.message.as_str(), e.hint), (code, msg, None));
        }
    }

    #[test]
    fn cancel_stops_a_running_npm_job() {
        let runner = FnRunner(
            |_: &Path, _: &[String], on_line: &mut dyn FnMut(&str), c: &CancelToken| {
                on_line("started");
                for _ in 0..200_000 {
                    if c.is_cancelled() {
                        return Err(NpmRunError::Cancelled);
                    }
                    std::thread::yield_now();
                }
                Ok(NpmRun {
                    code: Some(0),
                    ..NpmRun::default()
                })
            },
        );
        let rig = GRig::new(runner);
        rig.vdir("22.1.0");
        let q = rig.q.clone();
        rig.sink.set_hook(move |e| {
            if let Event::Job(JobEvent::Log { job_id, .. }) = e {
                q.cancel(job_id);
            }
        });
        let (_, s) = rig.run(g_install("22.1.0", "typescript", None));
        assert_eq!(s.state, JobState::Cancelled, "{s:?}");
        assert_eq!(s.error.unwrap().code, ErrorCode::Cancelled);
    }

    #[test]
    fn an_identical_global_request_is_busy_while_running() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let rx = Mutex::new(rx);
        let runner = FnRunner(
            move |_: &Path, _: &[String], _: &mut dyn FnMut(&str), _: &CancelToken| {
                let _ = rx.lock().unwrap().recv_timeout(Duration::from_secs(30));
                Ok(NpmRun {
                    code: Some(1),
                    ..NpmRun::default()
                })
            },
        );
        let rig = GRig::new(runner);
        rig.vdir("22.1.0");
        let id = rig
            .q
            .submit(g_install("22.1.0", "typescript", None))
            .unwrap();
        let e = rig
            .q
            .submit(g_install("22.1.0", "typescript", None))
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Busy);
        // A different package is fine.
        let id2 = rig.q.submit(g_install("22.1.0", "left-pad", None)).unwrap();
        tx.send(()).unwrap();
        tx.send(()).unwrap();
        rig.q.wait(&id, WAIT).unwrap();
        rig.q.wait(&id2, WAIT).unwrap();
    }

    #[test]
    fn uninstalling_a_node_version_drops_its_bin_shims() {
        let rig = GRig::new(ts_runner());
        rig.vdir("22.1.0");
        rig.run(g_install("22.1.0", "typescript", None));
        assert!(rig.home.path().join("bin/tsc.exe").is_file());
        let (_, s) = rig.run(uninstall("22.1.0", Some(true)));
        assert_eq!(s.state, JobState::Succeeded, "{s:?}");
        assert!(!rig.home.path().join("bin/tsc.exe").exists());
    }
}
