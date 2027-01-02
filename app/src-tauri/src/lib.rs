mod updates;

use rigg_core::adopt::{self, AdoptDeps, AdoptPlan};
use rigg_core::detect::toolchains::ToolchainId;
use rigg_core::doctor::DoctorReport;
use rigg_core::jobs::{self, Event, EventSink, JobError, JobQueue, JobRequest, JobSummary};
use rigg_core::movein::{self, MoveScan};
use rigg_core::ops::{Env, SpecPreview};
use rigg_core::projects::{self, ProjectFolders, ProjectsReport};
use rigg_core::sandbox::{
    self, AddDeps, Failures, Sandbox, SandboxError, SandboxKind, SandboxStatus,
};
use rigg_core::setup::{self, SetupError, SetupErrorCode, SetupResult, SetupStatus};
use rigg_core::{Source, Tool, detect, paths, resolve, shims};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;
use tauri::{Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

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

/// Run blocking core work off the UI thread, with errors as a plain sentence.
async fn plain<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn projects_scan() -> Result<ProjectsReport, String> {
    plain(|| {
        paths::home()
            .and_then(|home| projects::scan(&home))
            .map_err(|e| e.to_string())
    })
    .await
}

/// Opens the Windows folder picker and adds what was picked; `None` when cancelled.
#[tauri::command]
async fn projects_add_folder(
    window: tauri::WebviewWindow,
) -> Result<Option<ProjectFolders>, String> {
    plain(move || {
        let sandbox = sandbox::current().ok().map(Sandbox::root);
        let mut dialog = window.dialog().file().set_parent(&window);
        if let Some(root) = sandbox {
            dialog = dialog.set_directory(root.join("user"));
        }
        let Some(picked) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let folder = picked.into_path().map_err(|e| e.to_string())?;
        may_look_in(sandbox, &folder)?;
        paths::home()
            .and_then(|home| projects::add_folder(&home, &folder))
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .await
}

/// Developer mode only works on its own folder (`docs/api/sandbox.md`), and "Change version"
/// writes into a project.
fn may_look_in(sandbox: Option<&Path>, folder: &Path) -> Result<(), String> {
    let Some(root) = sandbox else { return Ok(()) };
    let real = |p: &Path| std::fs::canonicalize(p).map_err(|e| e.to_string());
    if real(folder)?.starts_with(real(root)?) {
        Ok(())
    } else {
        Err(format!(
            "Developer mode only looks in {}.",
            root.join("user").display()
        ))
    }
}

#[tauri::command]
async fn projects_remove_folder(path: String) -> Result<ProjectFolders, String> {
    plain(move || {
        paths::home()
            .and_then(|home| projects::remove_folder(&home, &path))
            .map_err(|e| e.to_string())
    })
    .await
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

fn move_scan_on(
    machine: &dyn movein::Machine,
    home: &std::path::Path,
) -> Result<MoveScan, SetupError> {
    movein::scan(machine, home).map_err(SetupError::from)
}

/// What could be moved into rigg (`docs/api/move.md`). Read-only.
#[tauri::command]
async fn move_scan() -> Result<MoveScan, SetupError> {
    blocking(|| {
        let home = paths::home().map_err(SetupError::from)?;
        move_scan_on(movein::this_machine().as_ref(), &home)
    })
    .await
}

/// Open the Windows page where the user can uninstall the install that still runs first.
#[tauri::command]
async fn open_apps_settings() -> Result<(), SetupError> {
    blocking(|| rigg_core::platform::open_apps_settings().map_err(SetupError::from)).await
}

/// Open a toolchain's official download page in the browser.
#[tauri::command]
async fn open_install_page(toolchain: ToolchainId) -> Result<(), SetupError> {
    blocking(move || rigg_core::install_pages::open(toolchain).map_err(SetupError::from)).await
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
    env.machine = Some(movein::this_machine());
    Ok(env)
}

// ------------------------------------------------------------- developer mode

/// Turn developer mode on when the real `<home>\config.toml` asks for it. An error is the
/// sentence to stop with: the app never carries on against the real PC instead.
fn developer_mode(real_home: &std::path::Path) -> Result<Option<&'static Sandbox>, String> {
    sandbox::start(real_home).map_err(|e| {
        format!(
            "rigg did not start: developer mode could not be set up. {e}\n\nCheck {}.",
            real_home.join("config.toml").display()
        )
    })
}

/// Where the window keeps its browser storage: `None` is the usual folder. In developer mode
/// it must be named, because the usual one follows `USERPROFILE` into the sandbox, which
/// Reset deletes.
fn webview_data_dir(sandbox: Option<&Sandbox>) -> Option<std::path::PathBuf> {
    sandbox.map(Sandbox::webview_dir)
}

/// Stop Tauri from making the configured windows itself, and hand them back to be built
/// with another data folder. (A `dataDirectory` in the config cannot be an absolute path.)
fn defer_windows(config: &mut tauri::Config) -> Vec<tauri::utils::config::WindowConfig> {
    let mut held = Vec::new();
    for window in config.app.windows.iter_mut().filter(|w| w.create) {
        held.push(window.clone());
        window.create = false;
    }
    held
}

/// Say why the app does not start. A release build has no console, hence the window.
fn stop(reason: &str) {
    eprintln!("{reason}");
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        }
        const MB_ICONERROR: u32 = 0x10;
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (text, caption) = (wide(reason), wide("rigg"));
        // SAFETY: both strings are NUL-terminated and outlive the call; no owner window.
        unsafe { MessageBoxW(0, text.as_ptr(), caption.as_ptr(), MB_ICONERROR) };
    }
}

/// The sandbox a changing command may work on: developer mode is on and no job is waiting or
/// running.
fn sandbox_gate<'a>(
    sandbox: Result<&'a Sandbox, SandboxError>,
    jobs: &[JobSummary],
) -> Result<&'a Sandbox, SandboxError> {
    let sandbox = sandbox?;
    if jobs.iter().any(|j| !j.state.is_finished()) {
        return Err(SandboxError::busy());
    }
    Ok(sandbox)
}

/// Run one change to the sandbox off the UI thread, then tell the UI to look again.
async fn change_sandbox(
    app: tauri::AppHandle,
    jobs: &JobQueue,
    change: impl FnOnce(&'static Sandbox) -> Result<SandboxStatus, SandboxError> + Send + 'static,
) -> Result<SandboxStatus, SandboxError> {
    let sandbox = sandbox::current();
    sandbox_gate(sandbox.clone(), &jobs.list())?;
    let sandbox = sandbox?;
    let status = tauri::async_runtime::spawn_blocking(move || change(sandbox))
        .await
        .map_err(SandboxError::io)??;
    let _ = app.emit("rigg://changed", setup_changed_payload());
    Ok(status)
}

#[tauri::command]
async fn sandbox_status() -> Result<SandboxStatus, SandboxError> {
    tauri::async_runtime::spawn_blocking(sandbox::status)
        .await
        .map_err(SandboxError::io)?
}

#[tauri::command]
async fn sandbox_add(
    app: tauri::AppHandle,
    jobs: State<'_, Jobs>,
    kind: SandboxKind,
    version: String,
    globals: bool,
) -> Result<SandboxStatus, SandboxError> {
    change_sandbox(app, &jobs.0, move |s| {
        s.add(kind, &version, globals, &AddDeps::real())
    })
    .await
}

#[tauri::command]
async fn sandbox_fail(
    app: tauri::AppHandle,
    jobs: State<'_, Jobs>,
    failures: Failures,
) -> Result<SandboxStatus, SandboxError> {
    change_sandbox(app, &jobs.0, move |s| s.set_failures(failures)).await
}

#[tauri::command]
async fn sandbox_reset(
    app: tauri::AppHandle,
    jobs: State<'_, Jobs>,
) -> Result<SandboxStatus, SandboxError> {
    change_sandbox(app, &jobs.0, Sandbox::reset).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Before anything starts a thread: developer mode replaces the process environment.
    let sandbox = match paths::home()
        .map_err(|e| format!("rigg did not start: {e}"))
        .and_then(|home| developer_mode(&home))
    {
        Ok(sandbox) => sandbox,
        Err(reason) => {
            stop(&reason);
            std::process::exit(1);
        }
    };
    let mut context = tauri::generate_context!();
    let data_dir = webview_data_dir(sandbox);
    let held = match data_dir {
        Some(_) => defer_windows(context.config_mut()),
        None => Vec::new(),
    };
    let updating = updates::enabled(
        cfg!(debug_assertions),
        sandbox.is_some(),
        updates::pubkey(context.config()),
    );

    let mut builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    // Without a key the updater plugin is left out, so nothing can be sent.
    if updating {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    builder
        .setup(move |app| {
            let sink = Arc::new(TauriSink(app.handle().clone()));
            let jobs = JobQueue::new(job_env()?, sink);
            let queue = jobs.clone();
            updates::setup(
                app.handle(),
                updating,
                paths::home()?.join("config.toml"),
                Box::new(move || queue.list().iter().any(|j| !j.state.is_finished())),
            );
            app.manage(Jobs(jobs));
            if let Some(dir) = data_dir {
                for window in &held {
                    tauri::WebviewWindowBuilder::from_config(app.handle(), window)?
                        .data_directory(dir.clone())
                        .build()?;
                }
            }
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
            move_scan,
            open_apps_settings,
            open_install_page,
            run_doctor,
            sandbox_status,
            sandbox_add,
            sandbox_fail,
            sandbox_reset,
            projects_scan,
            projects_add_folder,
            projects_remove_folder,
            updates::update_status,
            updates::update_check,
            updates::update_download,
            updates::update_restart,
            updates::update_set_auto,
            updates::open_release_notes
        ])
        .run(context)
        .expect("error while running rigg");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn developer_mode_only_looks_in_its_own_folder() {
        let t = tempfile::tempdir().unwrap();
        let (root, outside) = (t.path().join("sandbox"), t.path().join("code"));
        let inside = root.join("user").join("code");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        assert!(may_look_in(Some(&root), &inside).is_ok());
        assert!(may_look_in(Some(&root), &outside).is_err());
        assert!(
            may_look_in(
                Some(&root),
                &root.join("user").join("..").join("..").join("code")
            )
            .is_err()
        );
        assert!(may_look_in(Some(&root), &root.join("gone")).is_err());
        assert!(may_look_in(None, &outside).is_ok());
    }

    #[test]
    fn jobs_get_a_machine_so_they_can_move_installs() {
        // Only builds the environment: nothing is read from or changed on the machine.
        assert!(job_env().unwrap().machine.is_some());
    }

    #[test]
    fn move_scan_reads_a_machine_and_reports_errors_in_the_setup_shape() {
        // The pretend machine of a temporary sandbox, never this PC.
        let t = tempfile::tempdir().unwrap();
        let sb = Sandbox::open(t.path().join("dev")).unwrap();
        let home = sb.root().join("home");
        let scan = move_scan_on(&sb.machine(), &home).unwrap();
        assert!(scan.groups.is_empty());
        std::fs::write(sb.root().join("machine.json"), "damaged").unwrap();
        let e = move_scan_on(&sb.machine(), &home).unwrap_err();
        assert_eq!(e.code, SetupErrorCode::Io);
    }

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

    // ---------------------------------------------------- developer mode

    fn config(home: &std::path::Path, text: &str) {
        std::fs::write(home.join("config.toml"), text).unwrap();
    }

    #[test]
    fn developer_mode_off_starts_normally() {
        // Never `enabled = true` with a sandbox that can be opened: it would activate this
        // test process.
        let home = tempfile::tempdir().unwrap();
        assert!(developer_mode(home.path()).unwrap().is_none());
        config(home.path(), "[developer]\nenabled = false\n");
        assert!(developer_mode(home.path()).unwrap().is_none());
        assert!(!home.path().join("dev").exists());
    }

    #[test]
    fn developer_mode_that_cannot_start_says_why() {
        let home = tempfile::tempdir().unwrap();
        config(home.path(), "[developer]\nenabled = \"yes\"\n");
        let reason = developer_mode(home.path()).unwrap_err();
        assert!(reason.contains("developer.enabled"), "{reason}");
        config(home.path(), "[developer]\nenabled = true\n");
        std::fs::write(home.path().join("dev"), "in the way").unwrap();
        let reason = developer_mode(home.path()).unwrap_err();
        assert!(reason.contains("dev"), "{reason}");
        assert!(reason.starts_with("rigg did not start"), "{reason}");
    }

    #[cfg(windows)]
    #[test]
    fn the_window_has_its_own_storage_only_in_developer_mode() {
        assert_eq!(webview_data_dir(None), None);
        let sandbox = Sandbox::new(std::path::PathBuf::from(r"C:\rigg\dev"));
        let dir = webview_data_dir(Some(&sandbox)).unwrap();
        assert_eq!(
            dir,
            std::path::PathBuf::from(r"C:\rigg\dev").join("webview")
        );
        assert!(dir.is_absolute() && !dir.starts_with(sandbox.root()));
    }

    #[test]
    fn the_configured_window_is_held_back_to_be_built_with_that_folder() {
        let mut conf: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let normal = conf.app.windows.clone();
        assert_eq!(normal.len(), 1);
        assert!(normal[0].create && normal[0].data_directory.is_none());
        let held = defer_windows(&mut conf);
        assert_eq!(held, normal, "the same window");
        assert!(conf.app.windows.iter().all(|w| !w.create));
        assert!(defer_windows(&mut conf).is_empty());
    }

    fn summary(state: jobs::JobState) -> JobSummary {
        JobSummary {
            job_id: "job-1".into(),
            request: JobRequest::Install {
                toolchain: "node".into(),
                spec: "24".into(),
            },
            state,
            started_at: None,
            finished_at: None,
            result: None,
            error: None,
        }
    }

    #[test]
    fn sandbox_commands_are_refused_when_off_or_busy() {
        use jobs::JobState::{Cancelled, Failed, Queued, Running, Succeeded};
        let off = sandbox_gate(Err(SandboxError::not_active()), &[summary(Running)]);
        assert_eq!(off.unwrap_err().code, sandbox::ErrorCode::NotActive);
        let sb = Sandbox::new(std::path::PathBuf::from(r"C:\rigg\dev"));
        for state in [Queued, Running] {
            let e = sandbox_gate(Ok(&sb), &[summary(Succeeded), summary(state)]).unwrap_err();
            assert_eq!(e.code, sandbox::ErrorCode::Busy);
        }
        let done = [summary(Succeeded), summary(Failed), summary(Cancelled)];
        assert!(sandbox_gate(Ok(&sb), &done).is_ok());
    }

    #[test]
    fn sandbox_values_use_the_contract_names() {
        let v = serde_json::to_value(sandbox::SandboxStatus::default()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "active": false, "root": null, "installs": [],
                "failures": { "copy": false, "permission": false, "offline": false }
            })
        );
        let v = serde_json::to_value(SandboxError::not_active()).unwrap();
        assert_eq!(v["code"], "not-active");
        assert!(v["message"].is_string() && v["hint"].is_string());
        let install = sandbox::SandboxInstall {
            kind: SandboxKind::NvmWindows,
            version: "1.0.0".into(),
            dir: "d".into(),
            globals: vec![],
        };
        assert_eq!(
            serde_json::to_value(install).unwrap()["kind"],
            "nvm-windows"
        );
        let kind: SandboxKind = serde_json::from_str("\"node-installer\"").unwrap();
        assert_eq!(kind, SandboxKind::NodeInstaller);
        assert!(serde_json::from_str::<sandbox::Failures>("{\"copy\": true}").is_err());
    }

    #[test]
    fn job_env_points_at_the_shim_next_to_the_app() {
        let env = job_env().unwrap();
        let shim = env.shim_source.unwrap();
        assert_eq!(shim.file_name().unwrap(), shims::SHIM_SOURCE_NAME);
    }
}
