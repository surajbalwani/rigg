use rigg_core::adopt::{self, AdoptDeps, AdoptPlan};
use rigg_core::doctor::DoctorReport;
use rigg_core::jobs::{self, Event, EventSink, JobError, JobQueue, JobRequest, JobSummary};
use rigg_core::ops::{Env, SpecPreview};
use rigg_core::setup::{self, SetupError, SetupErrorCode, SetupResult, SetupStatus};
use rigg_core::{Source, Tool, detect, paths, resolve, shims};
use serde::Serialize;
use std::sync::Arc;
use tauri::{Emitter, Manager, State};

#[derive(Serialize)]
struct NodeInfo {
    /// Version spec as written (e.g. "22", "20.11.1", "lts/*").
    spec: String,
    /// Structured origin of the spec.
    source: Source,
    /// Human readable origin, e.g. "from .nvmrc in C:\code\api".
    source_label: String,
}

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    data_dir: String,
    node: Option<NodeInfo>,
}

#[tauri::command]
fn app_info() -> Result<AppInfo, String> {
    let data_dir = paths::home().map_err(|e| e.to_string())?;
    let node = std::env::current_dir()
        .ok()
        .and_then(|cwd| resolve::resolve(Tool::Node, &cwd).ok().flatten())
        .map(|r| NodeInfo {
            source_label: r.source.describe(),
            spec: r.spec,
            source: r.source,
        });
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        data_dir: data_dir.to_string_lossy().into_owned(),
        node,
    })
}

#[tauri::command]
async fn scan_global_tools() -> Result<detect::GlobalToolsReport, String> {
    tauri::async_runtime::spawn_blocking(detect::scan_global_tools)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn scan_toolchains() -> Result<detect::ToolchainsReport, String> {
    tauri::async_runtime::spawn_blocking(detect::scan_toolchains)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_global_updates() -> Result<detect::UpdatesReport, String> {
    tauri::async_runtime::spawn_blocking(detect::check_global_updates)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Run blocking core work off the UI thread; a crashed worker becomes an `io` error.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, SetupError> + Send + 'static,
) -> Result<T, SetupError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| SetupError {
            code: SetupErrorCode::Io,
            message: e.to_string(),
            hint: None,
        })?
}

/// The payload of `rigg://changed` after a setup change (`docs/api/setup.md`).
fn setup_changed_payload() -> serde_json::Value {
    serde_json::json!({ "toolchains": ["node"] })
}

/// Setup state and the preview of what `apply_setup` would change. Read-only.
#[tauri::command]
async fn setup_status() -> Result<SetupStatus, SetupError> {
    blocking(setup::real_status).await
}

/// Install the shims and put them on the user PATH, if the registry PATH is still
/// `expected_user_path` (what the user was shown).
#[tauri::command]
async fn apply_setup(
    app: tauri::AppHandle,
    expected_user_path: String,
) -> Result<SetupResult, SetupError> {
    let result = blocking(move || setup::real_apply(&expected_user_path)).await?;
    let _ = app.emit("rigg://changed", setup_changed_payload());
    Ok(result)
}

/// Take the shims dir off the user PATH, if the registry PATH is still `expected_user_path`.
#[tauri::command]
async fn undo_setup(
    app: tauri::AppHandle,
    expected_user_path: String,
) -> Result<SetupResult, SetupError> {
    let result = blocking(move || setup::real_undo(&expected_user_path)).await?;
    let _ = app.emit("rigg://changed", setup_changed_payload());
    Ok(result)
}

#[tauri::command]
async fn run_doctor() -> Result<DoctorReport, String> {
    tauri::async_runtime::spawn_blocking(rigg_core::doctor::real_run)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// The app's one job queue (docs/api/actions.md). Its worker threads live inside the queue.
struct Jobs(JobQueue);

/// Adapts the queue's events to Tauri events: `rigg://job` and `rigg://changed`.
struct TauriSink(tauri::AppHandle);

impl EventSink for TauriSink {
    fn emit(&self, event: Event) {
        let _ = match event {
            Event::Job(e) => self.0.emit("rigg://job", e),
            Event::Changed { toolchains } => self.0.emit(
                "rigg://changed",
                serde_json::json!({ "toolchains": toolchains }),
            ),
        };
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartedJob {
    job_id: String,
}

#[derive(Serialize)]
struct CancelResult {
    cancelled: bool,
}

/// Queue a job and return at once; progress arrives as `rigg://job` events. A request that
/// duplicates one already queued or running is rejected with a `busy` `JobError`.
#[tauri::command]
fn start_job(jobs: State<'_, Jobs>, request: JobRequest) -> Result<StartedJob, JobError> {
    jobs.0.submit(request).map(|job_id| StartedJob { job_id })
}

#[tauri::command]
fn cancel_job(jobs: State<'_, Jobs>, job_id: String) -> CancelResult {
    CancelResult {
        cancelled: jobs.0.cancel(&job_id),
    }
}

#[tauri::command]
fn list_jobs(jobs: State<'_, Jobs>) -> Vec<JobSummary> {
    jobs.0.list()
}

/// Preview of what installing `spec` would pick (cached index; the network only when the
/// cache is empty, hence off the UI thread).
#[tauri::command]
async fn resolve_spec(
    jobs: State<'_, Jobs>,
    toolchain: String,
    spec: String,
) -> Result<SpecPreview, String> {
    let queue = jobs.0.clone();
    tauri::async_runtime::spawn_blocking(move || queue.resolve_spec(&toolchain, &spec))
        .await
        .map_err(|e| e.to_string())
}

/// What adopting `path` would do, as the `adopt_preview` command returns it. Read-only.
fn adopt_preview_with(
    home: &std::path::Path,
    toolchain: &str,
    path: &str,
    deps: &AdoptDeps,
) -> Result<AdoptPlan, JobError> {
    if toolchain != "node" {
        return Err(jobs::error_unsupported_toolchain(toolchain));
    }
    adopt::plan(home, std::path::Path::new(path), deps).map_err(|e| jobs::error_from_adopt(&e))
}

/// What adopting `path` would do (read-only). Scanning the folder and running `node --version`
/// take a moment, hence off the UI thread.
#[tauri::command]
async fn adopt_preview(toolchain: String, path: String) -> Result<AdoptPlan, JobError> {
    let home = paths::home().map_err(|e| jobs::error_from_core(&e))?;
    tauri::async_runtime::spawn_blocking(move || {
        adopt_preview_with(&home, &toolchain, &path, &AdoptDeps::real())
    })
    .await
    .map_err(|e| JobError {
        code: jobs::ErrorCode::Io,
        message: e.to_string(),
        hint: None,
    })?
}

/// The environment jobs run in: the real rigg home, and the shim binary next to the app.
fn job_env() -> Result<Env, String> {
    let mut env = Env::new(paths::home().map_err(|e| e.to_string())?);
    env.shim_source = shims::shim_source().ok().or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|d| d.join(shims::SHIM_SOURCE_NAME)))
    });
    Ok(env)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let sink = Arc::new(TauriSink(app.handle().clone()));
            app.manage(Jobs(JobQueue::new(job_env()?, sink)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            scan_global_tools,
            scan_toolchains,
            check_global_updates,
            start_job,
            cancel_job,
            list_jobs,
            resolve_spec,
            adopt_preview,
            setup_status,
            apply_setup,
            undo_setup,
            run_doctor
        ])
        .run(tauri::generate_context!())
        .expect("error while running rigg");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_results_use_the_contract_field_names() {
        let v = serde_json::to_value(StartedJob {
            job_id: "job-1".into(),
        })
        .unwrap();
        assert_eq!(v, serde_json::json!({ "jobId": "job-1" }));
        let v = serde_json::to_value(CancelResult { cancelled: true }).unwrap();
        assert_eq!(v, serde_json::json!({ "cancelled": true }));
        let v = serde_json::to_value(SpecPreview {
            version: Some("22.1.0".into()),
            reason: None,
        })
        .unwrap();
        assert_eq!(v, serde_json::json!({ "version": "22.1.0" }));
    }

    #[test]
    fn setup_events_and_errors_use_the_contract_shapes() {
        assert_eq!(
            setup_changed_payload(),
            serde_json::json!({ "toolchains": ["node"] })
        );
        let e = SetupError {
            code: SetupErrorCode::StalePreview,
            message: "m".into(),
            hint: None,
        };
        assert_eq!(
            serde_json::to_value(e).unwrap(),
            serde_json::json!({ "code": "stale-preview", "message": "m", "hint": null })
        );
    }

    fn fake_node(dir: &std::path::Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("node.exe"), b"EXE-26.13.1").unwrap();
        std::fs::write(dir.join("npm.cmd"), b"@echo off").unwrap();
    }

    fn fake_deps() -> AdoptDeps {
        AdoptDeps::new(
            |exe| {
                std::fs::read_to_string(exe)
                    .map(|s| format!("v{}", s.trim_start_matches("EXE-")))
                    .map_err(|e| e.to_string())
            },
            |_| None,
        )
    }

    #[test]
    fn adopt_preview_is_the_plan_in_camel_case() {
        let home = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        fake_node(src.path());
        let plan = adopt_preview_with(
            home.path(),
            "node",
            &src.path().to_string_lossy(),
            &fake_deps(),
        )
        .unwrap();
        let v = serde_json::to_value(plan).unwrap();
        assert_eq!(v["version"], "26.13.1");
        assert_eq!(v["files"], 2);
        assert_eq!(v["alreadyInstalled"], false);
        assert_eq!(v["willSetDefault"], true);
        assert_eq!(v["warnings"], serde_json::json!([]));
        assert!(v["to"].as_str().unwrap().ends_with("26.13.1"));
        assert!(!home.path().join("versions").exists(), "read-only");
    }

    #[test]
    fn adopt_preview_refusals_are_job_errors() {
        let home = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        let e = adopt_preview_with(
            home.path(),
            "node",
            &src.path().to_string_lossy(),
            &fake_deps(),
        )
        .unwrap_err();
        let v = serde_json::to_value(e).unwrap();
        assert_eq!(v["code"], "invalid-path");
        assert!(
            v["message"]
                .as_str()
                .unwrap()
                .starts_with("no node.exe in ")
        );
        assert!(v["hint"].is_string());

        let e = adopt_preview_with(home.path(), "python", "C:\\py", &fake_deps()).unwrap_err();
        assert_eq!(serde_json::to_value(e).unwrap()["code"], "unsupported");
    }

    #[test]
    fn job_env_points_at_the_shim_next_to_the_app() {
        let env = job_env().unwrap();
        let shim = env.shim_source.unwrap();
        assert_eq!(shim.file_name().unwrap(), shims::SHIM_SOURCE_NAME);
    }
}
