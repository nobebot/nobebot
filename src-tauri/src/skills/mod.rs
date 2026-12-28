//! The library of skills: instructions for bots, in folders with a `SKILL.md`. Every
//! profile has its own, in the data of the app. Nothing here touches what the engines or the
//! projects of the user have, and nothing in a skill is ever run by the app.
//!
//! A bot gets to know its skills from the app, in the same words with every engine, see
//! `orders::with_skills`. The ways of the engines are switched off, because some of them let
//! a skill run commands or loosen the rules, and each would also load what lies elsewhere.

pub mod commands;
mod folder;
mod format;
mod github;

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use serde::{Deserialize, Serialize};

use crate::{
    files,
    panel::reveal,
    team::{Bot, BotId},
};
use format::{About, FileNote, Flaw, MAIN, Package};
use github::{DOWNLOAD, Repo, Version};

const INDEX: &str = "index.json";
/// Somebody who cannot open files gets the instructions in a message. Longer ones would
/// fill the memory. Antigravity reads no more than this either.
const MAX_TEXT: usize = 24_000;
/// The same for all skills of a bot together.
const MAX_TEXTS: usize = 60_000;

/// Never used twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SkillId(pub u32);

/// Where a skill comes from. Matches `SkillSource` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    /// The user has written it here.
    Own,
    /// Copied from there.
    Folder { path: PathBuf },
    GitHub {
        #[serde(flatten)]
        repo: Repo,
        /// Exactly this one is installed.
        #[serde(flatten)]
        version: Version,
        /// The folder in the repository.
        path: String,
    },
}

/// What the author allows, as far as they say it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct License {
    /// At the top of `SKILL.md`.
    pub name: Option<String>,
    /// From a file in the skill, or in its repository.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Skill {
    id: SkillId,
    /// Every change gets a folder of its own, so there is never half of one.
    revision: u32,
    name: String,
    description: String,
    source: Source,
    #[serde(default)]
    license: License,
    files: Vec<FileNote>,
    /// The user has changed it since it was copied.
    #[serde(default)]
    is_edited: bool,
    /// Who uses it. Bots that are gone may still be here, because no other one will ever
    /// have their number.
    #[serde(default)]
    bots: Vec<BotId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Index {
    last_id: u32,
    skills: Vec<Skill>,
}

/// What went wrong. Matches `SkillProblem` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "problem", content = "flaw", rename_all = "snake_case")]
pub enum Problem {
    /// Not to a repository on GitHub.
    BadLink,
    /// Or nobody else can see it.
    NotFound,
    /// The repository has another name now.
    Moved,
    NoConnection,
    /// The repository.
    TooBig,
    /// There is none in the repository or in the folder.
    NoSkills,
    Flawed(Flaw),
    Cancelled,
    /// Something else has happened since. The user has to start again.
    Outdated,
    /// The files are not as the app has left them.
    Changed,
    Failed,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        eprintln!("could not work with a skill: {error}");
        Self::Failed
    }
}

impl From<Flaw> for Problem {
    fn from(flaw: Flaw) -> Self {
        Self::Flawed(flaw)
    }
}

/// A skill, for the bot that uses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub name: String,
    pub description: String,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// The bot opens the files in this folder.
    Folder(PathBuf),
    /// It cannot open files outside of the project, so it only gets the instructions.
    Text(String),
}

/// What a bot has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kit {
    pub skills: Vec<Given>,
    /// The names of those that somebody has changed behind the back of the app. The bot
    /// does not get them.
    pub changed: Vec<String>,
}

impl Kit {
    pub fn folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.skills.iter().filter_map(|skill| match &skill.body {
            Body::Folder(folder) => Some(folder),
            Body::Text(_) => None,
        })
    }
}

/// How much of a skill a bot gets. Matches `SkillReach` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// All of it.
    Files,
    /// Only what is in `SKILL.md`.
    Text,
    /// Nothing, because the text is too long.
    Nothing,
}

/// The skills of one profile. Copies lead to the same.
#[derive(Clone, Default)]
pub struct Library(Arc<State>);

#[derive(Default)]
struct State {
    /// Nowhere if the app saves nothing.
    dir: Option<PathBuf>,
    index: Mutex<Index>,
}

impl Library {
    pub fn open(dir: Option<PathBuf>) -> Self {
        let index = dir.as_deref().map(load).unwrap_or_default();
        Self(Arc::new(State {
            dir,
            index: Mutex::new(index),
        }))
    }

    /// Nobody but the app may change anything in there.
    pub fn dir(&self) -> Option<&Path> {
        self.0.dir.as_deref()
    }

    fn index(&self) -> MutexGuard<'_, Index> {
        self.0.index.lock().unwrap()
    }

    fn folder_of(&self, skill: &Skill) -> Option<PathBuf> {
        let name = format!("{}.{}", skill.id.0, skill.revision);
        Some(self.dir()?.join(name))
    }

    /// Changes the list, but only if it is on the disk as well.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut Index) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let dir = self.dir().ok_or(Problem::Failed)?;
        let mut index = self.index();
        let mut new = index.clone();
        let result = change(&mut new)?;
        let json = serde_json::to_vec_pretty(&new).map_err(io::Error::other)?;
        files::write(dir, INDEX, &json)?;
        *index = new;
        Ok(result)
    }

    fn find(&self, id: SkillId) -> Result<Skill, Problem> {
        let index = self.index();
        let skill = index.skills.iter().find(|skill| skill.id == id);
        skill.cloned().ok_or(Problem::Outdated)
    }

    /// Adds a skill, or puts another version in the place of `old`.
    fn put(
        &self,
        old: Option<&Skill>,
        package: &Package,
        source: Source,
        license: License,
        is_edited: bool,
    ) -> Result<SkillId, Problem> {
        let About {
            name, description, ..
        } = package.about()?;
        let result = self.change(|index| {
            let place = match old {
                // Somebody else may have changed or removed it in the meantime.
                Some(old) => {
                    let mut skills = index.skills.iter();
                    let is_it =
                        |skill: &Skill| skill.id == old.id && skill.revision == old.revision;
                    Some(skills.position(is_it).ok_or(Problem::Outdated)?)
                }
                None => None,
            };
            let id = old.map_or_else(
                || {
                    index.last_id += 1;
                    SkillId(index.last_id)
                },
                |old| old.id,
            );
            let skill = Skill {
                id,
                revision: old.map_or(1, |old| old.revision + 1),
                name,
                description,
                source,
                license,
                files: package.notes(),
                is_edited,
                bots: place.map_or(Vec::new(), |place| index.skills[place].bots.clone()),
            };
            let folder = self.folder_of(&skill).ok_or(Problem::Failed)?;
            write(&folder, package)?;
            match place {
                Some(place) => index.skills[place] = skill,
                None => index.skills.push(skill),
            }
            Ok(id)
        })?;
        if let Some(old) = old {
            self.delete_files(old);
        }
        Ok(result)
    }

    fn delete_files(&self, skill: &Skill) {
        if let Some(folder) = self.folder_of(skill)
            && let Err(error) = fs::remove_dir_all(folder)
        {
            // The next start tries again.
            eprintln!("could not remove the files of a skill: {error}");
        }
    }

    fn remove(&self, id: SkillId) -> Result<(), Problem> {
        let skill = self.find(id)?;
        self.change(|index| {
            index.skills.retain(|skill| skill.id != id);
            Ok(())
        })?;
        self.delete_files(&skill);
        Ok(())
    }

    pub fn assign(&self, id: SkillId, bot: BotId, is_on: bool) -> Result<(), Problem> {
        self.change(|index| {
            let skill = index.skills.iter_mut().find(|skill| skill.id == id);
            let bots = &mut skill.ok_or(Problem::Outdated)?.bots;
            bots.retain(|known| *known != bot);
            if is_on {
                bots.push(bot);
            }
            Ok(())
        })
    }

    /// The files, exactly as the app has written them.
    fn read(&self, skill: &Skill) -> Result<Package, Problem> {
        let package = self.read_as_it_is(skill)?;
        if package.notes() == skill.files {
            Ok(package)
        } else {
            Err(Problem::Changed)
        }
    }

    fn read_as_it_is(&self, skill: &Skill) -> Result<Package, Problem> {
        let folder = self.folder_of(skill).ok_or(Problem::Failed)?;
        let package = folder::read(&folder).map_err(|_| Problem::Changed)?;
        // On the disk, no file can be run.
        let kind = |path: &str| {
            let mut files = skill.files.iter();
            files.any(|file| file.path == path && file.kind == format::Kind::Script)
        };
        let files = package?;
        let files = files
            .files()
            .map(|(path, file)| (path.to_owned(), file.bytes.clone(), kind(path)));
        Ok(Package::new(files.collect())?)
    }

    /// What this bot has. Looks at the files each time, because a bot that never asks could
    /// have changed the instructions of all others.
    pub fn kit(&self, bot: &Bot) -> Kit {
        let skills: Vec<Skill> = {
            let index = self.index();
            let skills = index.skills.iter();
            skills
                .filter(|it| it.bots.contains(&bot.id))
                .cloned()
                .collect()
        };
        let mut kit = Kit::default();
        let mut room = MAX_TEXTS;
        for skill in skills {
            let (Ok(package), Some(folder)) = (self.read(&skill), self.folder_of(&skill)) else {
                kit.changed.push(skill.name);
                continue;
            };
            let body = match reach(bot, &package, &mut room) {
                Reach::Files => Body::Folder(folder),
                Reach::Text => Body::Text(instructions(&package)),
                Reach::Nothing => continue,
            };
            kit.skills.push(Given {
                name: reveal(&skill.name),
                description: reveal(&skill.description),
                body,
            });
        }
        kit
    }

    /// The names of the skills of a bot, for the others in its team.
    pub fn names(&self, bot: BotId) -> Vec<String> {
        let index = self.index();
        let skills = index.skills.iter();
        let skills = skills.filter(|skill| skill.bots.contains(&bot));
        skills.map(|skill| reveal(&skill.name)).collect()
    }
}

fn reach(bot: &Bot, package: &Package, room: &mut usize) -> Reach {
    if bot.permissions().read && bot.engine.opens_skills() {
        return Reach::Files;
    }
    let length = instructions(package).len();
    if length > MAX_TEXT || length > *room {
        return Reach::Nothing;
    }
    *room -= length;
    Reach::Text
}

/// What is in `SKILL.md`, with everything that nobody could see spelled out.
fn instructions(package: &Package) -> String {
    let main = package.get(MAIN).map(|file| file.bytes.as_slice());
    reveal(&String::from_utf8_lossy(main.unwrap_or_default()))
}

/// Nothing that is there can be run, and only the user can read it.
fn write(folder: &Path, package: &Package) -> io::Result<()> {
    // Left over from a time when the app could not finish.
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    for (path, file) in package.files() {
        let mut parts: Vec<&str> = path.split('/').collect();
        let name = parts.pop().unwrap_or_default();
        let place = parts
            .iter()
            .fold(folder.to_owned(), |place, part| place.join(part));
        files::write(&place, name, &file.bytes)?;
    }
    Ok(())
}

/// Also cleans up what is not in the list, but only if there is a list.
fn load(dir: &Path) -> Index {
    let file = dir.join(INDEX);
    let json = match fs::read(&file) {
        Ok(json) => json,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("could not read the list of skills: {error}");
                files::put_aside(&file);
            }
            return Index::default();
        }
    };
    let index: Index = match serde_json::from_slice(&json) {
        Ok(index) => index,
        Err(error) => {
            eprintln!("could not read the list of skills: {error}");
            files::put_aside(&file);
            // The folders are still there, so no new skill may get their names.
            return Index {
                last_id: highest(dir),
                ..Index::default()
            };
        }
    };
    let known: Vec<String> = index
        .skills
        .iter()
        .map(|skill| format!("{}.{}", skill.id.0, skill.revision))
        .collect();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let result = if name.starts_with(DOWNLOAD) {
            fs::remove_file(entry.path())
        } else if number_in(&name).is_some() && !known.contains(&name) {
            fs::remove_dir_all(entry.path())
        } else {
            continue;
        };
        if let Err(error) = result {
            eprintln!("could not clean up the skills: {error}");
        }
    }
    index
}

/// The number of the skill, if this is the name of one of our folders.
fn number_in(name: &str) -> Option<u32> {
    let (id, revision) = name.split_once('.')?;
    revision.parse::<u32>().ok()?;
    id.parse().ok()
}

fn highest(dir: &Path) -> u32 {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let numbers = entries.filter_map(|entry| number_in(&entry.file_name().to_string_lossy()));
    numbers.max().unwrap_or(0)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        agent::engine::Engine, panel::folder::tests::TempDir, skills::format::tests::package,
        team::Role,
    };

    pub fn add(library: &Library, name: &str, more: &[(&str, &str)]) -> SkillId {
        let package = package(name, more);
        let license = License::default();
        library
            .put(None, &package, Source::Own, license, false)
            .unwrap()
    }

    fn library(temp: &TempDir) -> Library {
        Library::open(Some(temp.0.join("skills")))
    }

    fn folders(temp: &TempDir) -> Vec<String> {
        let entries = fs::read_dir(temp.0.join("skills")).unwrap().flatten();
        let mut names: Vec<String> = entries
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn every_bot_gets_only_its_own_skills() {
        let temp = TempDir::new();
        let library = library(&temp);
        let (tea, coffee) = (add(&library, "tea", &[]), add(&library, "coffee", &[]));
        let [one, other] = [1, 2].map(|id| Bot::new(BotId(id), Role::Builder));
        library.assign(tea, one.id, true).unwrap();
        library.assign(tea, one.id, true).unwrap();
        library.assign(coffee, other.id, true).unwrap();
        let names = |bot: &Bot| {
            let kit = library.kit(bot);
            kit.skills
                .into_iter()
                .map(|skill| skill.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (names(&one), names(&other)),
            (vec!["tea".into()], vec!["coffee".into()])
        );
        assert_eq!(library.names(other.id), ["coffee"]);
        library.assign(tea, one.id, false).unwrap();
        library.remove(coffee).unwrap();
        assert!(names(&one).is_empty() && names(&other).is_empty());
        assert_eq!(library.assign(coffee, one.id, true), Err(Problem::Outdated));
    }

    #[test]
    fn whoever_cannot_open_files_gets_the_text() {
        let temp = TempDir::new();
        let library = library(&temp);
        let tea = add(&library, "tea", &[("more.md", "More")]);
        let mut bot = Bot::new(BotId(1), Role::Custom);
        library.assign(tea, bot.id, true).unwrap();
        let body = |bot: &Bot| library.kit(bot).skills.remove(0).body;
        for engine in Engine::ALL {
            (bot.engine, bot.may.read) = (engine, false);
            assert!(matches!(body(&bot), Body::Text(text) if text.contains("Do it.")));
            bot.may.read = true;
            let is_folder =
                matches!(body(&bot), Body::Folder(folder) if folder.join(MAIN).is_file());
            assert_eq!(is_folder, engine != Engine::Antigravity, "{engine:?}");
        }
        bot.may.read = false;
        let long = "x".repeat(MAX_TEXT);
        let long = Package::written("long", "Long", &long).unwrap();
        let long = library
            .put(None, &long, Source::Own, License::default(), false)
            .unwrap();
        library.assign(long, bot.id, true).unwrap();
        assert_eq!(library.kit(&bot).skills.len(), 1);
    }

    #[test]
    fn nobody_gets_what_was_changed_behind_the_back_of_the_app() {
        let temp = TempDir::new();
        let library = library(&temp);
        let tea = add(&library, "tea", &[("run.sh", "echo")]);
        let bot = Bot::new(BotId(1), Role::Builder);
        library.assign(tea, bot.id, true).unwrap();
        let skill = library.find(tea).unwrap();
        let folder = library.folder_of(&skill).unwrap();
        assert!(library.kit(&bot).changed.is_empty());
        let is_refused = || {
            let kit = library.kit(&bot);
            kit.skills.is_empty() && kit.changed == ["tea"]
        };
        fs::write(folder.join("new.md"), "x").unwrap();
        assert!(is_refused());
        fs::remove_file(folder.join("new.md")).unwrap();
        assert!(!is_refused());
        fs::write(folder.join("run.sh"), "echo 2").unwrap();
        assert!(is_refused());
        assert_eq!(library.read(&skill), Err(Problem::Changed));
        fs::remove_dir_all(folder).unwrap();
        assert!(is_refused());
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let temp = TempDir::new();
        let library = library(&temp);
        let tea = add(&library, "tea", &[("old.md", "x")]);
        library.assign(tea, BotId(1), true).unwrap();
        let old = library.find(tea).unwrap();
        let new = package("green tea", &[]);
        let put = || library.put(Some(&old), &new, Source::Own, License::default(), true);
        assert_eq!(put(), Ok(tea));
        let skill = library.find(tea).unwrap();
        assert_eq!((&*skill.name, skill.is_edited), ("green tea", true));
        assert_eq!(skill.bots, [BotId(1)]);
        assert_eq!(folders(&temp), ["1.2", INDEX]);
        assert_eq!(put(), Err(Problem::Outdated), "somebody was faster");
        assert_eq!(library.read(&skill).unwrap(), new);
    }

    #[test]
    fn remembers_everything_and_cleans_up() {
        let temp = TempDir::new();
        let first = library(&temp);
        let tea = add(&first, "tea", &[("a/b.md", "x")]);
        for left_over in ["1.7/x", "9.1/x", "mine/x"] {
            let file = temp.0.join("skills").join(left_over);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        fs::write(temp.0.join("skills/download-1"), "").unwrap();
        let second = library(&temp);
        assert_eq!(second.find(tea), first.find(tea));
        assert_eq!(folders(&temp), ["1.1", INDEX, "mine"]);

        // Without a list, nobody knows what the folders are.
        fs::write(temp.0.join("skills").join(INDEX), "{").unwrap();
        let third = library(&temp);
        assert_eq!(add(&third, "new", &[]), SkillId(2));
        assert_eq!(
            folders(&temp),
            ["1.1", "2.1", "index.broken.json", INDEX, "mine"]
        );
        assert!(
            Library::default()
                .put(
                    None,
                    &package("x", &[]),
                    Source::Own,
                    License::default(),
                    false
                )
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn nothing_in_a_skill_can_be_run() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new();
        let library = library(&temp);
        let tea = add(&library, "tea", &[("scripts/run.sh", "#!/bin/sh")]);
        let folder = library.folder_of(&library.find(tea).unwrap()).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder.join("scripts/run.sh")), 0o600);
        assert_eq!(mode(&folder), 0o700);
    }
}
