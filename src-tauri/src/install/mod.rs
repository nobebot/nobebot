//! Installs and updates the programs of the engines when the user asks for it.
//! See "How programs get installed" in docs/roadmap.md.

mod found;
mod recipe;
mod script;
mod signature;
mod terminal;
mod tested;
mod work;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use self::{
    found::{Look, Standing, Way},
    recipe::{Machine, System},
    script::Failure,
    terminal::{NoTerminal, Task},
    work::{Job, Problem, Progress},
};
use crate::{
    agent::engine::Engine,
    menu::BotMenu,
    panel::{self, Panel},
    profiles::Profiles,
};

/// Says how far it is.
const EVENT: &str = "install";
/// Inside the data folder of the app.
const FOLDER: &str = "install";

/// What is being installed. One at a time.
#[derive(Default)]
pub struct Installer {
    cancelled: Mutex<Option<Arc<AtomicBool>>>,
}

/// Whoever has it may install something.
pub struct Claim<'a> {
    installer: &'a Installer,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        *self.installer.cancelled.lock().unwrap() = None;
    }
}

/// Whether an engine can be used. Must match src/panel/view.ts.
#[derive(Serialize)]
pub struct ProviderView {
    engine: Engine,
    is_on: bool,
    /// The user has to agree before it is switched on.
    is_experimental: bool,
    #[serde(flatten)]
    look: Look,
}

/// Uses nothing but this computer. May take a few seconds.
#[tauri::command(async)]
pub fn providers(profiles: State<'_, Profiles>) -> Vec<ProviderView> {
    let looks = found::look_at_all().into_iter();
    let shared = profiles.get().clone();
    let views = looks.map(|(engine, look)| ProviderView {
        engine,
        is_on: shared.is_on(engine),
        is_experimental: engine.is_experimental(),
        look,
    });
    views.collect()
}

impl Installer {
    pub fn is_busy(&self) -> bool {
        self.cancelled.lock().unwrap().is_some()
    }

    /// `None` if something is being installed already.
    pub fn claim(&self) -> Option<Claim<'_>> {
        let mut running = self.cancelled.lock().unwrap();
        if running.is_some() {
            return None;
        }
        let cancelled = Arc::<AtomicBool>::default();
        *running = Some(cancelled.clone());
        Some(Claim {
            installer: self,
            cancelled,
        })
    }
}

/// Installs the program as its publisher says, or updates it to the tested version. The page
/// only says which one: every command is a part of the app.
#[tauri::command(async)]
pub fn install_provider(
    engine: Engine,
    installer: State<'_, Installer>,
    panel: State<'_, Panel>,
    app: AppHandle,
) -> Result<(), Failure> {
    let claim = installer.claim().ok_or(Problem::Busy)?;
    if panel.is_busy() {
        return Err(Problem::Busy.into());
    }
    let result = install(engine, &claim.cancelled, &app);
    drop(claim);
    if result.is_ok() {
        // The bots go on with the new version.
        panel.restart_agents();
    }
    result
}

fn install(engine: Engine, cancelled: &AtomicBool, app: &AppHandle) -> Result<(), Failure> {
    let report = |progress: Progress| {
        // Only fails without a panel, and then nobody sees it anyway.
        let _ = app.emit_to(panel::LABEL, EVENT, progress);
    };
    // Again, because what the user has seen may be old.
    let look = found::look(engine);
    if look.installed.is_some() {
        return Ok(update(engine, &look, cancelled, app, &report)?);
    }
    let machine = Machine::current().ok_or(Problem::NothingToDo)?;
    let recipe = recipe::recipe(engine, System::CURRENT, machine).ok_or(Problem::NothingToDo)?;
    script::install(engine, recipe, cancelled, &report)
}

fn update(
    engine: Engine,
    look: &Look,
    cancelled: &AtomicBool,
    app: &AppHandle,
    report: &dyn Fn(Progress),
) -> Result<(), Problem> {
    let folder = app
        .path()
        .app_local_data_dir()
        .map_err(|_| Problem::CannotWrite)?
        .join(FOLDER);
    let job = Job {
        engine,
        folder: &folder,
        cancelled,
        report,
    };
    let offer = look.offer.as_ref().ok_or(Problem::NothingToDo)?;
    match (offer.way, &look.npm) {
        (Way::Npm, Some(npm)) => job.update_with_npm(npm)?,
        _ => job.download()?,
    }
    let installed = found::look(engine).installed;
    let is_tested = installed.is_some_and(|installed| installed.standing == Standing::Tested);
    is_tested.then_some(()).ok_or(Problem::DoesNotWork)
}

/// Opens a terminal in which the program asks the user to sign in. This app does not see
/// what happens there. Later, it asks the program for its status.
#[tauri::command(async)]
pub fn open_sign_in(
    engine: Engine,
    menu: State<'_, BotMenu>,
    app: AppHandle,
) -> Result<(), NoTerminal> {
    let program = engine.program().find().ok_or(NoTerminal::NotInstalled)?;
    let data = app.path().app_local_data_dir();
    let task = Task {
        program: &program,
        arguments: recipe::sign_in(engine),
        language: menu.language(),
    };
    task.open(&data.map_err(|_| NoTerminal::NoTerminal)?)
}

/// Before the app exits. An installer would go on without it.
pub fn stop_all() {
    script::stop();
}

/// The same for the user, who may have to do it without us.
pub fn sign_in(engine: Engine, program: &std::path::Path) -> String {
    let name = if work::is_on_path(program) {
        program.file_stem().unwrap_or_default().to_string_lossy()
    } else {
        program.to_string_lossy()
    };
    let name = if name.contains(' ') {
        format!("\"{name}\"")
    } else {
        name.into_owned()
    };
    let words = [name.as_str()].into_iter();
    let words = words.chain(recipe::sign_in(engine).iter().copied());
    words.collect::<Vec<_>>().join(" ")
}

/// Ends the installer of a publisher, or the download of an update. What comes after that
/// download is quick, or up to npm.
#[tauri::command]
pub fn cancel_install(installer: State<'_, Installer>) {
    if let Some(cancelled) = &*installer.cancelled.lock().unwrap() {
        cancelled.store(true, Ordering::Relaxed);
    }
}

/// The user has seen the window for the first start.
#[tauri::command]
pub fn finish_first_start(profiles: State<'_, Profiles>) {
    profiles.change(|shared| shared.was_welcomed = true);
}
