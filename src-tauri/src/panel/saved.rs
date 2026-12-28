//! The tabs on the disk: every tab is a file of its own, which only the user can
//! read. Keys and passwords are hidden, see `secrets`. What the files of the
//! project contain, what commands have printed, and what can be undone are not
//! saved at all.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{chat::Room, view::Item};
use crate::{
    agent::engine::Engine,
    files,
    team::{Bot, BotId, TabId, TeamId},
};

/// What a tab needs to go on after a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub id: TabId,
    pub team: TeamId,
    /// Empty until the user gives it one.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub folder: Option<PathBuf>,
    /// The sessions have the rules for a folder where nobody may change anything.
    #[serde(default)]
    pub only_reads: bool,
    /// The conversation that the user looks at.
    #[serde(default)]
    pub shown: Room,
    #[serde(default)]
    pub talks: Vec<SavedTalk>,
    #[serde(default)]
    pub former: Vec<Bot>,
    #[serde(default)]
    pub members: Vec<SavedMember>,
    /// A fingerprint of who the boss thinks is in the team.
    #[serde(default)]
    pub announced: Option<String>,
    #[serde(default)]
    pub visited: Vec<BotId>,
    #[serde(default)]
    pub interrupted: Option<BotId>,
    #[serde(default)]
    pub unread: Option<String>,
    /// Somebody was in the middle of something.
    #[serde(default)]
    pub working: Option<Working>,
}

impl Saved {
    /// Whether anybody would miss it.
    pub fn is_empty(&self) -> bool {
        self.name.is_empty() && self.talks.is_empty()
    }

    /// What the engines remember about it.
    pub fn sessions(&self) -> Vec<(Engine, String)> {
        let members = self.members.iter();
        members
            .map(|member| (member.engine, member.session.clone()))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTalk {
    /// `None` for the whole team.
    pub bot: Room,
    #[serde(default)]
    pub news: bool,
    pub items: Vec<Item>,
}

/// The session of one bot. The engine keeps the memory itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedMember {
    pub bot: BotId,
    pub engine: Engine,
    pub session: String,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub default_effort: Option<String>,
    #[serde(default)]
    pub introduced: bool,
    /// A fingerprint of what the bot knows about its skills.
    #[serde(default)]
    pub skills: Option<String>,
    #[serde(default)]
    pub undone: Vec<PathBuf>,
    /// What the engine has counted for the whole session. Only the adapter of the engine
    /// knows what is in it.
    #[serde(default)]
    pub spent: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Working {
    pub talk: Room,
    pub bot: BotId,
}

/// The folder with the files.
pub struct Store {
    /// `None` if there is no place to save to.
    dir: Option<PathBuf>,
    /// What was written last, to do nothing if it is still the same.
    written: HashMap<TabId, u64>,
}

impl Store {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            written: HashMap::new(),
        }
    }

    /// The oldest one first.
    pub fn load(&self) -> Vec<Saved> {
        let Some(files) = self.dir.as_ref().and_then(|dir| fs::read_dir(dir).ok()) else {
            return Vec::new();
        };
        let files = files.flatten().map(|entry| entry.path());
        let mut tabs: Vec<Saved> = files.filter_map(|file| read(&file)).collect();
        tabs.sort_by_key(|tab| tab.id.0);
        tabs
    }

    pub fn save(&mut self, tab: &Saved) {
        let Some(dir) = &self.dir else {
            return;
        };
        let json = match serde_json::to_vec(tab) {
            Ok(json) => json,
            Err(error) => return eprintln!("could not save a tab: {error}"),
        };
        let mut hasher = DefaultHasher::new();
        json.hash(&mut hasher);
        let print = hasher.finish();
        if self.written.get(&tab.id) == Some(&print) {
            return;
        }
        match files::write(dir, &name(tab.id), &json) {
            Ok(()) => {
                self.written.insert(tab.id, print);
            }
            Err(error) => eprintln!("could not save a tab: {error}"),
        }
    }

    pub fn remove(&mut self, tab: TabId) {
        self.written.remove(&tab);
        if let Some(dir) = &self.dir
            && let Err(error) = fs::remove_file(dir.join(name(tab)))
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("could not remove a tab: {error}");
        }
    }
}

fn name(tab: TabId) -> String {
    format!("{}.json", tab.0)
}

fn read(path: &Path) -> Option<Saved> {
    let id = path.file_stem()?.to_str()?.parse().ok().map(TabId)?;
    if path.extension()? != "json" {
        return None;
    }
    let parsed: Result<Saved, _> = serde_json::from_slice(&fs::read(path).ok()?);
    match parsed {
        Ok(tab) if tab.id == id => Some(tab),
        Ok(_) => None,
        Err(error) => {
            // Something of it may still be useful to the user.
            eprintln!("could not read a tab: {error}");
            files::put_aside(path);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn tab(id: u32) -> Saved {
        let json = format!(r#"{{"id":{id},"team":1,"name":"Tab {id}"}}"#);
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn every_tab_is_a_private_file() {
        let temp = TempDir::new();
        let dir = temp.0.join("tabs");
        let mut store = Store::new(Some(dir.clone()));
        assert!(store.load().is_empty());
        for id in [10, 9] {
            store.save(&tab(id));
        }
        assert_eq!(store.load(), [tab(9), tab(10)]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&dir), mode(&dir.join("9.json"))), (0o700, 0o600));
        }
        store.remove(TabId(9));
        store.remove(TabId(9));
        assert_eq!(store.load(), [tab(10)]);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn a_broken_file_does_not_hide_the_others() {
        let temp = TempDir::new();
        let mut store = Store::new(Some(temp.0.clone()));
        store.save(&tab(1));
        fs::write(temp.0.join("2.json"), "{").unwrap();
        fs::write(temp.0.join("notes.txt"), "").unwrap();
        assert_eq!(store.load(), [tab(1)]);
        assert!(temp.0.join("2.broken.json").exists());
        assert_eq!(store.load(), [tab(1)]);
    }
}
