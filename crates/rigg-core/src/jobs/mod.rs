//! The job queue behind the app's actions (`docs/api/actions.md`).
//!
//! Every state-changing action is a job. Jobs of one toolchain run one at a time, in the order
//! they were submitted, on a worker thread owned by the queue (other toolchains have their own
//! lane). Progress and results are reported through an [`EventSink`], so the queue is testable
//! without Tauri; the app adapts the sink to `app.emit`.

mod error;
mod types;

#[cfg(test)]
mod tests;

pub use error::{
    from_adopt as error_from_adopt, from_core as error_from_core, from_global as error_from_global,
    from_op as error_from_op, unsupported_toolchain as error_unsupported_toolchain,
};
pub use types::*;

use crate::adopt::{self, AdoptProgress, AdoptStage};
use crate::globals::{self, GlobalAction, GlobalCtx, GlobalEvent, GlobalStage};
use crate::install::{CancelToken, Progress, Stage};
use crate::movein::{self, MoveEvent};
use crate::ops::{self, Env, OpError, SpecPreview};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime};

/// Finished jobs kept for `list`.
pub const KEEP_FINISHED: usize = 20;
/// Minimum spacing of `progress` events per job (10 per second).
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a point in time.
pub fn iso8601(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ---------------------------------------------------------------- throttle and emitter

/// Lets an event through at most once per `interval`, unless forced.
pub(crate) struct Throttle {
    interval: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub(crate) fn new(interval: Duration) -> Self {
        Throttle {
            interval,
            last: None,
        }
    }

    pub(crate) fn allow(&mut self, now: Instant, force: bool) -> bool {
        let ok = force
            || self
                .last
                .is_none_or(|l| now.saturating_duration_since(l) >= self.interval);
        if ok {
            self.last = Some(now);
        }
        ok
    }

    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
}

struct EmitState {
    stage: Option<StageName>,
    throttle: Throttle,
    /// Spacing of npm's log lines.
    log_throttle: Throttle,
}

/// Turns installer progress into the job's stage / progress / log events.
struct Emitter {
    job_id: JobId,
    sink: Arc<dyn EventSink>,
    state: Mutex<EmitState>,
}

impl Emitter {
    fn new(job_id: &str, sink: Arc<dyn EventSink>, interval: Duration) -> Self {
        Emitter {
            job_id: job_id.to_string(),
            sink,
            state: Mutex::new(EmitState {
                stage: None,
                throttle: Throttle::new(interval),
                log_throttle: Throttle::new(interval),
            }),
        }
    }

    fn emit(&self, e: JobEvent) {
        self.sink.emit(Event::Job(e));
    }

    /// Enter a stage (nothing when it is already the current one).
    fn stage(&self, stage: StageName) {
        {
            let mut st = lock(&self.state);
            if st.stage == Some(stage) {
                return;
            }
            st.stage = Some(stage);
            st.throttle.reset();
        }
        self.emit(JobEvent::Stage {
            job_id: self.job_id.clone(),
            stage,
        });
    }

    fn log(&self, level: LogLevel, message: &str) {
        self.emit(JobEvent::Log {
            job_id: self.job_id.clone(),
            level,
            message: message.to_string(),
        });
    }

    /// Turns the events of a global-package action into stage / log events.
    fn global_event(&self, e: GlobalEvent) {
        match e {
            GlobalEvent::Stage(GlobalStage::Npm) => self.stage(StageName::Npm),
            GlobalEvent::Stage(GlobalStage::Finalize) => self.stage(StageName::Finalize),
            GlobalEvent::Line(l) => {
                if lock(&self.state).log_throttle.allow(Instant::now(), false) {
                    self.log(LogLevel::Info, &l);
                }
            }
            GlobalEvent::Warn(w) => self.log(LogLevel::Warn, &w),
        }
    }

    /// Turns adopt's progress into stage / progress / log events.
    fn adopt_progress(&self, p: AdoptProgress) {
        match p {
            AdoptProgress::Stage(s) => self.stage(match s {
                AdoptStage::Verify => StageName::Verify,
                AdoptStage::Copy => StageName::Copy,
                AdoptStage::Finalize => StageName::Finalize,
            }),
            AdoptProgress::Copy { done, total } => {
                self.stage(StageName::Copy);
                let finished = total > 0 && done >= total;
                if lock(&self.state).throttle.allow(Instant::now(), finished) {
                    self.emit(JobEvent::Progress {
                        job_id: self.job_id.clone(),
                        stage: ProgressStage::Copy,
                        done,
                        total: (total > 0).then_some(total),
                    });
                }
            }
            AdoptProgress::Warn(m) => self.log(LogLevel::Warn, &m),
        }
    }

    /// Turns a move's events into step / stage / progress / log events.
    fn move_event(&self, e: MoveEvent) {
        match e {
            MoveEvent::Step {
                step,
                name,
                index,
                total,
                can_stop,
            } => {
                {
                    // Every step reports its stages anew.
                    let mut st = lock(&self.state);
                    st.stage = None;
                    st.throttle.reset();
                }
                self.emit(JobEvent::Step {
                    job_id: self.job_id.clone(),
                    step,
                    name,
                    index,
                    total,
                    can_stop,
                });
            }
            MoveEvent::Adopt(p) => self.adopt_progress(p),
            MoveEvent::Install(p) => self.progress(p),
            MoveEvent::Log(line) => {
                if lock(&self.state).log_throttle.allow(Instant::now(), false) {
                    self.log(LogLevel::Info, &line);
                }
            }
        }
    }

    fn progress(&self, p: Progress) {
        let (stage, pstage) = match p.stage {
            Stage::FetchingIndex => (StageName::Index, None),
            Stage::VerifyingSignature => (StageName::Signature, None),
            Stage::Downloading => (StageName::Download, Some(ProgressStage::Download)),
            Stage::VerifyingHash => (StageName::Verify, None),
            Stage::Extracting => (StageName::Extract, Some(ProgressStage::Extract)),
            Stage::Done => (StageName::Finalize, None),
        };
        self.stage(stage);
        let Some(pstage) = pstage else { return };
        let finished = p.total > 0 && p.downloaded >= p.total;
        if lock(&self.state).throttle.allow(Instant::now(), finished) {
            self.emit(JobEvent::Progress {
                job_id: self.job_id.clone(),
                stage: pstage,
                done: p.downloaded,
                total: (p.total > 0).then_some(p.total),
            });
        }
    }
}

// ---------------------------------------------------------------- execution

fn require_node(toolchain: &str) -> Result<(), JobError> {
    if toolchain == "node" {
        Ok(())
    } else {
        Err(error::unsupported_toolchain(toolchain))
    }
}

fn op_err(e: OpError) -> JobError {
    error::from_op(&e)
}

fn core_err(e: crate::Error) -> JobError {
    error::from_core(&e)
}

/// Run one request to completion.
fn execute(
    env: &Env,
    request: &JobRequest,
    cancel: &CancelToken,
    em: &Emitter,
) -> Result<JobResult, JobError> {
    require_node(request.toolchain())?;
    match request {
        JobRequest::Move { mode, scan, .. } => {
            let machine = env.machine.as_deref().ok_or_else(error::no_machine)?;
            let moved = movein::run(env, machine, *mode, scan, cancel, &|e| em.move_event(e))
                .map_err(|e| error::from_move(&e))?;
            Ok(JobResult::Move {
                mode: *mode,
                versions: moved.versions,
                tools: moved.tools,
                left: moved.left,
            })
        }
        JobRequest::Install { spec, .. } => {
            if spec.trim().is_empty() {
                return Err(op_err(OpError::InvalidSpec("missing version spec".into())));
            }
            let plan = ops::plan_install(env, spec, &mut || em.stage(StageName::Index), &mut |n| {
                em.log(LogLevel::Warn, n)
            })
            .map_err(op_err)?;
            cancel.check().map_err(core_err)?;
            let out = ops::install_planned(env, &plan, cancel, &mut |p| em.progress(p))
                .map_err(core_err)?;
            if out.already_installed {
                em.log(
                    LogLevel::Info,
                    &format!("node v{} is already installed", out.version),
                );
            }
            em.stage(StageName::Finalize);
            let set_as_default =
                ops::after_install(env, &out.version, &mut |w| em.log(LogLevel::Warn, &w))
                    .map_err(core_err)?;
            Ok(JobResult::Install {
                version: out.version,
                path: out.dir.to_string_lossy().into_owned(),
                already_installed: out.already_installed,
                set_as_default,
            })
        }
        JobRequest::Uninstall { version, force, .. } => {
            let u =
                ops::uninstall_node(&env.home, version, force.unwrap_or(false)).map_err(op_err)?;
            ops::after_uninstall(env, &mut |w| em.log(LogLevel::Warn, &w));
            Ok(JobResult::Uninstall {
                version: u.version,
                cleared_default: u.cleared_default,
            })
        }
        JobRequest::SetDefault { version, .. } => {
            let v = ops::set_default_node(&env.home, version).map_err(op_err)?;
            Ok(JobResult::SetDefault { version: v })
        }
        JobRequest::PinProject { dir, spec, .. } => {
            let p = ops::pin_project(&env.home, Path::new(dir), spec).map_err(op_err)?;
            Ok(JobResult::PinProject {
                file: p.file.to_string_lossy().into_owned(),
                spec: spec.trim().to_string(),
                installed: p.installed,
            })
        }
        JobRequest::Adopt { path, .. } => {
            let deps = env
                .adopt_deps
                .clone()
                .with_shim_source(env.shim_source.clone());
            let done = adopt::adopt(
                &env.home,
                Path::new(path),
                &deps,
                &|p| em.adopt_progress(p),
                cancel,
            )
            .map_err(|e| error::from_adopt(&e))?;
            if done.already_installed {
                em.log(
                    LogLevel::Info,
                    &format!("node v{} is already installed", done.version),
                );
            }
            Ok(JobResult::Adopt {
                version: done.version,
                from: done.from.to_string_lossy().into_owned(),
                to: done.to.to_string_lossy().into_owned(),
                already_installed: done.already_installed,
                set_as_default: done.set_as_default,
            })
        }
        JobRequest::GlobalInstall {
            node_version,
            package,
            spec,
            ..
        } => {
            let action = GlobalAction::Install {
                package: package.clone(),
                spec: spec.clone(),
            };
            let out = run_global(env, node_version, &action, cancel, em)?;
            Ok(JobResult::GlobalInstall {
                node_version: node_version.clone(),
                package: out.package,
                version: out.version.unwrap_or_default(),
                bins: out.bins,
            })
        }
        JobRequest::GlobalUpdate {
            node_version,
            package,
            ..
        } => {
            let action = GlobalAction::Update {
                package: package.clone(),
            };
            let out = run_global(env, node_version, &action, cancel, em)?;
            Ok(JobResult::GlobalUpdate {
                node_version: node_version.clone(),
                package: out.package,
                version: out.version.unwrap_or_default(),
                bins: out.bins,
            })
        }
        JobRequest::GlobalUninstall {
            node_version,
            package,
            ..
        } => {
            let action = GlobalAction::Uninstall {
                package: package.clone(),
            };
            let out = run_global(env, node_version, &action, cancel, em)?;
            Ok(JobResult::GlobalUninstall {
                node_version: node_version.clone(),
                package: out.package,
                removed_bins: out.removed_bins,
            })
        }
    }
}

fn run_global(
    env: &Env,
    node_version: &str,
    action: &GlobalAction,
    cancel: &CancelToken,
    em: &Emitter,
) -> Result<globals::GlobalOutcome, JobError> {
    let ctx = GlobalCtx {
        home: &env.home,
        shim_source: env.shim_source.as_deref(),
        runner: &*env.npm,
    };
    globals::run_global(&ctx, node_version, action, cancel, &mut |e| {
        em.global_event(e)
    })
    .map_err(|e| error::from_global(&e))
}

// ---------------------------------------------------------------- queue

struct Record {
    summary: JobSummary,
    cancel: CancelToken,
    /// Final events have been emitted (what [`JobQueue::wait`] waits for).
    settled: bool,
}

#[derive(Default)]
struct State {
    next: u64,
    jobs: Vec<Record>,
}

struct Shared {
    env: Env,
    sink: Arc<dyn EventSink>,
    interval: Duration,
    state: Mutex<State>,
    settled: Condvar,
    lanes: Mutex<HashMap<String, Sender<JobId>>>,
}

/// The job queue. Cheap to clone; clones share the queue. The worker threads end when the
/// last clone is dropped.
#[derive(Clone)]
pub struct JobQueue {
    shared: Arc<Shared>,
}

/// Toolchains with their own lane; anything else shares the `other` lane.
const KNOWN_LANES: [&str; 8] = [
    "node", "python", "java", "dotnet", "go", "rust", "bun", "deno",
];

fn lane_of(toolchain: &str) -> &'static str {
    KNOWN_LANES
        .iter()
        .find(|k| **k == toolchain)
        .copied()
        .unwrap_or("other")
}

fn norm_spec(spec: &str) -> String {
    crate::resolve::normalize_spec(spec)
        .unwrap_or_else(|| spec.trim().to_string())
        .to_ascii_lowercase()
}

/// Whether two requests ask for the same thing (specs compared normalized).
fn same_request(a: &JobRequest, b: &JobRequest) -> bool {
    match (a, b) {
        (
            JobRequest::Install {
                toolchain: ta,
                spec: sa,
            },
            JobRequest::Install {
                toolchain: tb,
                spec: sb,
            },
        ) => ta == tb && norm_spec(sa) == norm_spec(sb),
        (
            JobRequest::Adopt {
                toolchain: ta,
                path: pa,
            },
            JobRequest::Adopt {
                toolchain: tb,
                path: pb,
            },
        ) => ta == tb && adopt::source_key(Path::new(pa)) == adopt::source_key(Path::new(pb)),
        // One move at a time, whatever it was asked to do.
        (JobRequest::Move { toolchain: ta, .. }, JobRequest::Move { toolchain: tb, .. }) => {
            ta == tb
        }
        _ => a == b,
    }
}

fn busy_message(r: &JobRequest) -> String {
    match r {
        JobRequest::Install { toolchain, spec } => {
            format!("{toolchain} {} is already being installed", spec.trim())
        }
        JobRequest::Adopt { .. } => "That folder is already being adopted".to_string(),
        JobRequest::Move { .. } => "Moving is already under way".to_string(),
        _ => "The same action is already queued or running".to_string(),
    }
}

impl JobQueue {
    pub fn new(env: Env, sink: Arc<dyn EventSink>) -> JobQueue {
        Self::with_progress_interval(env, sink, PROGRESS_INTERVAL)
    }

    /// Like [`JobQueue::new`] with a different minimum spacing of `progress` events (tests).
    pub fn with_progress_interval(
        env: Env,
        sink: Arc<dyn EventSink>,
        interval: Duration,
    ) -> JobQueue {
        JobQueue {
            shared: Arc::new(Shared {
                env,
                sink,
                interval,
                state: Mutex::new(State::default()),
                settled: Condvar::new(),
                lanes: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn env(&self) -> &Env {
        &self.shared.env
    }

    /// Queue a request. Rejects with `busy` when an identical request is already queued or
    /// running (a duplicate install of the same spec, say).
    pub fn submit(&self, request: JobRequest) -> Result<JobId, JobError> {
        let sh = &self.shared;
        let id = {
            let mut st = lock(&sh.state);
            if st.jobs.iter().any(|r| {
                !r.summary.state.is_finished() && same_request(&r.summary.request, &request)
            }) {
                return Err(error::busy(busy_message(&request)));
            }
            st.next += 1;
            let id = format!("job-{}", st.next);
            st.jobs.push(Record {
                summary: JobSummary {
                    job_id: id.clone(),
                    request: request.clone(),
                    state: JobState::Queued,
                    started_at: None,
                    finished_at: None,
                    result: None,
                    error: None,
                },
                cancel: CancelToken::new(),
                settled: false,
            });
            id
        };
        self.state_event(&id, JobState::Queued, None, None);
        self.lane(lane_of(request.toolchain()))
            .send(id.clone())
            .map_err(|_| error::internal("the job queue has stopped".into()))?;
        Ok(id)
    }

    /// Cancel a job. A queued job is cancelled at once; a running one stops at its next check
    /// (the final state event follows). `false` when the job is finished or unknown.
    pub fn cancel(&self, job_id: &str) -> bool {
        let sh = &self.shared;
        let (was_queued, toolchain) = {
            let mut st = lock(&sh.state);
            let Some(rec) = st.jobs.iter_mut().find(|r| r.summary.job_id == job_id) else {
                return false;
            };
            match rec.summary.state {
                JobState::Queued => {
                    rec.summary.state = JobState::Cancelled;
                    rec.summary.finished_at = Some(iso8601(SystemTime::now()));
                    rec.summary.error = Some(error::from_core(&crate::Error::Cancelled));
                    rec.cancel.cancel();
                    (true, rec.summary.request.toolchain().to_string())
                }
                JobState::Running => {
                    rec.cancel.cancel();
                    (false, String::new())
                }
                _ => return false,
            }
        };
        if was_queued {
            self.finish_events(job_id, &toolchain);
        }
        true
    }

    /// Queued and running jobs and the last [`KEEP_FINISHED`] finished ones, oldest first.
    pub fn list(&self) -> Vec<JobSummary> {
        lock(&self.shared.state)
            .jobs
            .iter()
            .map(|r| r.summary.clone())
            .collect()
    }

    pub fn get(&self, job_id: &str) -> Option<JobSummary> {
        lock(&self.shared.state)
            .jobs
            .iter()
            .find(|r| r.summary.job_id == job_id)
            .map(|r| r.summary.clone())
    }

    /// Block until the job has finished and its final events were emitted. `None` on timeout
    /// or for an unknown job.
    pub fn wait(&self, job_id: &str, timeout: Duration) -> Option<JobSummary> {
        let sh = &self.shared;
        let deadline = Instant::now() + timeout;
        let mut st = lock(&sh.state);
        loop {
            let rec = st.jobs.iter().find(|r| r.summary.job_id == job_id)?;
            if rec.settled {
                return Some(rec.summary.clone());
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            st = sh
                .settled
                .wait_timeout(st, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// Preview of what installing `spec` would pick (cached index; see
    /// [`ops::preview_spec`]).
    pub fn resolve_spec(&self, toolchain: &str, spec: &str) -> SpecPreview {
        if toolchain != "node" {
            return SpecPreview {
                version: None,
                reason: Some(error::unsupported_toolchain(toolchain).message),
            };
        }
        ops::preview_spec(&self.shared.env, spec)
    }

    // ------------------------------------------------------------ internals

    fn lane(&self, name: &str) -> Sender<JobId> {
        let mut lanes = lock(&self.shared.lanes);
        if let Some(tx) = lanes.get(name) {
            return tx.clone();
        }
        let (tx, rx) = channel::<JobId>();
        let weak: Weak<Shared> = Arc::downgrade(&self.shared);
        std::thread::Builder::new()
            .name(format!("rigg-jobs-{name}"))
            .spawn(move || {
                while let Ok(id) = rx.recv() {
                    let Some(shared) = weak.upgrade() else { break };
                    JobQueue { shared }.run(&id);
                }
            })
            .expect("spawn job worker");
        lanes.insert(name.to_string(), tx.clone());
        tx
    }

    fn state_event(
        &self,
        id: &str,
        state: JobState,
        result: Option<JobResult>,
        error: Option<JobError>,
    ) {
        self.shared.sink.emit(Event::Job(JobEvent::State {
            job_id: id.to_string(),
            state,
            result,
            error,
        }));
    }

    /// Emit the final state event and `changed` for a finished job, then mark it settled.
    fn finish_events(&self, id: &str, toolchain: &str) {
        let sh = &self.shared;
        let (state, result, error) = {
            let st = lock(&sh.state);
            let Some(r) = st.jobs.iter().find(|r| r.summary.job_id == id) else {
                return;
            };
            (
                r.summary.state,
                r.summary.result.clone(),
                r.summary.error.clone(),
            )
        };
        self.state_event(id, state, result, error);
        sh.sink.emit(Event::Changed {
            toolchains: vec![toolchain.to_string()],
        });
        let mut st = lock(&sh.state);
        if let Some(r) = st.jobs.iter_mut().find(|r| r.summary.job_id == id) {
            r.settled = true;
        }
        // Keep the newest KEEP_FINISHED finished jobs.
        let finished: Vec<usize> = st
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.settled)
            .map(|(i, _)| i)
            .collect();
        if finished.len() > KEEP_FINISHED {
            let drop: Vec<usize> = finished[..finished.len() - KEEP_FINISHED].to_vec();
            let mut i = 0;
            st.jobs.retain(|_| {
                let keep = !drop.contains(&i);
                i += 1;
                keep
            });
        }
        drop(st);
        sh.settled.notify_all();
    }

    fn run(&self, id: &str) {
        let sh = &self.shared;
        let (request, cancel) = {
            let mut st = lock(&sh.state);
            let Some(rec) = st.jobs.iter_mut().find(|r| r.summary.job_id == id) else {
                return;
            };
            if rec.summary.state != JobState::Queued {
                return; // cancelled while queued
            }
            rec.summary.state = JobState::Running;
            rec.summary.started_at = Some(iso8601(SystemTime::now()));
            (rec.summary.request.clone(), rec.cancel.clone())
        };
        self.state_event(id, JobState::Running, None, None);

        let em = Emitter::new(id, sh.sink.clone(), sh.interval);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            execute(&sh.env, &request, &cancel, &em)
        }))
        .unwrap_or_else(|_| Err(error::internal("the action stopped unexpectedly".into())));

        {
            let mut st = lock(&sh.state);
            if let Some(rec) = st.jobs.iter_mut().find(|r| r.summary.job_id == id) {
                rec.summary.finished_at = Some(iso8601(SystemTime::now()));
                match outcome {
                    Ok(result) => {
                        rec.summary.state = JobState::Succeeded;
                        rec.summary.result = Some(result);
                    }
                    Err(e) => {
                        rec.summary.state = if e.code == ErrorCode::Cancelled {
                            JobState::Cancelled
                        } else {
                            JobState::Failed
                        };
                        rec.summary.error = Some(e);
                    }
                }
            }
        }
        self.finish_events(id, request.toolchain());
    }
}
