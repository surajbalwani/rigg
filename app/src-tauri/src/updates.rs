//! Updating the app (`docs/api/updates.md`): the states, and when each change happens.
//!
//! Nothing here touches the network: a [`Source`] does, and the tests use a pretend one.

use rigg_core::config;
use semver::Version;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum UpdateState {
    Off,
    Idle {
        checked: bool,
    },
    Checking,
    Available {
        version: String,
    },
    Downloading {
        version: String,
        percent: Option<u8>,
    },
    Ready {
        version: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct UpdateStatus {
    pub current: String,
    pub auto: bool,
    pub state: UpdateState,
}

/// Where new versions come from. Every call blocks.
pub trait Source: Send + Sync {
    /// The version of the newest release, if there is one to take.
    fn check(&self) -> Result<Option<String>, String>;
    /// Fetch what the last [`Source::check`] found, and verify its signature.
    fn download(&self, progress: &mut dyn FnMut(Option<u8>)) -> Result<(), String>;
    /// Run the downloaded installer. On Windows the app exits and this does not return.
    fn install(&self) -> Result<(), String>;
}

type Busy = Box<dyn Fn() -> bool + Send + Sync>;
type Sink = Box<dyn Fn(&UpdateStatus) + Send + Sync>;

/// Updates are off in debug builds, in developer mode, and without a public key.
pub fn enabled(debug: bool, developer: bool, pubkey: Option<&str>) -> bool {
    !debug && !developer && pubkey.is_some_and(|key| !key.trim().is_empty())
}

/// `plugins.updater.pubkey` of `tauri.conf.json`.
pub fn pubkey(config: &tauri::Config) -> Option<&str> {
    config.plugins.0.get("updater")?.get("pubkey")?.as_str()
}

/// Call `tick` 10 seconds from now and every 24 hours, until `wait` says to stop.
pub fn schedule(mut wait: impl FnMut(Duration) -> bool, mut tick: impl FnMut()) {
    let mut next = Duration::from_secs(10);
    while wait(next) {
        tick();
        next = Duration::from_secs(24 * 60 * 60);
    }
}

const RELEASE_PAGE: &str = "https://github.com/surajbalwani/rigg/releases/tag/v";

/// `[updates] auto`: on unless it says otherwise. A file that cannot be read or understood
/// turns it off, because it may be the one that said `false`.
fn read_auto(path: &Path) -> bool {
    let Ok(table) = config::read_table(path) else {
        return false;
    };
    match table.get("updates") {
        None => true,
        Some(toml::Value::Table(updates)) => {
            matches!(updates.get("auto"), None | Some(toml::Value::Boolean(true)))
        }
        Some(_) => false,
    }
}

fn write_auto(path: &Path, auto: bool) -> Result<(), String> {
    let mut table = config::read_table(path).map_err(|e| e.to_string())?;
    table
        .entry("updates")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .ok_or_else(|| format!("`updates` in {} is not a table.", path.display()))?
        .insert("auto".into(), auto.into());
    config::write_table(path, &table).map_err(|e| e.to_string())
}

struct Inner {
    state: UpdateState,
    auto: bool,
    /// The user is waiting for the work under way, so its failure is shown.
    asked: bool,
    /// The newer version the last check found.
    found: Option<Version>,
}

pub struct Updates {
    current: String,
    config: PathBuf,
    source: Box<dyn Source>,
    busy: Busy,
    sink: Sink,
    inner: Mutex<Inner>,
}

impl Updates {
    /// `enabled`: see [`enabled`]. When false the source is never used.
    pub fn new(
        current: &str,
        config: PathBuf,
        enabled: bool,
        source: Box<dyn Source>,
        busy: Busy,
        sink: Sink,
    ) -> Self {
        let inner = Inner {
            state: if enabled {
                UpdateState::Idle { checked: false }
            } else {
                UpdateState::Off
            },
            auto: read_auto(&config),
            asked: false,
            found: None,
        };
        Updates {
            current: current.into(),
            config,
            source,
            busy,
            sink,
            inner: Mutex::new(inner),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn status_of(&self, inner: &Inner) -> UpdateStatus {
        UpdateStatus {
            current: self.current.clone(),
            auto: inner.auto,
            state: inner.state.clone(),
        }
    }

    /// Change the state, and tell the UI when that made a difference. The event is sent
    /// under the lock, so events arrive in the order of the changes.
    fn change<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.lock();
        let before = self.status_of(&inner);
        let result = f(&mut inner);
        let after = self.status_of(&inner);
        if after != before {
            (self.sink)(&after);
        }
        result
    }

    pub fn status(&self) -> UpdateStatus {
        self.status_of(&self.lock())
    }

    /// Begin a check. `true`: the caller now has to call [`Updates::run`].
    pub fn start_check(&self, asked: bool) -> bool {
        use UpdateState as S;
        self.change(|inner| match inner.state {
            S::Off | S::Ready { .. } => false,
            S::Checking | S::Downloading { .. } => {
                inner.asked |= asked;
                false
            }
            S::Idle { .. } | S::Available { .. } | S::Failed { .. } => {
                inner.asked = asked;
                inner.state = S::Checking;
                true
            }
        })
    }

    /// The timer's check: only while updates download by themselves.
    pub fn start_auto(&self) -> bool {
        self.lock().auto && self.start_check(false)
    }

    /// Begin downloading what was found. `true`: the caller now has to call [`Updates::run`].
    pub fn start_download(&self, asked: bool) -> bool {
        use UpdateState as S;
        self.change(|inner| match (&inner.state, &inner.found) {
            (S::Checking | S::Downloading { .. }, _) => {
                inner.asked |= asked;
                false
            }
            (S::Available { .. } | S::Failed { .. }, Some(version)) => {
                let version = version.to_string();
                inner.asked = asked;
                inner.state = S::Downloading {
                    version,
                    percent: None,
                };
                true
            }
            _ => false,
        })
    }

    /// Do the work that was started. Blocks until it is over.
    pub fn run(&self) {
        let state = self.lock().state.clone();
        match state {
            UpdateState::Checking => {
                // Only a download this check started: one the user asks for in the meantime
                // has its own caller.
                if self.run_check() {
                    self.run_download();
                }
            }
            UpdateState::Downloading { .. } => self.run_download(),
            _ => {}
        }
    }

    /// `true`: what it found is to be downloaded now.
    fn run_check(&self) -> bool {
        let newer = self.source.check().and_then(|found| {
            let Some(found) = found else { return Ok(None) };
            let unusable = || format!("The update has no usable version: {found}");
            let version = Version::parse(&found).map_err(|_| unusable())?;
            let current = Version::parse(&self.current).map_err(|_| unusable())?;
            Ok((version > current).then_some(version))
        });
        self.change(|inner| {
            inner.found = None;
            inner.state = match newer {
                Err(message) => failure(inner.asked, message),
                Ok(None) => UpdateState::Idle { checked: true },
                Ok(Some(version)) => {
                    let text = version.to_string();
                    inner.found = Some(version);
                    if inner.auto {
                        UpdateState::Downloading {
                            version: text,
                            percent: None,
                        }
                    } else {
                        UpdateState::Available { version: text }
                    }
                }
            };
            matches!(inner.state, UpdateState::Downloading { .. })
        })
    }

    fn run_download(&self) {
        let result = self.source.download(&mut |now| {
            self.change(|inner| {
                if let UpdateState::Downloading { percent, .. } = &mut inner.state {
                    *percent = now;
                }
            })
        });
        self.change(|inner| {
            inner.state = match (result, &inner.found) {
                (Ok(()), Some(version)) => UpdateState::Ready {
                    version: version.to_string(),
                },
                (result, _) => {
                    if !inner.asked {
                        inner.found = None;
                    }
                    failure(inner.asked, result.err().unwrap_or_default())
                }
            };
        });
    }

    /// Save the switch. `true`: a download started, and the caller has to call
    /// [`Updates::run`].
    pub fn set_auto(&self, auto: bool) -> Result<bool, String> {
        write_auto(&self.config, auto)?;
        self.change(|inner| inner.auto = auto);
        Ok(auto && self.start_download(false))
    }

    /// Install the downloaded version. On success the app closes and this does not return.
    pub fn restart(&self) -> Result<(), String> {
        if !matches!(self.lock().state, UpdateState::Ready { .. }) {
            return Err("No update is ready.".into());
        }
        if (self.busy)() {
            return Err("rigg is still working. Restart when it has finished.".into());
        }
        self.source
            .install()
            .map_err(|e| format!("The update didn't start: {e}"))
    }

    /// The release page of the version that was found.
    pub fn release_notes_url(&self) -> Result<String, String> {
        match &self.lock().found {
            Some(version) => Ok(format!("{RELEASE_PAGE}{version}")),
            None => Err("There is no new version to show.".into()),
        }
    }
}

/// A failure nobody asked about is not shown.
fn failure(asked: bool, message: String) -> UpdateState {
    if asked {
        UpdateState::Failed { message }
    } else {
        UpdateState::Idle { checked: false }
    }
}

// ------------------------------------------------------------- the app's side

/// The real source: `tauri-plugin-updater`, called from Rust only.
struct Releases {
    app: AppHandle,
    found: Mutex<Option<tauri_plugin_updater::Update>>,
    downloaded: Mutex<Option<Vec<u8>>>,
}

fn held<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Source for Releases {
    fn check(&self) -> Result<Option<String>, String> {
        let found = tauri::async_runtime::block_on(async {
            self.app
                .updater_builder()
                .timeout(Duration::from_secs(30))
                .build()?
                .check()
                .await
        })
        .map_err(|e| format!("Couldn't look for updates: {e}"))?;
        let version = found.as_ref().map(|u| u.version.clone());
        *held(&self.downloaded) = None;
        *held(&self.found) = found;
        Ok(version)
    }

    fn download(&self, progress: &mut dyn FnMut(Option<u8>)) -> Result<(), String> {
        let mut update = held(&self.found)
            .clone()
            .ok_or("There is nothing to download.")?;
        // The check's 30 seconds are far too short for the installer.
        update.timeout = Some(Duration::from_secs(30 * 60));
        let mut received = 0u64;
        let bytes = tauri::async_runtime::block_on(update.download(
            |chunk, total| {
                received += chunk as u64;
                let percent = total
                    .filter(|t| *t > 0)
                    .map(|t| (received.saturating_mul(100) / t).min(100) as u8);
                progress(percent);
            },
            || {},
        ))
        .map_err(|e| format!("The download didn't finish: {e}"))?;
        *held(&self.downloaded) = Some(bytes);
        Ok(())
    }

    fn install(&self) -> Result<(), String> {
        let update = held(&self.found).clone();
        let bytes = held(&self.downloaded);
        match (update, bytes.as_ref()) {
            (Some(update), Some(bytes)) => update.install(bytes).map_err(|e| e.to_string()),
            _ => Err("nothing was downloaded".into()),
        }
    }
}

/// Make the app's [`Updates`] and, when they are on, start the timer.
pub fn setup(app: &AppHandle, on: bool, config: PathBuf, busy: Busy) {
    let events = app.clone();
    let updates = Arc::new(Updates::new(
        env!("CARGO_PKG_VERSION"),
        config,
        on,
        Box::new(Releases {
            app: app.clone(),
            found: Mutex::new(None),
            downloaded: Mutex::new(None),
        }),
        busy,
        Box::new(move |status| {
            let _ = events.emit("rigg://update", status);
        }),
    ));
    app.manage(updates.clone());
    if on {
        std::thread::spawn(move || {
            schedule(
                |delay| {
                    std::thread::sleep(delay);
                    true
                },
                || {
                    if updates.start_auto() {
                        updates.run();
                    }
                },
            );
        });
    }
}

/// Do started work off the UI thread.
fn run_behind(updates: &Arc<Updates>) {
    let updates = updates.clone();
    tauri::async_runtime::spawn_blocking(move || updates.run());
}

#[tauri::command]
pub fn update_status(updates: State<'_, Arc<Updates>>) -> UpdateStatus {
    updates.status()
}

#[tauri::command]
pub fn update_check(updates: State<'_, Arc<Updates>>) -> UpdateStatus {
    if updates.start_check(true) {
        run_behind(&updates);
    }
    updates.status()
}

#[tauri::command]
pub fn update_download(updates: State<'_, Arc<Updates>>) -> UpdateStatus {
    if updates.start_download(true) {
        run_behind(&updates);
    }
    updates.status()
}

#[tauri::command]
pub async fn update_restart(updates: State<'_, Arc<Updates>>) -> Result<(), String> {
    let updates = updates.inner().clone();
    tauri::async_runtime::spawn_blocking(move || updates.restart())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn update_set_auto(
    updates: State<'_, Arc<Updates>>,
    auto: bool,
) -> Result<UpdateStatus, String> {
    if updates.set_auto(auto)? {
        run_behind(&updates);
    }
    Ok(updates.status())
}

/// Open the release page of the new version. The address is fixed here; the UI passes nothing.
#[tauri::command]
pub async fn open_release_notes(updates: State<'_, Arc<Updates>>) -> Result<(), String> {
    let url = updates.release_notes_url()?;
    // `open_web_page` only takes fixed text. One short string per click is kept.
    rigg_core::platform::open_web_page(url.leak()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use UpdateState as S;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    /// A pretend release server: what each call answers, and the calls made.
    #[derive(Default)]
    struct Fake {
        check: Mutex<Option<Result<Option<String>, String>>>,
        download_error: Mutex<Option<String>>,
        install_error: Mutex<Option<String>>,
        progress: Vec<Option<u8>>,
        calls: Mutex<Vec<&'static str>>,
        /// When set, `download` waits here until the test lets it go.
        gate: Mutex<Option<mpsc::Receiver<()>>>,
        entered: Mutex<Option<mpsc::Sender<()>>>,
    }

    impl Fake {
        fn answers(&self, result: Result<Option<&str>, &str>) {
            *self.check.lock().unwrap() = Some(
                result
                    .map(|v| v.map(str::to_string))
                    .map_err(str::to_string),
            );
        }
        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Source for Arc<Fake> {
        fn check(&self) -> Result<Option<String>, String> {
            self.calls.lock().unwrap().push("check");
            self.check.lock().unwrap().clone().unwrap_or(Ok(None))
        }
        fn download(&self, progress: &mut dyn FnMut(Option<u8>)) -> Result<(), String> {
            self.calls.lock().unwrap().push("download");
            if let Some(entered) = self.entered.lock().unwrap().take() {
                entered.send(()).unwrap();
            }
            if let Some(gate) = self.gate.lock().unwrap().take() {
                gate.recv().unwrap();
            }
            for p in &self.progress {
                progress(*p);
            }
            self.download_error
                .lock()
                .unwrap()
                .clone()
                .map_or(Ok(()), Err)
        }
        fn install(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("install");
            self.install_error
                .lock()
                .unwrap()
                .clone()
                .map_or(Ok(()), Err)
        }
    }

    struct Rig {
        updates: Arc<Updates>,
        fake: Arc<Fake>,
        events: Arc<Mutex<Vec<UpdateStatus>>>,
        busy: Arc<AtomicBool>,
        dir: tempfile::TempDir,
    }

    impl Rig {
        fn config(&self) -> PathBuf {
            self.dir.path().join("config.toml")
        }
        fn state(&self) -> UpdateState {
            self.updates.status().state
        }
        fn states(&self) -> Vec<UpdateState> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .map(|s| s.state.clone())
                .collect()
        }
        fn check(&self, asked: bool) {
            if self.updates.start_check(asked) {
                self.updates.run();
            }
        }
        fn download(&self) {
            if self.updates.start_download(true) {
                self.updates.run();
            }
        }
    }

    fn rig_with(config: Option<&str>, on: bool, fake: Fake) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        if let Some(text) = config {
            std::fs::write(&path, text).unwrap();
        }
        let fake = Arc::new(fake);
        let events = Arc::new(Mutex::new(Vec::new()));
        let busy = Arc::new(AtomicBool::new(false));
        let (seen, is_busy) = (events.clone(), busy.clone());
        let updates = Arc::new(Updates::new(
            "0.1.0",
            path,
            on,
            Box::new(fake.clone()),
            Box::new(move || is_busy.load(Ordering::SeqCst)),
            Box::new(move |s| seen.lock().unwrap().push(s.clone())),
        ));
        Rig {
            updates,
            fake,
            events,
            busy,
            dir,
        }
    }

    fn rig() -> Rig {
        rig_with(None, true, Fake::default())
    }

    const MANUAL: Option<&str> = Some("[updates]\nauto = false\n");

    fn downloading(percent: Option<u8>) -> UpdateState {
        S::Downloading {
            version: "0.2.0".into(),
            percent,
        }
    }
    fn available() -> UpdateState {
        S::Available {
            version: "0.2.0".into(),
        }
    }
    fn ready() -> UpdateState {
        S::Ready {
            version: "0.2.0".into(),
        }
    }
    fn failed(message: &str) -> UpdateState {
        S::Failed {
            message: message.into(),
        }
    }

    #[test]
    fn updates_are_on_only_in_a_release_with_a_key_outside_developer_mode() {
        assert!(enabled(false, false, Some("key")));
        assert!(!enabled(true, false, Some("key")), "debug build");
        assert!(!enabled(false, true, Some("key")), "developer mode");
        assert!(!enabled(false, false, None), "no key");
        assert!(!enabled(false, false, Some("")), "empty key");
        assert!(!enabled(false, false, Some("  ")), "blank key");
    }

    #[test]
    fn the_public_key_and_the_plugin_settings_come_from_tauri_conf() {
        let mut conf: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let settings = conf.plugins.0["updater"].clone();
        let plugin: tauri_plugin_updater::Config = serde_json::from_value(settings.clone())
            .expect("the plugin would stop the app at startup");
        assert_eq!(plugin.endpoints.len(), 1);
        let mut changed = settings;
        changed["pubkey"] = "made-up".into();
        conf.plugins.0.insert("updater".into(), changed);
        assert_eq!(pubkey(&conf), Some("made-up"));
        conf.plugins.0.clear();
        assert_eq!(pubkey(&conf), None);
    }

    #[test]
    fn when_off_nothing_is_ever_asked_of_the_source() {
        let r = rig_with(None, false, Fake::default());
        r.fake.answers(Ok(Some("9.0.0")));
        assert_eq!(r.state(), S::Off);
        assert!(!r.updates.start_check(true));
        assert!(!r.updates.start_auto());
        assert!(!r.updates.start_download(true));
        r.updates.run();
        assert!(!r.updates.set_auto(true).unwrap());
        assert!(r.updates.restart().is_err());
        assert!(r.updates.release_notes_url().is_err());
        assert_eq!(r.state(), S::Off);
        assert!(r.fake.calls().is_empty());
    }

    #[test]
    fn it_starts_idle_and_automatic() {
        let status = rig().updates.status();
        assert_eq!(status.current, "0.1.0");
        assert!(status.auto);
        assert_eq!(status.state, S::Idle { checked: false });
    }

    #[test]
    fn nothing_newer_is_idle_and_checked_with_an_event_per_change() {
        let r = rig();
        r.check(true);
        assert_eq!(r.states(), [S::Checking, S::Idle { checked: true }]);
        assert_eq!(r.fake.calls(), ["check"]);
    }

    #[test]
    fn an_older_or_equal_version_is_ignored() {
        for version in ["0.1.0", "0.0.9", "0.1.0-rc.1"] {
            let r = rig();
            r.fake.answers(Ok(Some(version)));
            r.check(true);
            assert_eq!(r.state(), S::Idle { checked: true }, "{version}");
            assert_eq!(r.fake.calls(), ["check"]);
        }
    }

    #[test]
    fn a_version_that_is_not_one_fails() {
        let r = rig();
        r.fake.answers(Ok(Some("../evil")));
        r.check(true);
        assert!(matches!(r.state(), S::Failed { message } if message.contains("../evil")));
        assert!(r.updates.release_notes_url().is_err());
        assert_eq!(r.fake.calls(), ["check"]);
    }

    #[test]
    fn with_auto_on_what_is_found_is_downloaded() {
        let r = rig_with(
            None,
            true,
            Fake {
                progress: vec![None, Some(10), Some(10), Some(100)],
                ..Fake::default()
            },
        );
        r.fake.answers(Ok(Some("0.2.0")));
        assert!(r.updates.start_auto());
        r.updates.run();
        assert_eq!(
            r.states(),
            [
                S::Checking,
                downloading(None),
                downloading(Some(10)),
                downloading(Some(100)),
                ready()
            ],
            "an event per change, none twice"
        );
        assert_eq!(r.fake.calls(), ["check", "download"]);
    }

    #[test]
    fn with_auto_off_only_the_user_checks_and_downloads() {
        let r = rig_with(MANUAL, true, Fake::default());
        r.fake.answers(Ok(Some("0.2.0")));
        assert!(!r.updates.status().auto);
        assert!(!r.updates.start_auto());
        assert!(r.fake.calls().is_empty());
        r.check(true);
        assert_eq!(r.state(), available());
        assert_eq!(r.fake.calls(), ["check"]);
        r.download();
        assert_eq!(r.state(), ready());
        assert_eq!(r.fake.calls(), ["check", "download"]);
    }

    #[test]
    fn download_does_nothing_without_something_found() {
        let r = rig();
        assert!(!r.updates.start_download(true));
        assert!(r.fake.calls().is_empty());
        assert!(r.states().is_empty());
    }

    #[test]
    fn an_automatic_check_that_fails_is_silent() {
        let r = rig();
        r.fake.answers(Err("no internet"));
        r.check(false);
        assert_eq!(r.state(), S::Idle { checked: false });
    }

    #[test]
    fn a_check_the_user_asked_for_says_why_it_failed() {
        let r = rig();
        r.fake.answers(Err("no internet"));
        r.check(true);
        assert_eq!(r.state(), failed("no internet"));
        r.fake.answers(Ok(None));
        r.check(true);
        assert_eq!(r.state(), S::Idle { checked: true }, "try again");
    }

    #[test]
    fn a_download_that_fails_is_silent_when_automatic_and_shown_when_asked() {
        let broken = || Fake {
            download_error: Mutex::new(Some("cut off".into())),
            ..Fake::default()
        };
        let r = rig_with(None, true, broken());
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(false);
        assert_eq!(r.state(), S::Idle { checked: false });
        assert!(r.updates.release_notes_url().is_err(), "forgotten");

        let r = rig_with(None, true, broken());
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(true);
        assert_eq!(r.state(), failed("cut off"));

        let r = rig_with(MANUAL, true, broken());
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(true);
        r.download();
        assert_eq!(r.state(), failed("cut off"));
        *r.fake.download_error.lock().unwrap() = None;
        r.download();
        assert_eq!(r.state(), ready(), "try again");
    }

    #[test]
    fn checking_while_downloading_changes_nothing_and_shows_a_failure_to_who_asked() {
        let (release, gate) = mpsc::channel();
        let (entered, started) = mpsc::channel();
        let r = rig_with(
            None,
            true,
            Fake {
                gate: Mutex::new(Some(gate)),
                entered: Mutex::new(Some(entered)),
                download_error: Mutex::new(Some("cut off".into())),
                ..Fake::default()
            },
        );
        r.fake.answers(Ok(Some("0.2.0")));
        assert!(r.updates.start_check(false));
        let worker = {
            let updates = r.updates.clone();
            std::thread::spawn(move || updates.run())
        };
        started.recv().unwrap();
        assert!(!r.updates.start_check(true), "no second check");
        assert!(!r.updates.start_auto());
        assert!(!r.updates.start_download(true));
        assert_eq!(r.state(), downloading(None));
        release.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(r.fake.calls(), ["check", "download"]);
        assert_eq!(r.state(), failed("cut off"), "the user is now waiting");
    }

    #[test]
    fn a_ready_update_is_not_checked_for_again() {
        let r = rig();
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(false);
        assert!(!r.updates.start_check(true));
        assert!(!r.updates.start_auto());
        assert!(!r.updates.start_download(true));
        assert_eq!(r.state(), ready());
    }

    #[test]
    fn restart_installs_only_a_ready_update_and_never_during_a_job() {
        let r = rig();
        assert!(r.updates.restart().is_err(), "nothing ready");
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(true);
        r.busy.store(true, Ordering::SeqCst);
        let reason = r.updates.restart().unwrap_err();
        assert!(reason.contains("Restart when it has finished"), "{reason}");
        assert_eq!(r.state(), ready());
        assert_eq!(r.fake.calls(), ["check", "download"], "not installed");
        r.busy.store(false, Ordering::SeqCst);
        r.updates.restart().unwrap();
        assert_eq!(r.fake.calls(), ["check", "download", "install"]);
    }

    #[test]
    fn an_installer_that_does_not_start_is_the_reason_restart_gives() {
        let r = rig_with(
            None,
            true,
            Fake {
                install_error: Mutex::new(Some("blocked".into())),
                ..Fake::default()
            },
        );
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(true);
        assert!(r.updates.restart().unwrap_err().contains("blocked"));
        assert_eq!(r.state(), ready());
    }

    #[test]
    fn release_notes_are_a_fixed_address_with_the_found_version() {
        let r = rig();
        assert!(r.updates.release_notes_url().is_err());
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(true);
        assert_eq!(
            r.updates.release_notes_url().unwrap(),
            "https://github.com/surajbalwani/rigg/releases/tag/v0.2.0"
        );
    }

    fn config_text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn set_auto_is_saved_keeping_the_rest_and_sends_one_event() {
        let r = rig_with(
            Some("[defaults]\nnode = \"22\"\n\n[updates]\nother = 1\n"),
            true,
            Fake::default(),
        );
        assert!(!r.updates.set_auto(false).unwrap());
        assert!(!r.updates.status().auto);
        let table = rigg_core::config::read_table(&r.config()).unwrap();
        assert_eq!(table["updates"]["auto"].as_bool(), Some(false));
        assert_eq!(table["updates"]["other"].as_integer(), Some(1));
        assert_eq!(table["defaults"]["node"].as_str(), Some("22"));
        assert_eq!(r.events.lock().unwrap().len(), 1);
        r.updates.set_auto(false).unwrap();
        assert_eq!(r.events.lock().unwrap().len(), 1, "nothing changed");
    }

    #[test]
    fn turning_auto_on_downloads_what_was_already_found() {
        let r = rig_with(MANUAL, true, Fake::default());
        r.fake.answers(Ok(Some("0.2.0")));
        r.check(true);
        assert!(r.updates.set_auto(true).unwrap());
        r.updates.run();
        assert_eq!(r.state(), ready());
    }

    #[test]
    fn a_damaged_config_is_not_automatic_and_is_never_overwritten() {
        for text in ["= not toml", "updates = 5\n", "[updates]\nauto = \"no\"\n"] {
            let r = rig_with(Some(text), true, Fake::default());
            assert!(!r.updates.status().auto, "{text}");
            assert!(!r.updates.start_auto(), "{text}");
            r.check(true);
            assert_eq!(r.state(), S::Idle { checked: true }, "{text}");
        }
        for text in ["= not toml", "updates = 5\n"] {
            let r = rig_with(Some(text), true, Fake::default());
            let reason = r.updates.set_auto(true).unwrap_err();
            assert!(reason.contains("config.toml"), "{reason}");
            assert_eq!(config_text(&r.config()), text);
            assert!(!r.updates.status().auto);
        }
    }

    #[test]
    fn the_schedule_is_ten_seconds_then_every_day() {
        let (mut waits, mut ticks) = (Vec::new(), 0);
        schedule(
            |d| {
                waits.push(d.as_secs());
                waits.len() < 4
            },
            || ticks += 1,
        );
        assert_eq!(waits, [10, 86_400, 86_400, 86_400]);
        assert_eq!(ticks, 3);
    }

    #[test]
    fn the_status_is_serialized_as_the_contract_writes_it() {
        let of = |state| {
            serde_json::to_value(UpdateStatus {
                current: "0.1.0".into(),
                auto: true,
                state,
            })
            .unwrap()
        };
        let json = |state: serde_json::Value| serde_json::json!({ "current": "0.1.0", "auto": true, "state": state });
        let cases = [
            (S::Off, serde_json::json!({ "kind": "off" })),
            (
                S::Idle { checked: false },
                serde_json::json!({ "kind": "idle", "checked": false }),
            ),
            (S::Checking, serde_json::json!({ "kind": "checking" })),
            (
                available(),
                serde_json::json!({ "kind": "available", "version": "0.2.0" }),
            ),
            (
                downloading(None),
                serde_json::json!({ "kind": "downloading", "version": "0.2.0", "percent": null }),
            ),
            (
                ready(),
                serde_json::json!({ "kind": "ready", "version": "0.2.0" }),
            ),
            (
                failed("m"),
                serde_json::json!({ "kind": "failed", "message": "m" }),
            ),
        ];
        for (state, expected) in cases {
            assert_eq!(of(state), json(expected));
        }
    }
}
