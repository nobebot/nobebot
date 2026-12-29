//! What a profile remembers between runs, and what the user can change in the
//! settings. Conversations are not part of it, and what all profiles share is in
//! `profiles`.

use std::{
    collections::HashMap,
    fs, io,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

use crate::{
    agent::engine::Engine,
    awake, dock, files,
    menu::BotMenu,
    news::News,
    panel::{self, folder::Known},
    profiles::{self, ProfileView, Profiles, known_or_default},
    team::{BotId, Player, Role, TabId, Team, TeamId},
    windows,
};

pub const FILE: &str = "panel.json";

/// Names match `Language` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Polish,
    English,
}

/// How to send a message. The other way makes a new line. Names match `SendKey` in
/// src/panel/view.ts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendKey {
    #[default]
    Enter,
    CtrlEnter,
}

/// Names match `TextSize` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
    Huge,
}

/// Whose window the user chooses folders and files in. Names match `Picker` in
/// src/panel/view.ts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picker {
    #[default]
    System,
    App,
}

/// Where the dock is until the user drags it somewhere else, and which way it lies.
/// Names match `Edge` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

/// Names match `DockSize` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockSize {
    #[default]
    Small,
    Medium,
    Large,
}

/// What the system tells the user when they are not looking at the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notify {
    question: bool,
    permission: bool,
    done: bool,
    failed: bool,
    /// The panel plays a short sound with each of them.
    pub sound: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self {
            question: true,
            permission: true,
            done: true,
            failed: true,
            sound: false,
        }
    }
}

impl Notify {
    pub fn wants(self, news: News) -> bool {
        match news {
            News::Question => self.question,
            News::Permission => self.permission,
            News::Done => self.done,
            News::Failed => self.failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Values {
    /// There is always at least one.
    pub teams: Vec<Team>,
    /// The team that the user looks at.
    pub current: TeamId,
    /// The tab that the user has looked at last in every team. The tabs themselves
    /// are files of their own, see `panel::saved`.
    pub open_tabs: HashMap<TeamId, TabId>,
    /// The highest number that a team, a bot or a tab ever had.
    last_id: u32,
    /// Whether the bots are on the desktop. The older versions only had the boss
    /// there.
    #[serde(alias = "small_bot")]
    pub dock: bool,
    #[serde(deserialize_with = "known_or_default")]
    pub dock_edge: Edge,
    #[serde(deserialize_with = "known_or_default")]
    pub dock_size: DockSize,
    /// Whether only a small handle is left when nobody uses the dock.
    pub dock_hides: bool,
    /// The middle of the dock, in physical pixels of the desktop. `None` for the
    /// middle of its edge.
    pub dock_spot: Option<(i32, i32)>,
    /// `None` until the user chooses one. Then it is the language of the system.
    #[serde(deserialize_with = "known_or_default")]
    pub language: Option<Language>,
    /// Whether the bots work without any question, everywhere but in closed folders.
    #[serde(deserialize_with = "known_or_default")]
    pub never_ask: bool,
    /// What new bots work with, also those of a new team.
    #[serde(deserialize_with = "known_or_default")]
    pub new_bot: Player,
    #[serde(deserialize_with = "known_or_default")]
    pub send_with: SendKey,
    #[serde(deserialize_with = "known_or_default")]
    pub picker: Picker,
    /// Whether the panel shows what the bots do, step by step.
    pub show_steps: bool,
    /// Whether the tabs of the last time are open after a start.
    pub restore_tabs: bool,
    #[serde(deserialize_with = "known_or_default")]
    pub text_size: TextSize,
    /// Whether icons and the like stay where they are, whatever the system says.
    pub less_motion: bool,
    /// Whether what moves is blurred, and how much, in percent.
    pub motion_blur: bool,
    pub blur_strength: u8,
    #[serde(deserialize_with = "known_or_default")]
    pub notify: Notify,
    /// Whether the computer may not fall asleep while a bot works.
    pub keep_awake: bool,
    /// Whether to ask before quitting while a bot works.
    pub confirm_quit: bool,
    /// The folders that the user has connected. `None` in older versions, which only
    /// knew those of the teams.
    pub folders: Option<Vec<Known>>,
}

impl Default for Values {
    fn default() -> Self {
        let team = Team::standard(TeamId(1), BotId(1));
        Self {
            last_id: team.bots.len() as u32,
            current: team.id,
            open_tabs: HashMap::new(),
            teams: vec![team],
            dock: true,
            dock_edge: Edge::default(),
            dock_size: DockSize::default(),
            dock_hides: false,
            dock_spot: None,
            language: None,
            never_ask: false,
            new_bot: Player::default(),
            send_with: SendKey::default(),
            picker: Picker::default(),
            show_steps: true,
            restore_tabs: true,
            text_size: TextSize::default(),
            less_motion: false,
            motion_blur: false,
            blur_strength: 50,
            notify: Notify::default(),
            keep_awake: false,
            confirm_quit: true,
            folders: None,
        }
    }
}

impl Values {
    pub fn new_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    /// Whether it would give away this number again.
    pub fn is_behind(&self, id: u32) -> bool {
        self.last_id < id
    }

    pub fn skip_ids(&mut self, last: u32) {
        self.last_id = self.last_id.max(last);
    }

    /// Nothing but what the user needs to read the panel.
    pub fn for_new_profile(&self) -> Self {
        Self {
            language: self.language,
            text_size: self.text_size,
            less_motion: self.less_motion,
            ..Self::default()
        }
    }

    fn prefer(&mut self, preference: Preference) {
        match preference {
            Preference::Language(language) => self.language = Some(language),
            Preference::NeverAsk(is_on) => self.never_ask = is_on,
            Preference::NewBot(player) => self.new_bot = player,
            Preference::Dock(is_on) => self.dock = is_on,
            Preference::DockEdge(edge) => {
                self.dock_edge = edge;
                self.dock_spot = None;
            }
            Preference::DockSize(size) => self.dock_size = size,
            Preference::DockHides(hides) => self.dock_hides = hides,
            Preference::SendWith(key) => self.send_with = key,
            Preference::Picker(picker) => self.picker = picker,
            Preference::ShowSteps(is_on) => self.show_steps = is_on,
            Preference::RestoreTabs(is_on) => self.restore_tabs = is_on,
            Preference::TextSize(size) => self.text_size = size,
            Preference::LessMotion(is_on) => self.less_motion = is_on,
            Preference::MotionBlur(is_on) => self.motion_blur = is_on,
            Preference::BlurStrength(percent) => self.blur_strength = percent.clamp(10, 100),
            Preference::Notify(notify) => self.notify = notify,
            Preference::KeepAwake(is_on) => self.keep_awake = is_on,
            Preference::ConfirmQuit(is_on) => self.confirm_quit = is_on,
        }
    }

    /// Adds the team or replaces the one with the same ID.
    pub fn save(&mut self, team: &Team) {
        match self.teams.iter_mut().find(|known| known.id == team.id) {
            Some(known) => known.clone_from(team),
            None => self.teams.push(team.clone()),
        }
    }

    pub fn known_folders(&self) -> Vec<Known> {
        self.folders.clone().unwrap_or_else(|| {
            let mut paths = Vec::new();
            for path in self.teams.iter().filter_map(|team| team.folder.clone()) {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
            paths.into_iter().map(Known::new).collect()
        })
    }

    /// Makes sure that the app can work with what somebody may have edited.
    fn repair(&mut self) {
        self.teams.retain(Team::is_valid);
        if self.teams.is_empty() {
            let Self { teams, .. } = Self::default();
            self.teams = teams;
        }
        if !self.teams.iter().any(|team| team.id == self.current) {
            self.current = self.teams[0].id;
        }
        let ids = self.teams.iter().flat_map(|team| {
            let bots = team.bots.iter().map(|bot| bot.id.0);
            bots.chain([team.id.0])
        });
        let ids = ids.chain(self.open_tabs.values().map(|tab| tab.0));
        self.last_id = ids.chain([self.last_id]).max().unwrap_or_default();
    }
}

/// How the first versions remembered the only team.
#[derive(Default, Deserialize)]
#[serde(default)]
struct OldValues {
    folder: Option<PathBuf>,
    team: HashMap<Role, OldPlayer>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct OldPlayer {
    engine: Engine,
    model: Option<String>,
}

impl OldValues {
    fn move_to(mut self, team: &mut Team) {
        team.folder = self.folder;
        for bot in &mut team.bots {
            if let Some(player) = self.team.remove(&bot.role) {
                bot.engine = player.engine;
                bot.model = player.model;
            }
        }
    }
}

/// Those of the current profile, and where they are.
pub struct Open {
    /// `None` if there is no place to save to.
    dir: Option<PathBuf>,
    values: Values,
}

impl Deref for Open {
    type Target = Values;

    fn deref(&self) -> &Values {
        &self.values
    }
}

pub struct Settings(Mutex<Open>);

impl Settings {
    pub fn load(dir: Option<PathBuf>) -> Self {
        Self(Mutex::new(open(dir)))
    }

    /// Goes on with those of another profile.
    pub fn open(&self, dir: Option<PathBuf>) {
        // Together, so that nothing ends up in the other profile.
        *self.get() = open(dir);
    }

    pub fn get(&self) -> MutexGuard<'_, Open> {
        self.0.lock().unwrap()
    }

    pub fn change(&self, change: impl FnOnce(&mut Values)) {
        let mut open = self.get();
        change(&mut open.values);
        if let Some(dir) = &open.dir
            && let Err(error) = write(dir, &open.values)
        {
            eprintln!("could not save the settings: {error}");
        }
    }
}

fn open(dir: Option<PathBuf>) -> Open {
    let values = dir.as_deref().and_then(read).unwrap_or_default();
    Open { dir, values }
}

fn read(dir: &Path) -> Option<Values> {
    let file = dir.join(FILE);
    let json = fs::read(&file).ok()?;
    let parsed = serde_json::from_slice::<serde_json::Value>(&json).and_then(|value| {
        let is_old = value.get("teams").is_none();
        let mut values: Values = serde_json::from_value(value.clone())?;
        if is_old {
            serde_json::from_value::<OldValues>(value)?.move_to(&mut values.teams[0]);
        }
        Ok(values)
    });
    match parsed {
        Ok(mut values) => {
            values.repair();
            Some(values)
        }
        Err(error) => {
            // The next change would overwrite the teams of the user.
            eprintln!("could not read the settings: {error}");
            files::put_aside(&file);
            None
        }
    }
}

pub fn write(dir: &Path, values: &Values) -> io::Result<()> {
    files::write(dir, FILE, &serde_json::to_vec_pretty(values)?)
}

/// What the panel shows in the settings. Matches `Settings` in src/panel/view.ts.
#[derive(Serialize)]
pub struct SettingsView {
    language: Option<Language>,
    never_ask: bool,
    new_bot: Player,
    dock: bool,
    dock_edge: Edge,
    dock_size: DockSize,
    dock_hides: bool,
    send_with: SendKey,
    picker: Picker,
    show_steps: bool,
    restore_tabs: bool,
    text_size: TextSize,
    less_motion: bool,
    motion_blur: bool,
    blur_strength: u8,
    notify: Notify,
    keep_awake: bool,
    confirm_quit: bool,
    profile: ProfileView,
    was_welcomed: bool,
    looks_for_updates: bool,
    version: String,
    /// The operating system and the processor, in the words of Rust.
    system: [&'static str; 2],
    /// The version of what draws the windows.
    webview: Option<String>,
}

#[tauri::command]
pub fn settings(
    settings: State<'_, Settings>,
    profiles: State<'_, Profiles>,
    app: AppHandle,
) -> SettingsView {
    let (was_welcomed, looks_for_updates) = {
        let shared = profiles.get();
        (shared.was_welcomed, shared.looks_for_updates)
    };
    let values = settings.get();
    SettingsView {
        language: values.language,
        never_ask: values.never_ask,
        new_bot: values.new_bot.clone(),
        dock: values.dock,
        dock_edge: values.dock_edge,
        dock_size: values.dock_size,
        dock_hides: values.dock_hides,
        send_with: values.send_with,
        picker: values.picker,
        show_steps: values.show_steps,
        restore_tabs: values.restore_tabs,
        text_size: values.text_size,
        less_motion: values.less_motion,
        motion_blur: values.motion_blur,
        blur_strength: values.blur_strength.clamp(10, 100),
        notify: values.notify,
        keep_awake: values.keep_awake,
        confirm_quit: values.confirm_quit,
        profile: profiles::current_view(&profiles),
        was_welcomed,
        looks_for_updates,
        version: app.package_info().version.to_string(),
        system: [std::env::consts::OS, std::env::consts::ARCH],
        webview: tauri::webview_version().ok(),
    }
}

/// Something that the user has changed. Matches `Preferences` in src/panel/view.ts.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "name", content = "value", rename_all = "snake_case")]
pub enum Preference {
    Language(Language),
    /// The panel has shown what that means, and the user has agreed.
    NeverAsk(bool),
    NewBot(Player),
    Dock(bool),
    DockEdge(Edge),
    DockSize(DockSize),
    DockHides(bool),
    SendWith(SendKey),
    Picker(Picker),
    ShowSteps(bool),
    RestoreTabs(bool),
    TextSize(TextSize),
    LessMotion(bool),
    MotionBlur(bool),
    BlurStrength(u8),
    Notify(Notify),
    KeepAwake(bool),
    ConfirmQuit(bool),
}

#[tauri::command]
pub fn set_preference(preference: Preference, settings: State<'_, Settings>, app: AppHandle) {
    let is_about_windows = matches!(preference, Preference::Dock(_));
    let is_about_sleep = matches!(preference, Preference::KeepAwake(_));
    let is_about_the_dock = matches!(
        preference,
        Preference::DockEdge(_)
            | Preference::DockSize(_)
            | Preference::DockHides(_)
            | Preference::Language(_)
            | Preference::LessMotion(_)
            | Preference::MotionBlur(_)
            | Preference::BlurStrength(_)
    );
    let never_ask = match preference {
        Preference::NeverAsk(is_on) => Some(is_on),
        _ => None,
    };
    settings.change(|values| values.prefer(preference));
    if let Some(is_on) = never_ask {
        panel::never_ask(is_on, &app);
    }
    if is_about_windows {
        windows::panel_changed(&app);
    }
    if is_about_the_dock {
        dock::refresh(&app);
    }
    if is_about_sleep {
        awake::refresh(&app);
    }
}

/// Whether the system starts the app. It knows best, because the user can change that
/// there as well. `None` if it does not say.
#[tauri::command(async)]
pub fn autostart(app: AppHandle) -> Option<bool> {
    app.autolaunch().is_enabled().ok()
}

/// Answers whether it has worked.
#[tauri::command(async)]
pub fn set_autostart(is_on: bool, app: AppHandle) -> bool {
    let autostart = app.autolaunch();
    let result = if is_on {
        autostart.enable()
    } else {
        autostart.disable()
    };
    result
        .inspect_err(|error| eprintln!("could not change the autostart: {error}"))
        .is_ok()
}

/// The panel says which language it shows, because only it knows that of the
/// system.
#[tauri::command]
pub fn use_language(language: Language, menu: State<'_, BotMenu>) {
    menu.translate(language);
}

#[tauri::command]
pub fn set_provider(engine: Engine, enabled: bool, profiles: State<'_, Profiles>) {
    profiles.change(|shared| shared.switch(engine, enabled));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    #[test]
    fn remembers_the_teams() {
        let temp = TempDir::new();
        let dir = temp.0.join("settings");
        let load = || Settings::load(Some(dir.clone()));
        assert_eq!(**load().get(), Values::default());

        let mut team = Team::standard(TeamId(5), BotId(6));
        team.name = "Second".into();
        team.folder = Some(temp.0.join("not here at the moment"));
        load().change(|values| {
            values.save(&team);
            values.current = team.id;
            values.dock = false;
        });
        let values = load().get().clone();
        assert_eq!(values.teams[1], team);
        assert_eq!((values.current, values.dock), (team.id, false));
        // Numbers are not used again.
        assert_eq!(values.clone().new_id(), 10);
        load().change(|values| values.teams.truncate(1));
        let values = load().get().clone();
        assert_eq!(values.current, TeamId(1));
        assert_eq!(values.clone().new_id(), 10);
    }

    #[test]
    fn keeps_the_team_of_older_versions() {
        let temp = TempDir::new();
        let load = |json: &str| {
            fs::write(temp.0.join(FILE), json).unwrap();
            Settings::load(Some(temp.0.clone())).get().clone()
        };
        assert_eq!(load(r#"{ "folder": null }"#), Values::default());
        let values = load(
            r#"{ "folder": "/project", "small_bot": false,
                "team": { "reviewer": { "engine": "antigravity", "model": "m" } } }"#,
        );
        assert!(!values.dock, "it replaces the small bot");
        assert_eq!(values.teams.len(), 1);
        let team = &values.teams[0];
        assert_eq!(team.folder.as_deref(), Some(Path::new("/project")));
        assert_eq!(team.bots[3].engine, Engine::Antigravity);
        assert_eq!(team.bots[3].model.as_deref(), Some("m"));
        assert_eq!(team.bots[1].engine, Engine::OpenCode);
        // There was no list of folders, so it begins with those of the teams.
        let folders = values.known_folders();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].path, Path::new("/project"));
        assert_eq!(folders[0].trusted, None, "nobody was asked");
    }

    #[test]
    fn remembers_what_the_user_has_set() {
        let temp = TempDir::new();
        let load = || Settings::load(Some(temp.0.clone()));
        for change in [
            r#"{ "name": "language", "value": "english" }"#,
            r#"{ "name": "never_ask", "value": true }"#,
            r#"{ "name": "send_with", "value": "ctrl_enter" }"#,
            r#"{ "name": "picker", "value": "app" }"#,
            r#"{ "name": "show_steps", "value": false }"#,
            r#"{ "name": "restore_tabs", "value": false }"#,
            r#"{ "name": "text_size", "value": "large" }"#,
            r#"{ "name": "dock_size", "value": "large" }"#,
            r#"{ "name": "dock_hides", "value": true }"#,
            r#"{ "name": "dock_edge", "value": "left" }"#,
            r#"{ "name": "notify", "value": { "question": true, "permission": true, "done": false, "failed": true } }"#,
            r#"{ "name": "new_bot", "value": { "engine": "claude", "model": "haiku", "effort": null } }"#,
            r#"{ "name": "less_motion", "value": true }"#,
            r#"{ "name": "motion_blur", "value": true }"#,
            r#"{ "name": "blur_strength", "value": 80 }"#,
            r#"{ "name": "keep_awake", "value": true }"#,
            r#"{ "name": "confirm_quit", "value": false }"#,
        ] {
            let change = serde_json::from_str(change).unwrap();
            load().change(|values| values.prefer(change));
        }
        let values = load().get().clone();
        assert_eq!(
            (values.language, values.never_ask),
            (Some(Language::English), true)
        );
        assert_eq!(
            (values.send_with, values.picker, values.text_size),
            (SendKey::CtrlEnter, Picker::App, TextSize::Large)
        );
        assert_eq!(
            (values.dock_size, values.dock_edge, values.dock_hides),
            (DockSize::Large, Edge::Left, true)
        );
        assert!(!values.show_steps && !values.restore_tabs);
        assert!(!values.notify.wants(News::Done) && values.notify.wants(News::Failed));
        assert!(!values.notify.sound, "older versions had none");
        assert_eq!(values.new_bot.engine, Engine::Claude);
        assert_eq!(values.new_bot.model.as_deref(), Some("haiku"));
        assert!(values.less_motion && values.keep_awake && !values.confirm_quit);
        assert_eq!((values.motion_blur, values.blur_strength), (true, 80));

        // Somebody has edited it, or it comes from a newer version.
        let file = temp.0.join(FILE);
        let json = fs::read_to_string(&file).unwrap();
        let json = json.replace("\"english\"", "\"klingon\"");
        let json = json.replace("\"large\"", "\"gigantic\"");
        let json = json.replace("\"claude\"", "\"abacus\"");
        let json = json.replace("\"never_ask\": true", "\"never_ask\": \"yes\"");
        fs::write(file, json).unwrap();
        let values = load().get().clone();
        assert_eq!((values.language, values.never_ask), (None, false));
        assert_eq!(values.text_size, TextSize::Normal);
        assert_eq!(values.new_bot, Player::default());
        assert_eq!(values.send_with, SendKey::CtrlEnter, "the rest stays");
    }

    #[test]
    fn nothing_of_one_profile_ends_up_in_another() {
        let temp = TempDir::new();
        let [first, second] = ["first", "second"].map(|name| temp.0.join(name));
        let settings = Settings::load(Some(first.clone()));
        settings.change(|values| {
            values.language = Some(Language::English);
            values.teams[0].name = "Of the first".into();
            values.folders = Some(vec![Known::new("/project".into())]);
        });
        let new = settings.get().for_new_profile();
        assert_eq!(new.language, Some(Language::English));
        assert_eq!((new.teams, new.folders), (Values::default().teams, None));

        settings.open(Some(second.clone()));
        assert_eq!(**settings.get(), Values::default());
        settings.change(|values| values.teams[0].name = "Of the second".into());
        for (dir, name) in [(first, "Of the first"), (second, "Of the second")] {
            settings.open(Some(dir));
            assert_eq!(settings.get().teams[0].name, name);
        }
    }

    #[test]
    fn does_not_overwrite_what_it_cannot_read() {
        let temp = TempDir::new();
        let file = temp.0.join(FILE);
        fs::write(&file, "{ broken").unwrap();
        let settings = Settings::load(Some(temp.0.clone()));
        assert_eq!(**settings.get(), Values::default());
        let backup = file.with_extension("broken.json");
        assert_eq!(fs::read_to_string(backup).unwrap(), "{ broken");
    }

    #[test]
    fn repairs_what_the_app_cannot_work_with() {
        let mut values = Values::default();
        values.teams[0].bots.remove(0);
        values.repair();
        assert_eq!(values.teams, Values::default().teams);
    }
}
