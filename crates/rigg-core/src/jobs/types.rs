//! Data types of the actions API (`docs/api/actions.md`): requests, summaries, events and the
//! [`EventSink`] the queue reports to.

use crate::movein::{Left, MoveMode, MoveStep};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

pub type JobId = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum JobRequest {
    Install {
        toolchain: String,
        spec: String,
    },
    Uninstall {
        toolchain: String,
        version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        force: Option<bool>,
    },
    SetDefault {
        toolchain: String,
        version: String,
    },
    PinProject {
        toolchain: String,
        dir: String,
        spec: String,
    },
    Adopt {
        toolchain: String,
        path: String,
    },
    GlobalInstall {
        toolchain: String,
        node_version: String,
        package: String,
        /// `None` installs the latest.
        spec: Option<String>,
    },
    GlobalUpdate {
        toolchain: String,
        node_version: String,
        package: String,
    },
    GlobalUninstall {
        toolchain: String,
        node_version: String,
        package: String,
    },
    /// Move the installs rigg did not make into rigg (`docs/api/move.md`).
    Move {
        toolchain: String,
        mode: MoveMode,
        /// The id of the scan the user saw.
        scan: String,
    },
}

impl JobRequest {
    pub fn toolchain(&self) -> &str {
        match self {
            JobRequest::Install { toolchain, .. }
            | JobRequest::Uninstall { toolchain, .. }
            | JobRequest::SetDefault { toolchain, .. }
            | JobRequest::PinProject { toolchain, .. }
            | JobRequest::Adopt { toolchain, .. }
            | JobRequest::GlobalInstall { toolchain, .. }
            | JobRequest::GlobalUpdate { toolchain, .. }
            | JobRequest::GlobalUninstall { toolchain, .. }
            | JobRequest::Move { toolchain, .. } => toolchain,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn is_finished(self) -> bool {
        matches!(
            self,
            JobState::Succeeded | JobState::Failed | JobState::Cancelled
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum JobResult {
    Install {
        version: String,
        path: String,
        already_installed: bool,
        set_as_default: bool,
    },
    Uninstall {
        version: String,
        cleared_default: bool,
    },
    SetDefault {
        version: String,
    },
    PinProject {
        file: String,
        spec: String,
        installed: bool,
    },
    Adopt {
        version: String,
        from: String,
        to: String,
        already_installed: bool,
        set_as_default: bool,
    },
    GlobalInstall {
        node_version: String,
        package: String,
        version: String,
        bins: Vec<String>,
    },
    GlobalUpdate {
        node_version: String,
        package: String,
        version: String,
        bins: Vec<String>,
    },
    GlobalUninstall {
        node_version: String,
        package: String,
        removed_bins: Vec<String>,
    },
    Move {
        mode: MoveMode,
        /// Now in rigg because of this job.
        versions: Vec<String>,
        tools: Vec<String>,
        /// Empty: done.
        left: Vec<Left>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    NotInstalled,
    IsDefault,
    NoMatch,
    Network,
    Signature,
    Checksum,
    Extract,
    Io,
    Cancelled,
    Unsupported,
    Busy,
    InvalidSpec,
    InvalidPath,
    /// What the user saw is not what is there now.
    StalePreview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobError {
    pub code: ErrorCode,
    /// A human sentence, root cause first.
    pub message: String,
    /// A valid command or action ("Run: rigg install node 22").
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSummary {
    pub job_id: JobId,
    pub request: JobRequest,
    pub state: JobState,
    /// ISO 8601 UTC.
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub result: Option<JobResult>,
    pub error: Option<JobError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StageName {
    Index,
    Signature,
    Download,
    Verify,
    Extract,
    Copy,
    Npm,
    Finalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProgressStage {
    Download,
    Extract,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warn,
}

/// The payload of the `rigg://job` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum JobEvent {
    /// A state change. Finished states also carry the job's `result` or `error`.
    State {
        job_id: JobId,
        state: JobState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<JobResult>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<JobError>,
    },
    Stage {
        job_id: JobId,
        stage: StageName,
    },
    /// `done`/`total` are bytes for `download` and `copy`, archive entries for `extract`.
    Progress {
        job_id: JobId,
        stage: ProgressStage,
        done: u64,
        total: Option<u64>,
    },
    Log {
        job_id: JobId,
        level: LogLevel,
        message: String,
    },
    /// Before each step of a `move`.
    Step {
        job_id: JobId,
        step: MoveStep,
        /// What the step works on.
        name: String,
        /// Counts from 1.
        index: usize,
        total: usize,
        can_stop: bool,
    },
}

impl JobEvent {
    pub fn job_id(&self) -> &str {
        match self {
            JobEvent::State { job_id, .. }
            | JobEvent::Stage { job_id, .. }
            | JobEvent::Progress { job_id, .. }
            | JobEvent::Log { job_id, .. }
            | JobEvent::Step { job_id, .. } => job_id,
        }
    }
}

/// Everything the queue reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `rigg://job`
    Job(JobEvent),
    /// `rigg://changed`: these toolchains changed on disk, rescan them.
    Changed { toolchains: Vec<String> },
}

/// Receives the queue's events. Called on the worker threads and never while the queue holds a
/// lock, so an implementation may call back into the queue.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: Event);
}

type Hook = dyn Fn(&Event) + Send + Sync;

/// An [`EventSink`] that records everything (tests), with an optional hook run on each event
/// before it is recorded.
#[derive(Default)]
pub struct RecordingSink {
    events: Mutex<Vec<Event>>,
    hook: Mutex<Option<Arc<Hook>>>,
}

impl RecordingSink {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run `hook` on every event (on the emitting thread, before the event is recorded).
    pub fn set_hook(&self, hook: impl Fn(&Event) + Send + Sync + 'static) {
        *self.hook.lock().unwrap_or_else(|p| p.into_inner()) = Some(Arc::new(hook));
    }

    pub fn events(&self) -> Vec<Event> {
        self.events
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// The `rigg://job` events of one job, in order.
    pub fn job_events(&self, job_id: &str) -> Vec<JobEvent> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Job(j) if j.job_id() == job_id => Some(j),
                _ => None,
            })
            .collect()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: Event) {
        let hook = self.hook.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if let Some(h) = hook {
            h(&event);
        }
        self.events
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(event);
    }
}
