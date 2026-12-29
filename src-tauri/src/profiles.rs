//! Profiles: different people, or different kinds of work, in one app. Each has its
//! own teams, conversations, settings, trusted folders and statistics. The
//! providers belong to the computer, so all profiles share them.
//!
//! A profile protects nothing. It has no password, and its files are as readable as
//! before.
//!
//! The first profile keeps its files where versions without profiles had them, so
//! nothing had to be moved. The others have folders with their ID.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tauri::{
    AppHandle, State,
    ipc::{InvokeBody, Request, Response},
};

use crate::{
    agent::engine::Engine,
    files, panel, picture,
    settings::{self, Settings, Values},
    team::{self, Color, Shape},
    uuid::uuid,
};

const FILE: &str = "app.json";
/// For all but the first one.
const FOLDER: &str = "profiles";
const PICTURE: &str = "picture.png";
const TABS: &str = "tabs";
const BOARDS: &str = "boards";
const WORKTREES: &str = "worktrees";
const SKILLS: &str = "skills";
const STATS: &str = "stats.json";
/// More would only make the list hard to read.
const MAX_PROFILES: usize = 20;

/// A random UUID. It never changes, not even with the name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ProfileId(String);

impl ProfileId {
    fn new() -> io::Result<Self> {
        uuid().map(Self).map_err(io::Error::other)
    }

    /// It becomes the name of a folder, so nothing else may pass.
    fn read(text: &str) -> Option<Self> {
        let is_right = |(index, letter): (usize, char)| match index {
            8 | 13 | 18 | 23 => letter == '-',
            _ => matches!(letter, '0'..='9' | 'a'..='f'),
        };
        let is_id = text.len() == 36 && text.chars().enumerate().all(is_right);
        is_id.then(|| Self(text.to_owned()))
    }
}

impl<'de> Deserialize<'de> for ProfileId {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        Self::read(&text).ok_or_else(|| serde::de::Error::custom("not the ID of a profile"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    /// Empty until the user gives it one.
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "known_or_default")]
    pub shape: Shape,
    #[serde(default = "color", deserialize_with = "known_color")]
    pub color: Color,
    /// There is a picture to show instead of the shape.
    #[serde(default)]
    pub has_picture: bool,
    /// Its files are where versions without profiles had them.
    #[serde(default)]
    is_first: bool,
}

fn color() -> Color {
    Color::Violet
}

fn known_color<'de, D: Deserializer<'de>>(from: D) -> Result<Color, D::Error> {
    let value = Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_else(|_| color()))
}

/// What this version does not know is no reason to lose the rest.
pub fn known_or_default<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + DeserializeOwned,
{
    let value = Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

fn known_engines<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Engine>, D::Error> {
    let list = Vec::<Value>::deserialize(from)?.into_iter();
    Ok(list
        .filter_map(|engine| serde_json::from_value(engine).ok())
        .collect())
}

/// What is about this computer and not about a profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shared {
    /// There is always at least one.
    profiles: Vec<Profile>,
    current: ProfileId,
    /// Engines that the user does not want to use.
    #[serde(default, deserialize_with = "known_engines")]
    off: Vec<Engine>,
    /// Experimental engines that the user does want to use.
    #[serde(default, deserialize_with = "known_engines")]
    on: Vec<Engine>,
    /// The user has seen the window for the first start.
    #[serde(default = "yes")]
    pub was_welcomed: bool,
    /// Whether the app asks GitHub for new versions of itself on its own.
    #[serde(default = "yes")]
    pub looks_for_updates: bool,
}

fn yes() -> bool {
    true
}

/// The same from the settings of versions without profiles.
#[derive(Deserialize)]
struct Before {
    #[serde(default, deserialize_with = "known_engines")]
    off: Vec<Engine>,
    #[serde(default, deserialize_with = "known_engines")]
    on: Vec<Engine>,
    #[serde(default = "yes")]
    was_welcomed: bool,
}

impl Shared {
    /// Whether the user wants to use the engine.
    pub fn is_on(&self, engine: Engine) -> bool {
        if engine.is_experimental() {
            self.on.contains(&engine)
        } else {
            !self.off.contains(&engine)
        }
    }

    pub fn switch(&mut self, engine: Engine, enabled: bool) {
        let (list, belongs) = if engine.is_experimental() {
            (&mut self.on, enabled)
        } else {
            (&mut self.off, !enabled)
        };
        list.retain(|known| *known != engine);
        if belongs {
            list.push(engine);
        }
    }

    pub fn current(&self) -> &Profile {
        self.find(&self.current).unwrap_or(&self.profiles[0])
    }

    fn find(&self, id: &ProfileId) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.id == *id)
    }

    fn find_mut(&mut self, id: &ProfileId) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|profile| profile.id == *id)
    }

    /// Whether the app can work with what somebody may have edited.
    fn is_valid(&self) -> bool {
        let ids = || self.profiles.iter().map(|profile| &profile.id);
        let is_single = |id| ids().filter(|other| *other == id).count() == 1;
        let first = self.profiles.iter().filter(|profile| profile.is_first);
        !self.profiles.is_empty() && ids().all(is_single) && first.count() <= 1
    }
}

/// The folders of the app.
#[derive(Clone)]
pub struct Dirs {
    /// For settings.
    pub config: PathBuf,
    /// For everything else.
    pub data: PathBuf,
}

/// Where the files of a profile are. Nowhere if the app saves nothing.
#[derive(Clone, Default)]
pub struct Place(Option<Dirs>);

impl Place {
    #[cfg(test)]
    pub fn at(dirs: Dirs) -> Self {
        Self(Some(dirs))
    }

    pub fn settings(&self) -> Option<PathBuf> {
        self.0.as_ref().map(|dirs| dirs.config.clone())
    }

    pub fn tabs(&self) -> Option<PathBuf> {
        self.0.as_ref().map(|dirs| dirs.data.join(TABS))
    }

    pub fn boards(&self) -> Option<PathBuf> {
        self.0.as_ref().map(|dirs| dirs.data.join(BOARDS))
    }

    /// Where the cards of the boards are worked on.
    pub fn worktrees(&self) -> Option<PathBuf> {
        self.0.as_ref().map(|dirs| dirs.data.join(WORKTREES))
    }

    pub fn skills(&self) -> Option<PathBuf> {
        self.0.as_ref().map(|dirs| dirs.data.join(SKILLS))
    }

    /// The folder and the name of the file.
    pub fn stats(&self) -> Option<(PathBuf, &'static str)> {
        self.0.as_ref().map(|dirs| (dirs.data.clone(), STATS))
    }
}

pub struct Profiles {
    dirs: Option<Dirs>,
    shared: Mutex<Shared>,
    /// Those that were open since the start of the app.
    opened: Mutex<Vec<ProfileId>>,
}

impl Profiles {
    /// Without folders, the app neither knows nor saves anything.
    pub fn load(dirs: Option<Dirs>) -> io::Result<Self> {
        let known = dirs.as_ref().and_then(|dirs| read(&dirs.config));
        let is_new = known.is_none();
        let shared = match known {
            Some(shared) => shared,
            None => look_around(dirs.as_ref())?,
        };
        let profiles = Self {
            dirs,
            shared: Mutex::new(shared),
            opened: Mutex::default(),
        };
        if is_new {
            // From now on, the ID stays.
            profiles.change(|_| ());
        }
        Ok(profiles)
    }

    pub fn get(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut Shared) -> T) -> T {
        let mut shared = self.get();
        let result = change(&mut shared);
        if let Some(dirs) = &self.dirs
            && let Err(error) = write(&dirs.config, &shared)
        {
            eprintln!("could not save the profiles: {error}");
        }
        result
    }

    /// `None` if there is no such profile.
    pub fn place(&self, id: &ProfileId) -> Option<Place> {
        let is_first = self.get().find(id)?.is_first;
        Some(Place(self.dirs.as_ref().map(|dirs| {
            if is_first {
                return dirs.clone();
            }
            let inner = |dir: &Path| dir.join(FOLDER).join(&id.0);
            Dirs {
                config: inner(&dirs.config),
                data: inner(&dirs.data),
            }
        })))
    }

    pub fn current_place(&self) -> Place {
        let id = self.get().current().id.clone();
        self.place(&id).unwrap_or_default()
    }

    /// Whether the current one is opened for the first time since the start of the
    /// app.
    pub fn is_first_visit(&self) -> bool {
        let id = self.get().current().id.clone();
        let mut opened = self.opened.lock().unwrap();
        let is_first = !opened.contains(&id);
        if is_first {
            opened.push(id);
        }
        is_first
    }

    /// The panel has to follow, see `panel::switch_profile`.
    pub fn select(&self, id: &ProfileId) {
        self.change(|shared| shared.current = id.clone());
    }

    fn create(&self, name: &str, look: Look, values: &Values) -> Result<ProfileView, Problem> {
        if self.get().profiles.len() >= MAX_PROFILES {
            return Err(Problem::TooMany);
        }
        let profile = Profile {
            id: ProfileId::new().map_err(|_| Problem::Failed)?,
            name: team::clean(name),
            shape: look.shape,
            color: look.color,
            has_picture: false,
            is_first: false,
        };
        let id = profile.id.clone();
        self.change(|shared| shared.profiles.push(profile));
        // With files from the beginning, it is found again whatever happens to the list.
        if let Some(dir) = self.place(&id).unwrap_or_default().settings()
            && let Err(error) = settings::write(&dir, values)
        {
            eprintln!("could not create a profile: {error}");
            self.change(|shared| shared.profiles.retain(|profile| profile.id != id));
            return Err(Problem::Failed);
        }
        let shared = self.get();
        Ok(view(&shared, shared.find(&id).expect("just added")))
    }

    /// Deletes everything that belongs to it. Not possible for the one in use.
    fn remove(&self, id: &ProfileId) -> Result<(), Problem> {
        if self.get().current().id == *id {
            return Err(Problem::InUse);
        }
        let place = self.place(id).ok_or(Problem::Failed)?;
        // First the list, because a profile without some of its files would be worse.
        self.change(|shared| shared.profiles.retain(|profile| profile.id != *id));
        let Some(Dirs { config, data }) = place.0 else {
            return Ok(());
        };
        // Only what is its own, because the first one shares its folders.
        let files = [
            config.join(settings::FILE),
            data.join(STATS),
            data.join(PICTURE),
        ];
        let mut errors: Vec<io::Error> = files
            .iter()
            .filter_map(|file| fs::remove_file(file).err())
            .collect();
        // The branches of the cards stay in the repositories.
        for folder in [TABS, BOARDS, WORKTREES, SKILLS] {
            errors.extend(fs::remove_dir_all(data.join(folder)).err());
        }
        for dir in [&config, &data] {
            if dir.parent().is_some_and(|parent| parent.ends_with(FOLDER)) {
                errors.extend(fs::remove_dir_all(dir).err());
            }
        }
        errors.retain(|error| error.kind() != io::ErrorKind::NotFound);
        for error in &errors {
            eprintln!("could not remove a part of a profile: {error}");
        }
        errors.is_empty().then_some(()).ok_or(Problem::Failed)
    }

    fn set_picture(&self, picture: Option<&[u8]>) -> Result<(), Problem> {
        let id = self.get().current().id.clone();
        if let Some(dirs) = self.current_place().0 {
            match picture {
                Some(picture) => files::write(&dirs.data, PICTURE, picture),
                None => fs::remove_file(dirs.data.join(PICTURE)).or_else(|error| {
                    let is_gone = error.kind() == io::ErrorKind::NotFound;
                    if is_gone { Ok(()) } else { Err(error) }
                }),
            }
            .map_err(|error| {
                eprintln!("could not save the picture: {error}");
                Problem::Failed
            })?;
        }
        self.change(|shared| {
            if let Some(profile) = shared.find_mut(&id) {
                profile.has_picture = picture.is_some();
            }
        });
        Ok(())
    }
}

fn read(dir: &Path) -> Option<Shared> {
    let file = dir.join(FILE);
    let json = match fs::read(&file) {
        Ok(json) => json,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            eprintln!("could not read the profiles: {error}");
            files::put_aside(&file);
            return None;
        }
    };
    match serde_json::from_slice::<Shared>(&json) {
        Ok(shared) if shared.is_valid() => Some(shared),
        result => {
            let error = result.err().map(|error| error.to_string());
            eprintln!(
                "could not read the profiles: {}",
                error.unwrap_or_else(|| "they contradict each other".into())
            );
            files::put_aside(&file);
            None
        }
    }
}

fn write(dir: &Path, shared: &Shared) -> io::Result<()> {
    files::write(dir, FILE, &serde_json::to_vec_pretty(shared)?)
}

/// Finds the profiles by their files, because there is no list. Usually there is only
/// what a version without profiles has left, or nothing at all.
fn look_around(dirs: Option<&Dirs>) -> io::Result<Shared> {
    let before = dirs.map(|dirs| fs::read(dirs.config.join(settings::FILE)));
    let before = before.and_then(Result::ok);
    let mut profiles = Vec::new();
    if let Some(dirs) = dirs {
        for dir in [&dirs.config, &dirs.data] {
            let entries = fs::read_dir(dir.join(FOLDER)).into_iter().flatten();
            for entry in entries.flatten() {
                let id = entry.file_name().to_str().and_then(ProfileId::read);
                let Some(id) = id.filter(|_| entry.path().is_dir()) else {
                    continue;
                };
                if !profiles.iter().any(|known: &Profile| known.id == id) {
                    profiles.push(Profile {
                        has_picture: dirs.data.join(FOLDER).join(&id.0).join(PICTURE).exists(),
                        ..profile(id, false)
                    });
                }
            }
        }
    }
    profiles.sort_by(|a, b| a.id.0.cmp(&b.id.0));
    let has_first = |dirs: &Dirs| before.is_some() || dirs.data.join(TABS).exists();
    if profiles.is_empty() || dirs.is_some_and(has_first) {
        let has_picture = dirs.is_some_and(|dirs| dirs.data.join(PICTURE).exists());
        let first = Profile {
            has_picture,
            ..profile(ProfileId::new()?, true)
        };
        profiles.insert(0, first);
    }
    // Their names were in the list, so number them.
    for (index, profile) in profiles.iter_mut().enumerate().skip(1) {
        profile.name = format!("NobeBot {}", index + 1);
    }
    let before = before.and_then(|json| serde_json::from_slice::<Before>(&json).ok());
    let before = before.unwrap_or(Before {
        off: Vec::new(),
        on: Vec::new(),
        was_welcomed: false,
    });
    Ok(Shared {
        current: profiles[0].id.clone(),
        profiles,
        off: before.off,
        on: before.on,
        was_welcomed: before.was_welcomed,
        looks_for_updates: true,
    })
}

fn profile(id: ProfileId, is_first: bool) -> Profile {
    Profile {
        id,
        name: String::new(),
        // Not like the boss of the standard team.
        shape: Shape::Cloud,
        color: Color::Azure,
        has_picture: false,
        is_first,
    }
}

/// Names match `ProfileProblem` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// Bots are working.
    Busy,
    /// It is the current one.
    InUse,
    TooMany,
    /// Not a picture that we can use.
    BadPicture,
    Failed,
}

/// Matches `Profile` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProfileView {
    id: ProfileId,
    name: String,
    shape: Shape,
    color: Color,
    has_picture: bool,
    is_first: bool,
    is_current: bool,
}

fn view(shared: &Shared, profile: &Profile) -> ProfileView {
    ProfileView {
        id: profile.id.clone(),
        name: profile.name.clone(),
        shape: profile.shape,
        color: profile.color,
        has_picture: profile.has_picture,
        is_first: profile.is_first,
        is_current: profile.id == shared.current().id,
    }
}

pub fn current_view(profiles: &Profiles) -> ProfileView {
    let shared = profiles.get();
    view(&shared, shared.current())
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Look {
    shape: Shape,
    color: Color,
}

#[tauri::command]
pub fn profiles(profiles: State<'_, Profiles>) -> Vec<ProfileView> {
    let shared = profiles.get();
    let all = shared.profiles.iter();
    all.map(|profile| view(&shared, profile)).collect()
}

/// It starts empty, but speaks the language that the user reads now.
#[tauri::command(async)]
pub fn create_profile(
    name: String,
    look: Look,
    profiles: State<'_, Profiles>,
    settings: State<'_, Settings>,
) -> Result<ProfileView, Problem> {
    let values = settings.get().for_new_profile();
    profiles.create(&name, look, &values)
}

/// Changes the current one. Returns it, because not everything can be in a name.
#[tauri::command]
pub fn change_profile(name: String, look: Look, profiles: State<'_, Profiles>) -> ProfileView {
    profiles.change(|shared| {
        let id = shared.current().id.clone();
        if let Some(profile) = shared.find_mut(&id) {
            profile.name = team::clean(&name);
            profile.shape = look.shape;
            profile.color = look.color;
        }
    });
    current_view(&profiles)
}

/// Nothing happens to the files that the bots have worked on. Returns after the
/// conversations are gone.
#[tauri::command(async)]
pub fn remove_profile(
    id: ProfileId,
    profiles: State<'_, Profiles>,
    app: AppHandle,
) -> Result<(), Problem> {
    let tabs = profiles.place(&id).and_then(|place| place.tabs());
    let sessions = panel::sessions_in(tabs);
    profiles.remove(&id)?;
    panel::forget_sessions(&app, sessions);
    Ok(())
}

/// Gives the current profile a picture. The panel has already made it small.
#[tauri::command(async)]
pub fn set_picture(request: Request<'_>, profiles: State<'_, Profiles>) -> Result<(), Problem> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(Problem::BadPicture);
    };
    let picture = picture::without_metadata(bytes).ok_or(Problem::BadPicture)?;
    profiles.set_picture(Some(&picture))
}

#[tauri::command(async)]
pub fn remove_picture(profiles: State<'_, Profiles>) -> Result<(), Problem> {
    profiles.set_picture(None)
}

/// Empty if there is none.
#[tauri::command(async)]
pub fn profile_picture(id: ProfileId, profiles: State<'_, Profiles>) -> Response {
    let dirs = profiles.place(&id).and_then(|place| place.0);
    let picture = dirs.and_then(|dirs| fs::read(dirs.data.join(PICTURE)).ok());
    Response::new(picture.unwrap_or_default())
}

#[cfg(test)]
#[path = "profiles_tests.rs"]
mod tests;
