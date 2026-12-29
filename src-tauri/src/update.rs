//! New versions of NobeBot itself. See "How NobeBot updates itself" in docs/roadmap.md.

use std::{
    sync::Mutex,
    thread,
    time::{Duration, SystemTime},
};

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, Runtime, State,
    utils::{config::BundleType, platform::bundle_type},
};
use tauri_plugin_updater::{Error, Update, UpdaterBuilder, UpdaterExt};
use tokio::sync::oneshot;

use crate::{
    about,
    install::Installer,
    panel::{self, Panel},
    profiles::Profiles,
};

/// Says how far the installation is.
const PROGRESS: &str = "update";
/// Says that there is a new version, or none any more.
const NEWS: &str = "new-version";
/// For everybody whose copy cannot replace itself. It has the checksums as well.
const DOWNLOADS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");

/// How long GitHub may take to say what is new.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long the server may say nothing during a download.
const SILENCE: Duration = Duration::from_secs(20);
/// Between two looks at the clock. A sleeping computer does not count the hours.
const TICK: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Why it did not work. The old version stays then. Matches `UpdateProblem` in
/// src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The bots are working, or something is being installed.
    Busy,
    /// Nothing new is known, or the user has to do it.
    NothingToDo,
    Cancelled,
    NoConnection,
    /// GitHub has answered, but not with a list of files.
    NoRelease,
    /// There is a new version, but not for this system.
    NoFile,
    /// The file is not from us, was changed, or is of another version.
    WrongSignature,
    /// No room, or no permission to write there.
    CannotWrite,
    /// Windows has not started the installer, for example because of Smart App Control.
    Refused,
    Failed,
}

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        eprintln!("could not update: {error}");
        match error {
            Error::Reqwest(_) | Error::Network(_) => Self::NoConnection,
            Error::ReleaseNotFound | Error::Serialization(_) => Self::NoRelease,
            Error::TargetNotFound(_) | Error::TargetsNotFound(_) => Self::NoFile,
            Error::Minisign(_)
            | Error::Base64(_)
            | Error::SignatureUtf8(_)
            | Error::SignedVersionMismatch { .. }
            | Error::MissingSignedVersion => Self::WrongSignature,
            Error::Io(_) | Error::TempDirNotOnSameMountPoint => Self::CannotWrite,
            _ => Self::Failed,
        }
    }
}

/// Matches `UpdateProgress` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "stage")]
enum Progress {
    Download {
        done: u64,
        /// `None` if the server does not say.
        size: Option<u64>,
    },
    /// This cannot be cancelled any more.
    Install,
}

/// Matches `NewVersion` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NewVersion {
    version: String,
    /// Markdown. Nobody has signed it, so it is only something to read.
    notes: String,
    /// The user has to download it.
    by_hand: bool,
}

impl NewVersion {
    fn of(update: &Update) -> Self {
        Self {
            version: update.version.clone(),
            notes: update.body.clone().unwrap_or_default(),
            by_hand: !replaces_itself(bundle_type(), is_appimage()),
        }
    }
}

#[derive(Default)]
pub struct Updates {
    found: Mutex<Option<Update>>,
    stop: Stop,
}

/// Ends the download that is going on.
#[derive(Default)]
struct Stop(Mutex<Option<oneshot::Sender<Problem>>>);

impl Stop {
    fn prepare(&self) -> oneshot::Receiver<Problem> {
        let (sender, receiver) = oneshot::channel();
        *self.0.lock().unwrap() = Some(sender);
        receiver
    }

    fn because_of(&self, problem: Problem) {
        if let Some(sender) = self.0.lock().unwrap().take() {
            let _ = sender.send(problem);
        }
    }
}

/// Whether a copy of this kind can put a new version in its own place. The package
/// manager owns what is in a .deb package, and whoever has built NobeBot does that again.
fn replaces_itself(bundle: Option<BundleType>, is_appimage: bool) -> bool {
    match bundle {
        // Without its file, for example when somebody has unpacked it, there is nothing
        // to replace.
        Some(BundleType::AppImage) => is_appimage,
        Some(BundleType::Nsis | BundleType::App) => true,
        _ => false,
    }
}

fn is_appimage() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some()
}

/// Looks for a new version now, and then once a day, as long as the user wants that. A
/// copy that somebody has built for themselves only does it when they ask.
pub fn setup(app: &AppHandle) {
    app.manage(Updates::default());
    if cfg!(debug_assertions) || bundle_type().is_none() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        let mut last = None;
        loop {
            let is_wanted = app.state::<Profiles>().get().looks_for_updates;
            if is_wanted && is_due(last, SystemTime::now()) {
                // Without a connection it tries again an hour later.
                if tauri::async_runtime::block_on(look(&app)).is_ok() {
                    last = Some(SystemTime::now());
                }
            }
            thread::sleep(TICK);
        }
    });
}

fn is_due(last: Option<SystemTime>, now: SystemTime) -> bool {
    // Somebody may have set the clock back.
    last.is_none_or(|last| now.duration_since(last).map_or(true, |past| past >= DAY))
}

/// Asks GitHub, and tells the panel about it.
async fn look(app: &AppHandle) -> Result<Option<NewVersion>, Problem> {
    // On Windows, the app ends as soon as the installer has started. This comes just before
    // that, and Windows may still refuse to start it. So it only ends the programs that rest
    // and start again when they are needed, and leaves the windows alone.
    let builder = app
        .updater_builder()
        .on_before_exit(crate::agent::process::stop_all);
    let found = check(builder, true).await?;
    let news = found.as_ref().map(NewVersion::of);
    *app.state::<Updates>().found.lock().unwrap() = found;
    // Only fails without a panel, and that asks when it opens.
    let _ = app.emit_to(panel::LABEL, NEWS, &news);
    Ok(news)
}

/// `is_secure` is only off in tests.
async fn check(builder: UpdaterBuilder, is_secure: bool) -> Result<Option<Update>, Problem> {
    let updater = builder
        .timeout(PATIENCE)
        // The same goes for the download, where GitHub leads to another server.
        .configure_client(move |client| {
            client
                .https_only(is_secure)
                .connect_timeout(SILENCE)
                .read_timeout(SILENCE)
        })
        .build()?;
    Ok(updater.check().await?)
}

/// Keeps the file in memory. The plugin compares it with the signature at the end.
async fn download(
    update: &Update,
    stop: &Stop,
    is_busy: impl Fn() -> bool,
    report: impl Fn(Progress),
) -> Result<Vec<u8>, Problem> {
    let stopped = stop.prepare();
    let mut done = 0;
    let mut told = 0;
    report(Progress::Download { done, size: None });
    let on_chunk = |length: usize, size: Option<u64>| {
        if is_busy() {
            stop.because_of(Problem::Busy);
        }
        done += length as u64;
        if done - told >= size.unwrap_or_default() / 200 {
            told = done;
            report(Progress::Download { done, size });
        }
    };
    tokio::select! {
        biased;
        Ok(problem) = stopped => Err(problem),
        bytes = update.download(on_chunk, || ()) => Ok(bytes?),
    }
}

/// What is known so far. Uses nothing but this computer.
#[tauri::command]
pub fn new_version(updates: State<'_, Updates>) -> Option<NewVersion> {
    updates.found.lock().unwrap().as_ref().map(NewVersion::of)
}

/// The user wants to know now.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Option<NewVersion>, Problem> {
    look(&app).await
}

/// Whether the app may look for new versions on its own.
#[tauri::command]
pub fn set_update_checks(is_on: bool, profiles: State<'_, Profiles>) {
    profiles.change(|shared| shared.looks_for_updates = is_on);
}

/// Downloads the new version, puts it in the place of this one and starts it. Only when
/// the user has clicked, and never while a bot works.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), Problem> {
    let updates = app.state::<Updates>();
    let found = updates.found.lock().unwrap().clone();
    let is_possible = replaces_itself(bundle_type(), is_appimage());
    let update = found.filter(|_| is_possible).ok_or(Problem::NothingToDo)?;
    let installer = app.state::<Installer>();
    // Until the end, so that no engine is installed at the same time.
    let _claim = installer.claim().ok_or(Problem::Busy)?;
    let is_busy = || app.state::<Panel>().is_busy();
    if is_busy() {
        return Err(Problem::Busy);
    }
    let report = |progress| report(&app, progress);
    let bytes = download(&update, &updates.stop, is_busy, report).await?;
    report(Progress::Install);
    let panel = app.clone();
    // It may take a while, and others need this thread.
    let result = tauri::async_runtime::spawn_blocking(move || {
        panel
            .state::<Panel>()
            .while_resting(|| update.install(bytes))
    });
    let result = result.await.map_err(|_| Problem::Failed)?;
    match result.ok_or(Problem::Busy)? {
        Err(Error::Io(error)) if cfg!(windows) => {
            eprintln!("could not start the installer: {error}");
            return Err(Problem::Refused);
        }
        result => result?,
    }
    // Windows does not get here, because the installer starts the new version.
    app.request_restart();
    Ok(())
}

fn report<R: Runtime>(app: &AppHandle<R>, progress: Progress) {
    let _ = app.emit_to(panel::LABEL, PROGRESS, progress);
}

/// Only ends the download. What comes after that is quick.
#[tauri::command]
pub fn cancel_update(updates: State<'_, Updates>) {
    updates.stop.because_of(Problem::Cancelled);
}

#[tauri::command(async)]
pub fn open_downloads() {
    about::open_page(DOWNLOADS);
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
