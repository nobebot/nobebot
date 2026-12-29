//! The panel: a normal window for talking to the team. It can be hidden while
//! the team goes on working, see `windows`.

pub mod attach;
pub mod board;
pub mod browse;
pub mod changes;
mod chat;
pub mod consent;
mod diary;
pub mod folder;
mod git_programs;
mod office;
mod orders;
pub mod pick;
pub mod preview;
pub mod recruit;
mod saved;
mod scout;
mod secrets;
mod undo;
mod view;
pub mod writer;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};
use tauri::{
    App, AppHandle, Emitter, Manager, State, UserAttentionType, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, window::Color,
};

use crate::{
    agent::{
        ApiError, approvals,
        engine::{Catalog, Engine, Host},
        opencode_inputs,
    },
    awake,
    director::Director,
    dock,
    event::{AgentId, Event, EventKind, Id},
    install::Installer,
    news::{self, News},
    profiles::{Problem, ProfileId, Profiles},
    settings::Settings,
    skills::{self, Kit, Library, SkillId},
    state,
    stats::{Fact, Stats, StatsView},
    team::{Bot, BotId, Player, TabId, Team, TeamId},
    windows,
};
use board::job::Job;
use changes::{Diff, Snapshot};
pub use chat::reveal;
use chat::{BotEvent, Outside, Room, Scan};
use folder::{Access, Known, Trust, display};
use office::{Input, Office, Past, World};
use saved::{Saved, Store};
use view::{
    ApprovalView, DockView, KnownView, LimitView, Notice, OfficeView, PlanView, ReportView,
    TrustView,
};

pub const LABEL: &str = "panel";
/// Sent to the frontend whenever something in the panel changes.
const EVENT: &str = "panel";
/// Must match `--back` in src/panel/panel.css. Avoids a white flash.
const BACKGROUND: Color = Color(0x0e, 0x0e, 0x0f, 0xff);
/// The agent sends its answer in many small pieces. Collect them this long.
const REDRAW: Duration = Duration::from_millis(40);
/// A crash may lose what has happened in this time.
const SAVE: Duration = Duration::from_secs(1);

/// Leads to the teams of the current profile.
pub struct Panel {
    desk: RwLock<Desk>,
    director: Director,
    /// Only one switch at a time.
    switching: Mutex<()>,
    /// The user has the panel in front of them.
    is_watched: AtomicBool,
}

impl Panel {
    /// Keep it for everything that belongs together, because the next one may be of
    /// another profile.
    fn desk(&self) -> Desk {
        self.desk.read().unwrap().clone()
    }

    /// Whether the agent is doing something that would be lost.
    pub fn is_busy(&self) -> bool {
        self.desk().is_busy.load(Ordering::Relaxed)
    }

    /// The dock shows other news when the user is looking at the panel.
    fn watch(&self, is_watched: bool) {
        self.is_watched.store(is_watched, Ordering::Relaxed);
        self.desk().send(Input::Watched);
    }

    /// The skills of the current profile.
    pub fn library(&self) -> Library {
        self.desk().library
    }

    /// Ends the programs that wait for the next message. They start again with it.
    pub fn restart_agents(&self) {
        self.desk().send(Input::RestartAgents);
    }

    /// Does something during which nobody may work, such as replacing the app. Until it is
    /// done, everything that the user wants has to wait. `None` if somebody works already.
    /// If it succeeds, the teams end as well, and the app has to do the same.
    pub fn while_resting<T, E>(&self, act: impl FnOnce() -> Result<T, E>) -> Option<Result<T, E>> {
        let _no_switch = self.switching.lock().unwrap();
        let (sender, answer) = mpsc::channel();
        let (verdict, end) = mpsc::channel();
        self.desk().send(Input::Rest(sender, end));
        // Only the teams themselves know for sure whether they rest.
        if !answer.recv().unwrap_or_default() {
            return None;
        }
        let result = act();
        let _ = verdict.send(result.is_ok());
        Some(result)
    }

    /// Everything has to be on the disk before the app ends.
    pub fn save(&self) {
        let (sender, done) = mpsc::channel();
        self.desk().send(Input::Save(sender));
        let _ = done.recv_timeout(Duration::from_secs(3));
    }
}

/// Sends input to the teams of one profile. When the user has chosen another one,
/// nobody listens any more, so late news cannot end up there.
#[derive(Clone)]
struct Desk {
    inputs: Sender<Input>,
    is_busy: Arc<AtomicBool>,
    trust: Trust,
    stats: Stats,
    library: Library,
}

impl Desk {
    /// Opens the current profile. Its settings have to be open already.
    fn open(app: &AppHandle, director: Director) -> Self {
        let (sender, inputs) = mpsc::channel();
        let profiles = app.state::<Profiles>();
        let place = profiles.current_place();
        let (folders, never_asks, restore) = {
            let is_first_visit = profiles.is_first_visit();
            let settings = app.state::<Settings>();
            let values = settings.get();
            let restore = values.restore_tabs || !is_first_visit;
            (values.known_folders(), values.never_ask, restore)
        };
        let trust = Trust::new(folders);
        trust.never_ask(never_asks);
        let desk = Self {
            inputs: sender,
            is_busy: Arc::default(),
            trust,
            stats: Stats::load(&place),
            library: Library::open(place.skills()),
        };
        let desktop = Desktop {
            app: app.clone(),
            store: Store::new(place.tabs()),
            boards: board::Store::new(place.boards(), place.worktrees()),
            desk: desk.clone(),
            director,
        };
        let app = app.clone();
        let (is_busy, trust) = (desk.is_busy.clone(), desk.trust.clone());
        thread::spawn(move || {
            let past = desktop.remember(restore);
            let office = Office::new(desktop, past, trust);
            run(office, &inputs, |news| {
                let result = match news {
                    Shown::Work {
                        is_busy: busy,
                        is_working,
                    } => {
                        is_busy.store(busy, Ordering::Relaxed);
                        awake::work_changed(&app, is_working);
                        Ok(())
                    }
                    Shown::Panel(update) => app.emit_to(LABEL, EVENT, update),
                    Shown::Dock(view) => app.emit_to(dock::LABEL, dock::EVENT, view),
                };
                if let Err(error) = result {
                    eprintln!("could not update the windows: {error}");
                }
            });
        });
        desk
    }

    fn send(&self, input: Input) {
        // Only fails when the app is shutting down, or with another profile.
        let _ = self.inputs.send(input);
    }

    fn tell(&self, tab: TabId, input: chat::Input) {
        self.send(Input::Tab(tab, input));
    }

    /// Where a tab works at the moment, and what somebody in its team plays with.
    fn place_of(&self, tab: TabId) -> (Option<PathBuf>, Vec<Engine>) {
        let (sender, place) = mpsc::channel();
        self.tell(tab, chat::Input::Where(sender));
        place.recv().unwrap_or_default()
    }

    /// The folder of a tab, if OpenCode may be started there.
    fn trusted_folder(&self, tab: TabId) -> Result<PathBuf, Notice> {
        let folder = self.place_of(tab).0.ok_or(Notice::Failed)?;
        let is_trusted = self.trust.allows(Engine::OpenCode, &folder);
        is_trusted.then_some(folder).ok_or(Notice::NotTrusted)
    }
}

pub fn setup(app: &App, director: Director) {
    app.manage(writer::Writing::default());
    app.manage(attach::Chosen::default());
    app.manage(skills::commands::Drafts::default());
    app.manage(Panel {
        desk: RwLock::new(Desk::open(app.handle(), director.clone())),
        director,
        switching: Mutex::default(),
        is_watched: AtomicBool::default(),
    });
}

/// Puts the current profile away and opens another one. Not possible while somebody
/// works. The page of the panel has to be loaded again afterwards.
#[tauri::command(async)]
pub fn switch_profile(
    id: ProfileId,
    panel: State<'_, Panel>,
    profiles: State<'_, Profiles>,
    settings: State<'_, Settings>,
    installer: State<'_, Installer>,
    app: AppHandle,
) -> Result<(), Problem> {
    let _only_one = panel.switching.lock().unwrap();
    let place = profiles.place(&id).ok_or(Problem::Failed)?;
    if profiles.get().current().id == id {
        return Ok(());
    }
    if installer.is_busy() {
        return Err(Problem::Busy);
    }
    // Only the teams themselves know for sure whether they rest.
    let (sender, answer) = mpsc::channel();
    panel.desk().send(Input::Leave(sender));
    if !answer.recv().map_err(|_| Problem::Failed)? {
        return Err(Problem::Busy);
    }
    // From here on, nobody writes anything for the old profile.
    panel.director.forget_team();
    state::forget_team(&app);
    profiles.select(&id);
    settings.open(place.settings());
    *panel.desk.write().unwrap() = Desk::open(&app, panel.director.clone());
    dock::refresh(&app);
    windows::panel_changed(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn stats(panel: State<'_, Panel>) -> StatsView {
    panel.desk().stats.view()
}

/// What the engines remember about the tabs in a folder.
pub fn sessions_in(tabs: Option<PathBuf>) -> Vec<(Engine, String)> {
    let tabs = Store::new(tabs).load();
    tabs.iter().flat_map(Saved::sessions).collect()
}

/// Deletes what the engines remember, in the background.
pub fn forget_sessions(app: &AppHandle, sessions: Vec<(Engine, String)>) {
    let app = app.clone();
    thread::spawn(move || {
        for engine in Engine::ALL {
            let of_engine = sessions.iter().filter(|(known, _)| *known == engine);
            let ids: Vec<String> = of_engine.map(|(_, id)| id.clone()).collect();
            // The user does not want to see it start, not even for this.
            if !ids.is_empty() && app.state::<Profiles>().get().is_on(engine) {
                engine.forget(&ids);
            }
        }
    });
}

enum Shown {
    Work {
        is_busy: bool,
        /// Without those who only wait for the user.
        is_working: bool,
    },
    Panel(Box<OfficeView>),
    Dock(DockView),
}

fn run<W: World>(mut office: Office<W>, inputs: &Receiver<Input>, mut show: impl FnMut(Shown)) {
    // The dock shows the bots from the beginning.
    let mut redraw_at = Some(Instant::now());
    // There may be new tabs from the beginning.
    let mut save_at = Some(Instant::now());
    loop {
        let input = match redraw_at.into_iter().chain(save_at).min() {
            Some(at) => inputs.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match input {
            Ok(Input::Leave(answer)) if !office.is_busy() => {
                office.save();
                // Its agents end with it.
                drop(office);
                let _ = answer.send(true);
                return;
            }
            Ok(Input::Rest(answer, end)) if !office.is_busy() => {
                // The app may end without asking again.
                office.save();
                let _ = answer.send(true);
                if end.recv() == Ok(true) {
                    return;
                }
            }
            Ok(input) => {
                office.handle(input);
                redraw_at.get_or_insert_with(|| Instant::now() + REDRAW);
                save_at.get_or_insert_with(|| Instant::now() + SAVE);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Also check here, because input may arrive without a pause.
        let is_over = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
        if is_over(save_at) {
            save_at = None;
            office.save();
        }
        if is_over(redraw_at) {
            redraw_at = None;
            show(Shown::Work {
                is_busy: office.is_busy(),
                is_working: office.is_working(),
            });
            if let Some(update) = office.update() {
                show(Shown::Panel(Box::new(update)));
            }
            if let Some(view) = office.update_dock() {
                show(Shown::Dock(view));
            }
        }
    }
}

/// Shows the panel, and creates it when it is opened for the first time.
pub fn open(app: &AppHandle) {
    let app = app.clone();
    // On Windows, creating a window inside an event handler would deadlock.
    thread::spawn(move || {
        let result = match app.get_webview_window(LABEL) {
            Some(window) => bring_back(&window),
            None => create(&app),
        };
        if let Err(error) = result {
            eprintln!("could not open the panel: {error}");
        }
        // Also after an error, which brings back the bot.
        windows::panel_changed(&app);
    });
}

fn bring_back(window: &WebviewWindow) -> tauri::Result<()> {
    if window.is_minimized()? {
        window.unminimize()?;
        // Some Linux desktops ignore that, because they keep minimized windows
        // mapped. They do restore a window that was hidden.
        if cfg!(target_os = "linux") {
            window.hide()?;
        }
    }
    window.show()?;
    window.set_focus()
}

fn create(app: &AppHandle) -> tauri::Result<()> {
    let url = WebviewUrl::App("panel.html".into());
    let window = WebviewWindowBuilder::new(app, LABEL, url)
        .title("NobeBot")
        .inner_size(1120.0, 720.0)
        .min_inner_size(820.0, 540.0)
        .center()
        .background_color(BACKGROUND)
        // For "Paste" in the menu, see src/panel/edit-menu.ts. macOS asks by itself.
        .enable_clipboard_access()
        // It gets its frame first.
        .visible(false)
        .build()?;
    #[cfg(target_os = "linux")]
    {
        let bare = window.clone();
        window.run_on_main_thread(move || {
            if let Err(error) = crate::title_bar::set_up(&bare) {
                eprintln!("could not set up the frame of the panel: {error}");
            }
        })?;
    }
    window.show()?;
    let app = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            windows::close_panel(&app);
        }
        // There is no event for minimizing, but it causes one of these.
        WindowEvent::Resized(_) => windows::panel_changed(&app),
        WindowEvent::Focused(is_focused) => {
            app.state::<Panel>().watch(*is_focused);
            windows::panel_changed(&app);
        }
        _ => {}
    });
    Ok(())
}

pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL)
        && let Err(error) = window.hide()
    {
        eprintln!("could not close the panel: {error}");
    }
}

/// Whether the user can see the panel, or would without other windows on top.
pub fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some_and(|window| {
        window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
    })
}

/// Whether the user is working in the panel right now.
pub fn is_looked_at(app: &AppHandle) -> bool {
    is_open(app)
        && app
            .get_webview_window(LABEL)
            .is_some_and(|window| window.is_focused().unwrap_or(false))
}

/// The real world. Tests use a simpler one.
struct Desktop {
    app: AppHandle,
    desk: Desk,
    director: Director,
    store: Store,
    boards: board::Store,
}

impl Desktop {
    /// What there was when the app has ended.
    fn remember(&self, restore: bool) -> Past {
        let tabs = self.store.load();
        let settings = self.app.state::<Settings>();
        // The settings may be older than the tabs, or somebody has deleted them.
        let last = tabs.last().map_or(0, |tab| tab.id.0);
        if settings.get().is_behind(last) {
            settings.change(|values| values.skip_ids(last));
        }
        let values = settings.get();
        Past {
            teams: values.teams.clone(),
            current: values.current,
            open: values.open_tabs.clone(),
            tabs,
            boards: self.boards.load(),
            restore,
        }
    }
}

impl World for Desktop {
    type Outside = TabDesk;

    fn outside(&self, tab: TabId) -> TabDesk {
        TabDesk {
            app: self.app.clone(),
            desk: self.desk.clone(),
            director: self.director.clone(),
            tab,
        }
    }

    fn select(&mut self, team: TeamId, tab: TabId) {
        let settings = self.app.state::<Settings>();
        settings.change(|values| {
            values.current = team;
            values.open_tabs.insert(team, tab);
        });
    }

    fn remove_team(&mut self, team: TeamId) {
        let settings = self.app.state::<Settings>();
        settings.change(|values| {
            values.teams.retain(|known| known.id != team);
            values.open_tabs.remove(&team);
        });
    }

    fn save_folders(&mut self, folders: Vec<Known>) {
        let settings = self.app.state::<Settings>();
        settings.change(|values| values.folders = Some(folders));
    }

    fn save_tab(&mut self, tab: &Saved) {
        self.store.save(tab);
    }

    fn remove_tab(&mut self, tab: TabId, sessions: Vec<(Engine, String)>) {
        self.store.remove(tab);
        forget_sessions(&self.app, sessions);
    }

    fn save_board(&mut self, board: &board::Board) {
        self.boards.save(board);
    }

    fn home_for(&self, folder: &Path) -> Option<PathBuf> {
        self.boards.home_of(folder)
    }

    fn work(&mut self, job: Job) {
        let desk = self.desk.clone();
        thread::spawn(move || {
            let (root, number) = (job.root.clone(), job.number);
            desk.send(Input::Worked(root, number, job.run()));
        });
    }

    fn is_watched(&self) -> bool {
        // It is not there yet when the first profile opens.
        let panel = self.app.try_state::<Panel>();
        panel.is_some_and(|panel| panel.is_watched.load(Ordering::Relaxed))
    }

    fn first_player(&self) -> Player {
        let player = self.app.state::<Settings>().get().new_bot.clone();
        // The user may have turned it off since then.
        let is_on = self.app.state::<Profiles>().get().is_on(player.engine);
        if is_on { player } else { Player::default() }
    }

    fn give_skills(&mut self, bot: BotId, skills: &[SkillId]) {
        for skill in skills {
            if let Err(problem) = self.desk.library.assign(*skill, bot, true) {
                eprintln!("could not give a skill to a new bot: {problem:?}");
            }
        }
    }

    fn new_id(&mut self) -> u32 {
        let settings = self.app.state::<Settings>();
        let mut id = 0;
        settings.change(|values| id = values.new_id());
        id
    }
}

/// What one tab sees of it.
struct TabDesk {
    app: AppHandle,
    desk: Desk,
    director: Director,
    tab: TabId,
}

impl Outside for TabDesk {
    fn launch(&mut self, run: u32, host: Host, folder: &Path, team: &Team) {
        let desk = self.desk.clone();
        let id = self.tab;
        let folder = folder.to_owned();
        let team = team.clone();
        thread::spawn(move || {
            let messages = desk.clone();
            let receive = move |message| {
                let input = match message {
                    Some(message) => chat::Input::Message(run, message),
                    None => chat::Input::Gone(run),
                };
                messages.tell(id, input);
            };
            let result = host.start(&folder, &team, &orders::boss_prompt(&team), receive);
            desk.tell(id, chat::Input::Launched(run, result));
        });
    }

    fn scan(
        &mut self,
        scan: u32,
        folder: &Path,
        before: Option<Arc<Snapshot>>,
        known: Option<Arc<Snapshot>>,
    ) {
        let desk = self.desk.clone();
        let tab = self.tab;
        let folder = folder.to_owned();
        thread::spawn(move || {
            let scanned = Scan::new(&folder, before.as_deref(), known.as_deref());
            desk.tell(tab, chat::Input::Scanned(scan, scanned));
        });
    }

    fn save(&mut self, team: &Team) {
        let settings = self.app.state::<Settings>();
        settings.change(|values| values.save(team));
    }

    fn is_on(&self, engine: Engine) -> bool {
        self.app.state::<Profiles>().get().is_on(engine)
    }

    fn kit(&self, bot: &Bot) -> Kit {
        self.desk.library.kit(bot)
    }

    fn skills_of(&self, bot: BotId) -> Vec<String> {
        self.desk.library.names(bot)
    }

    fn library(&self) -> Option<PathBuf> {
        self.desk.library.dir().map(Path::to_owned)
    }

    fn call_user(&mut self) {
        if !is_open(&self.app) {
            // The dock shows the question, and does not take the user away from what
            // they are doing.
            if !self.app.state::<Settings>().get().dock {
                open(&self.app);
            }
        } else if let Some(window) = self.app.get_webview_window(LABEL)
            && !window.is_focused().unwrap_or(true)
        {
            let _ = window.request_user_attention(Some(UserAttentionType::Informational));
        }
    }

    fn notify(&mut self, news: News, bot: &Bot, folder: Option<&Path>) {
        news::tell(&self.app, news, bot, folder);
        dock::tell(&self.app, self.tab, bot.id, news);
    }

    fn count(&mut self, fact: Fact) {
        self.desk.stats.count(fact);
    }

    fn bot(&mut self, bot: BotId, engine: Engine, session: Option<&str>, event: BotEvent) {
        self.director
            .team_event(self.tab, bot, director_event(engine, session, event));
    }
}

/// The plugin for OpenCode may report the same session. It hashes identifiers
/// in the same way, so the two count as one agent.
fn director_event(engine: Engine, session: Option<&str>, event: BotEvent) -> Event {
    let kind = match event {
        BotEvent::TurnStarted => EventKind::TurnStarted,
        BotEvent::ToolStarted { call, activity } => EventKind::ToolStarted {
            call: hash(&call),
            activity,
        },
        BotEvent::ToolFinished { call, outcome } => EventKind::ToolFinished {
            call: hash(&call),
            outcome,
        },
        BotEvent::Waiting(is_waiting) => EventKind::Waiting(is_waiting),
        BotEvent::TurnFinished { outcome } => EventKind::TurnFinished { outcome },
    };
    let agent = AgentId {
        source: Id::from_static(engine.source()),
        session: session.map_or(Id::from_static("panel"), hash),
    };
    Event { agent, kind }
}

/// Must match `hash` in plugins/opencode/src/tracker.ts.
fn hash(id: &str) -> Id {
    let digest = Sha256::digest(id);
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    Id::try_from(hex).expect("hexadecimal digits are valid")
}

#[tauri::command]
pub fn panel_ready(panel: State<'_, Panel>) {
    panel.desk().send(Input::Load);
}

/// The dock was loaded.
#[tauri::command]
pub fn dock_ready(panel: State<'_, Panel>) {
    panel.desk().send(Input::LoadDock);
}

/// The user has seen in the dock how the work has ended.
#[tauri::command]
pub fn mark_seen(tab: TabId, panel: State<'_, Panel>) {
    panel.desk().send(Input::Seen(tab));
}

/// Opens the panel with this conversation.
#[tauri::command]
pub fn open_talk(tab: TabId, talk: Room, panel: State<'_, Panel>, app: AppHandle) {
    panel.desk().send(Input::Read(tab, talk));
    open(&app);
}

/// Stays in the folder of the tab.
#[tauri::command]
pub fn select_team_here(tab: TabId, choice: TeamId, panel: State<'_, Panel>) {
    panel.desk().send(Input::SelectTeamHere(choice, tab));
}

#[tauri::command]
pub fn select_team(team: TeamId, panel: State<'_, Panel>) {
    panel.desk().send(Input::SelectTeam(team));
}

#[tauri::command]
pub fn select_tab(tab: TabId, panel: State<'_, Panel>) {
    panel.desk().send(Input::Select(tab));
}

/// Another conversation in the same folder.
#[tauri::command]
pub fn add_tab(tab: TabId, panel: State<'_, Panel>) {
    panel.desk().send(Input::AddTab(tab));
}

#[tauri::command]
pub fn rename_tab(tab: TabId, name: String, panel: State<'_, Panel>) {
    panel.desk().tell(tab, chat::Input::Name(name));
}

/// Nothing happens to the files in its folder.
#[tauri::command]
pub fn remove_tab(tab: TabId, panel: State<'_, Panel>) {
    panel.desk().send(Input::RemoveTab(tab));
}

#[tauri::command]
pub fn create_team(name: String, panel: State<'_, Panel>) {
    panel.desk().send(Input::CreateTeam(name));
}

#[tauri::command]
pub fn rename_team(team: TeamId, name: String, panel: State<'_, Panel>) {
    panel.desk().send(Input::RenameTeam(team, name));
}

/// Nothing happens to the files that the team has worked on.
#[tauri::command]
pub fn remove_team(team: TeamId, panel: State<'_, Panel>) {
    panel.desk().send(Input::RemoveTeam(team));
}

/// Its ID does not matter.
#[tauri::command]
pub fn add_bot(team: TeamId, bot: Bot, skills: Vec<SkillId>, panel: State<'_, Panel>) {
    panel.desk().send(Input::AddBot(team, bot, skills));
}

#[tauri::command]
pub fn change_bot(team: TeamId, bot: Bot, panel: State<'_, Panel>) {
    panel.desk().send(Input::ChangeBot(team, bot));
}

#[tauri::command]
pub fn remove_bot(team: TeamId, bot: BotId, panel: State<'_, Panel>) {
    panel.desk().send(Input::RemoveBot(team, bot));
}

/// Lets the team work in a folder, in a new tab if this one is about another
/// folder. If the user has to decide something about it
/// first, nothing happens yet, and the answer says what.
#[tauri::command(async)]
pub fn choose_folder(
    tab: TabId,
    path: String,
    panel: State<'_, Panel>,
) -> Result<Option<TrustView>, browse::Problem> {
    let folder = browse::folder_at(&path)?;
    let desk = panel.desk();
    let (_, engines) = desk.place_of(tab);
    if let Some(asked) = desk.trust.ask(&folder, &engines)? {
        return Ok(Some(TrustView::new(&asked)));
    }
    desk.trust.remember(&folder);
    desk.send(Input::ChooseFolder(tab, folder));
    Ok(None)
}

/// The user has agreed to what `choose_folder` has answered. Fails if that is not
/// the last question any more.
#[tauri::command(async)]
pub fn trust_folder(
    tab: TabId,
    question: u32,
    panel: State<'_, Panel>,
) -> Result<(), browse::Problem> {
    let desk = panel.desk();
    let folder = desk.trust.agree(question).ok_or(browse::Problem::Failed)?;
    desk.send(Input::ChooseFolder(tab, folder));
    desk.send(Input::TrustChanged);
    Ok(())
}

/// The folders that the user has connected, the last one first.
#[tauri::command(async)]
pub fn known_folders(panel: State<'_, Panel>) -> Vec<KnownView> {
    let trust = panel.desk().trust;
    let folders = trust.folders().into_iter();
    folders
        .map(|known| {
            let path = display(&known.path);
            let name = known.path.file_name();
            KnownView {
                name: name.map_or_else(|| path.clone(), |name| name.display().to_string()),
                exists: known.path.is_dir(),
                trusted: trust.is_agreed_to(&known.path),
                access: known.access,
                limit: trust.rule(&known.path).because_of.map(|folder| LimitView {
                    access: trust.rule(&known.path).access,
                    folder: display(&folder),
                }),
                path,
            }
        })
        .collect()
}

/// Takes a folder off the list. Nothing happens to its files. Not possible while
/// somebody works there.
#[tauri::command(async)]
pub fn forget_folder(path: String, panel: State<'_, Panel>) -> bool {
    let desk = panel.desk();
    let mut folders = desk.trust.folders().into_iter();
    // It may be gone, so do not look for it on the disk.
    let Some(known) = folders.find(|known| display(&known.path) == path) else {
        return true;
    };
    let (sender, answer) = mpsc::channel();
    desk.send(Input::ForgetFolder(known.path, sender));
    answer.recv().unwrap_or(false)
}

/// Opens the tabs of the last time, which the settings have left closed.
#[tauri::command]
pub fn bring_back_tabs(panel: State<'_, Panel>) {
    panel.desk().send(Input::BringBack);
}

/// Deletes all conversations of the profile, also those that are not open. Nothing
/// happens to files, bots and settings. Not possible while somebody works.
#[tauri::command(async)]
pub fn clear_history(panel: State<'_, Panel>) -> bool {
    let (sender, answer) = mpsc::channel();
    panel.desk().send(Input::ClearHistory(sender));
    answer.recv().unwrap_or(false)
}

/// What the bots may do in a folder of the list. Whoever may not go on there stops.
/// Answers whether the folder is in the list.
#[tauri::command(async)]
pub fn set_access(path: String, access: Access, panel: State<'_, Panel>) -> bool {
    let desk = panel.desk();
    let mut folders = desk.trust.folders().into_iter();
    let Some(known) = folders.find(|known| display(&known.path) == path) else {
        return false;
    };
    let (sender, answer) = mpsc::channel();
    desk.send(Input::SetAccess(known.path, access, sender));
    answer.recv().unwrap_or(false)
}

/// Whether the user wants to be asked at all, for `settings::set_preference`.
pub fn never_ask(is_on: bool, app: &AppHandle) {
    let desk = app.state::<Panel>().desk();
    // Not later, because a bot may be about to do something.
    desk.trust.never_ask(is_on);
    desk.send(Input::AccessChanged);
}

#[tauri::command]
pub fn forget_command(tab: TabId, command: String, place: String, panel: State<'_, Panel>) {
    panel
        .desk()
        .tell(tab, chat::Input::Forget { command, place });
}

/// The models that the user can choose.
#[tauri::command(async)]
pub fn catalog(engine: Engine, tab: TabId, panel: State<'_, Panel>) -> Result<Catalog, Notice> {
    // A project can add models of its own, but only if it may run its programs.
    let desk = panel.desk();
    let (folder, _) = desk.place_of(tab);
    let folder = folder.filter(|folder| desk.trust.allows(engine, folder));
    let folder = folder.or_else(std::env::home_dir).ok_or(Notice::Failed)?;
    engine.catalog(&folder).map_err(notice)
}

#[tauri::command]
pub fn refresh_folder(tab: TabId, panel: State<'_, Panel>) {
    panel.desk().tell(tab, chat::Input::RefreshFolder);
}

#[tauri::command]
pub fn show_talk(tab: TabId, talk: Room, panel: State<'_, Panel>) {
    panel.desk().tell(tab, chat::Input::Show(talk));
}

/// Fails with the first file that cannot go with it. Then nothing is sent.
#[tauri::command(async)]
pub fn send_message(
    tab: TabId,
    talk: Room,
    text: String,
    files: Vec<String>,
    chosen: State<'_, attach::Chosen>,
    panel: State<'_, Panel>,
) -> Result<(), attach::Refused> {
    let files = attach::read_all(files, &chosen)?;
    let input = if files.is_empty() {
        chat::Input::Send(talk, text)
    } else {
        chat::Input::SendWith {
            room: talk,
            text,
            files,
        }
    };
    panel.desk().tell(tab, input);
    Ok(())
}

/// Gives a bot a task from the dock. Fails if it has not got it, with the reason if that is
/// known.
#[tauri::command(async)]
pub fn give_task(tab: TabId, talk: Room, text: String, panel: State<'_, Panel>) -> office::Given {
    let (answer, given) = mpsc::channel();
    let room = talk;
    let input = Input::Give {
        tab,
        room,
        text,
        answer,
    };
    panel.desk().send(input);
    given.recv().unwrap_or(Err(None))
}

/// What the bot that would get the message can do with files. With OpenCode, it can
/// take some seconds.
#[tauri::command(async)]
pub fn takes(tab: TabId, talk: Room, panel: State<'_, Panel>) -> Result<attach::Takes, Notice> {
    let desk = panel.desk();
    let (sender, bot) = mpsc::channel();
    desk.tell(tab, chat::Input::Listener(talk, sender));
    let bot = bot.recv().map_err(|_| Notice::Failed)?;
    let model = bot.model.as_deref();
    let inputs = match (bot.engine, model) {
        (Engine::OpenCode, Some(model)) => {
            // A project can have models of its own.
            let folder = desk.trusted_folder(tab)?;
            opencode_inputs::of(&folder, model)
        }
        _ => None,
    };
    Ok(attach::takes(bot.engine, model, inputs.as_deref()))
}

/// Shortens the memory of the bot in this conversation to a summary.
#[tauri::command]
pub fn compact(tab: TabId, talk: Room, panel: State<'_, Panel>) {
    panel.desk().tell(tab, chat::Input::Compact(talk));
}

#[tauri::command]
pub fn stop_agent(tab: TabId, panel: State<'_, Panel>) {
    panel.desk().tell(tab, chat::Input::Stop);
}

/// The dock only gets to answer for this one time. What is for good, the user decides in
/// the panel.
#[tauri::command]
pub fn answer_question(
    tab: TabId,
    question: u64,
    choice: String,
    window: WebviewWindow,
    panel: State<'_, Panel>,
) {
    let answer = chat::Input::Answer {
        question,
        choice,
        only_once: window.label() != LABEL,
    };
    panel.desk().tell(tab, answer);
}

#[tauri::command]
pub fn new_chat(tab: TabId, talk: Room, panel: State<'_, Panel>) {
    panel.desk().tell(tab, chat::Input::NewChat(talk));
}

/// What has changed in a file from the list. Nothing if it cannot be shown.
#[tauri::command(async)]
pub fn file_changes(
    tab: TabId,
    path: String,
    panel: State<'_, Panel>,
) -> Result<Option<Diff>, Notice> {
    let (sender, found) = mpsc::channel();
    panel
        .desk()
        .tell(tab, chat::Input::FindChange(path, sender));
    let found = found.recv().map_err(|_| Notice::Failed)?;
    Ok(found.before.diff(&found.folder, &found.path))
}

/// What would happen if the user took back the changes of the bots in one file, or
/// all of the last task. Nothing if that is not possible now.
#[tauri::command(async)]
pub fn plan_undo(tab: TabId, path: Option<String>, panel: State<'_, Panel>) -> Option<PlanView> {
    let (sender, plan) = mpsc::channel();
    panel.desk().tell(tab, chat::Input::PlanUndo(path, sender));
    plan.recv().ok()
}

#[tauri::command(async)]
pub fn undo(
    tab: TabId,
    plan: u32,
    force: bool,
    panel: State<'_, Panel>,
) -> Result<ReportView, Notice> {
    let (answer, report) = mpsc::channel();
    let input = chat::Input::Undo {
        plan,
        force,
        answer,
    };
    panel.desk().tell(tab, input);
    report.recv().map_err(|_| Notice::Failed)
}

/// What the user has allowed for good in OpenCode, in the chosen folder.
#[tauri::command(async)]
pub fn approvals(tab: TabId, panel: State<'_, Panel>) -> Result<Vec<ApprovalView>, Notice> {
    let folder = panel.desk().trusted_folder(tab)?;
    let approvals = approvals::list(&folder).map_err(notice)?;
    Ok(approvals
        .into_iter()
        .map(|approval| ApprovalView {
            id: approval.id,
            action: reveal(&approval.action),
            resource: reveal(&approval.resource),
            broad: approval.resource.contains('*'),
        })
        .collect())
}

#[tauri::command(async)]
pub fn remove_approval(tab: TabId, id: String, panel: State<'_, Panel>) -> Result<(), Notice> {
    let folder = panel.desk().trusted_folder(tab)?;
    approvals::remove(&folder, &id).map_err(notice)
}

fn notice(error: ApiError) -> Notice {
    match error {
        ApiError::NotInstalled => Notice::NotInstalled,
        ApiError::NotSignedIn => Notice::NotSignedIn,
        ApiError::Failed => Notice::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_same_identifiers_as_the_plugin() {
        // From: createHash("sha256").update("ses_1").digest("hex").slice(0, 32)
        let expected = "46bf2fa87b4820eabd28fa94f4fa05e6";
        assert_eq!(hash("ses_1"), Id::try_from(expected.to_owned()).unwrap());
    }
}
