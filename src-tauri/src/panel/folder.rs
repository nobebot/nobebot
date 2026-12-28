//! The folder that the agent works in.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex, MutexGuard},
};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::git_programs;
use crate::agent::engine::Engine;

/// What the user has decided about the bots in a folder. It never gives a bot more than
/// its role does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// They work, and ask as usual.
    #[default]
    Normal,
    /// Nobody changes anything there, or runs commands.
    ReadOnly,
    /// Nobody starts there.
    Closed,
    /// They work, and never ask.
    Unasked,
}

impl Access {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "normal" => Some(Self::Normal),
            "read_only" => Some(Self::ReadOnly),
            "closed" => Some(Self::Closed),
            "unasked" => Some(Self::Unasked),
            _ => None,
        }
    }

    /// These two hold whatever else the user has switched on.
    pub fn is_block(self) -> bool {
        matches!(self, Self::ReadOnly | Self::Closed)
    }
}

/// From the settings, which somebody may have edited, or a newer version. It was not the
/// usual, so nobody starts there until the user has decided again.
impl<'de> Deserialize<'de> for Access {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = Value::deserialize(deserializer)?;
        let access = name.as_str().and_then(Self::from_name);
        Ok(access.unwrap_or(Self::Closed))
    }
}

/// A folder that the user has closed for changes, or altogether.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// After following links, if it is there.
    pub folder: PathBuf,
    /// One of the two blocks.
    pub access: Access,
}

/// What holds in a folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    pub access: Access,
    /// The folder that the user has decided about, if it is another one.
    pub because_of: Option<PathBuf>,
}

/// A folder that the user has connected at some time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub path: PathBuf,
    /// Where the folder really was when the user trusted it. A link can lead to
    /// another place later, and nobody has agreed to that.
    #[serde(default)]
    pub trusted: Option<PathBuf>,
    /// The user wants to work here even though git cannot help.
    #[serde(default)]
    pub without_git: bool,
    #[serde(default)]
    pub access: Access,
}

impl Known {
    /// Nobody has agreed to anything here.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            trusted: None,
            without_git: false,
            access: Access::Normal,
        }
    }
}

/// More would only make the list hard to read.
const MAX_KNOWN: usize = 50;

/// The folders that the user has connected, and what they have agreed to there.
#[derive(Clone, Debug, Default)]
pub struct Trust(Arc<Mutex<Agreed>>);

#[derive(Debug, Default)]
struct Agreed {
    /// The user does not want to be asked anywhere.
    never_asks: bool,
    /// The last one that was chosen comes first.
    folders: Vec<Known>,
    /// Since the start of the app, although they run programs without asking.
    programs: Vec<PathBuf>,
    /// What the user was asked last.
    asked: Option<Asked>,
    /// Where the cards of the board are worked on.
    copies: Vec<Copy>,
    last_question: u32,
}

/// A worktree that the app has made of a repository, for one card of the board. Whoever
/// trusts the folder that it comes from trusts it as well, but only as long as they do,
/// and nothing else about it.
#[derive(Clone, Debug)]
struct Copy {
    /// The folder where the bots work, after following links.
    real: PathBuf,
    folder: PathBuf,
    /// The folder of the user that this is a copy of.
    source: PathBuf,
    /// The roots of both.
    root: PathBuf,
    source_root: PathBuf,
}

/// Exactly what the user sees when they decide. It may change on the disk before
/// they answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub id: u32,
    pub path: PathBuf,
    /// Where it is, after following links.
    pub real: PathBuf,
    pub git: bool,
    pub programs: Vec<PathBuf>,
    /// Settings of the repository with which git runs programs.
    pub git_programs: Vec<String>,
    /// This is only about something new in a folder that they trust.
    pub is_trusted: bool,
}

impl Trust {
    pub fn new(folders: Vec<Known>) -> Self {
        Self(Arc::new(Mutex::new(Agreed {
            folders,
            ..Agreed::default()
        })))
    }

    fn agreed(&self) -> MutexGuard<'_, Agreed> {
        self.0.lock().unwrap()
    }

    pub fn folders(&self) -> Vec<Known> {
        self.agreed().folders.clone()
    }

    /// Takes effect with the next thing that a bot wants to do.
    pub fn never_ask(&self, is_on: bool) {
        self.agreed().never_asks = is_on;
    }

    /// Whether the bots ask in this folder at all.
    pub fn asks_in(&self, folder: &Path) -> bool {
        let never_asks = self.agreed().never_asks;
        !never_asks && self.rule(folder).access != Access::Unasked
    }

    /// Only for folders in the list. Answers whether it is there.
    pub fn set_access(&self, path: &Path, access: Access) -> bool {
        let folders = &mut self.agreed().folders;
        let known = folders.iter_mut().find(|known| known.path == path);
        known.map(|known| known.access = access).is_some()
    }

    /// What holds in a folder. A block also holds for everything in the blocked folder. It
    /// holds for the folders around it as well, because whoever works there could get into
    /// it, and nobody could prevent that. Everything else is only for exactly one folder.
    pub fn rule(&self, folder: &Path) -> Rule {
        let copy = self.copy(folder);
        let folder = copy.as_ref().map_or(folder, |copy| &copy.source);
        let agreed = self.agreed();
        let own = agreed.folders.iter().find(|known| known.path == folder);
        let own = own.map_or(Access::Normal, |known| known.access);
        // One that can be reached with a link is the same.
        let real = real(folder);
        let near = agreed.folders.iter().filter(|known| {
            let other = self::real(&known.path);
            known.access.is_block() && (other.starts_with(&real) || real.starts_with(&other))
        });
        // Nothing is stricter than no access, and the folder itself comes first.
        let strictest = near.max_by_key(|known| {
            let is_closed = known.access == Access::Closed;
            (is_closed, known.path == folder)
        });
        match strictest {
            Some(known) => Rule {
                access: known.access,
                because_of: (known.path != folder).then(|| known.path.clone()),
            },
            None => Rule {
                access: own,
                because_of: None,
            },
        }
    }

    pub fn blocks(&self) -> Vec<Block> {
        let agreed = self.agreed();
        let blocked = agreed
            .folders
            .iter()
            .filter(|known| known.access.is_block());
        let blocks = blocked.map(|known| Block {
            folder: real(&known.path),
            access: known.access,
        });
        blocks.collect()
    }

    /// The app has made a worktree for a card. The folder of the user is `source`, and the
    /// roots are those of the worktree and of the repository.
    pub fn add_copy(&self, folder: &Path, source: &Path, root: &Path, source_root: &Path) {
        let Ok(real) = folder.canonicalize() else {
            return;
        };
        let copies = &mut self.agreed().copies;
        copies.retain(|copy| copy.folder != folder);
        copies.push(Copy {
            real,
            folder: folder.into(),
            source: source.into(),
            root: root.into(),
            source_root: source_root.into(),
        });
    }

    fn copy(&self, folder: &Path) -> Option<Copy> {
        let agreed = self.agreed();
        let mut copies = agreed.copies.iter();
        copies.find(|copy| copy.folder == folder).cloned()
    }

    /// The user has chosen it, so it comes first in the list.
    pub fn remember(&self, path: &Path) {
        let folders = &mut self.agreed().folders;
        match folders.iter().position(|known| known.path == path) {
            Some(index) => folders[..=index].rotate_right(1),
            None => folders.insert(0, Known::new(path.into())),
        }
        // A folder that the user has closed stays closed.
        while folders.len() > MAX_KNOWN {
            let old = |known: &Known| !known.access.is_block();
            match folders[1..].iter().rposition(old) {
                Some(index) => folders.remove(index + 1),
                None => break,
            };
        }
    }

    /// Nothing happens to the folder itself.
    pub fn forget(&self, path: &Path) {
        // They may lie outside of it.
        let programs = Engine::ALL.map(|engine| engine.programs_in(path)).concat();
        let mut agreed = self.agreed();
        agreed.folders.retain(|known| known.path != path);
        agreed.programs.retain(|file| !programs.contains(file));
    }

    /// What the user has to decide before these engines can work here, if anything.
    /// Fails if the folder is not there.
    pub fn ask(&self, path: &Path, engines: &[Engine]) -> io::Result<Option<Asked>> {
        let real = path.canonicalize()?;
        let git = has_git(path);
        let is_trusted = self.is_agreed_to(path);
        let mut programs = programs_in(path, engines);
        // Somebody who decides about the folder should see all of them.
        programs.retain(|file| !is_trusted || !self.covers(file));
        if is_trusted && (git || self.accepts_no_git(path)) && programs.is_empty() {
            return Ok(None);
        }
        // They are only about the decision to trust the folder.
        let git_programs = if is_trusted {
            Vec::new()
        } else {
            git_programs::settings(path)
        };
        let mut agreed = self.agreed();
        agreed.last_question += 1;
        let asked = Asked {
            id: agreed.last_question,
            path: path.to_owned(),
            real,
            git,
            programs,
            git_programs,
            is_trusted,
        };
        agreed.asked = Some(asked.clone());
        Ok(Some(asked))
    }

    /// The user has agreed to what they were asked. Returns the folder.
    pub fn agree(&self, id: u32) -> Option<PathBuf> {
        let asked = self.agreed().asked.take_if(|asked| asked.id == id)?;
        if self.copy(&asked.path).is_some() {
            // Only about its programs. It is no folder of the user.
            let is_trusted = self.is_agreed_to(&asked.path);
            self.agreed().programs.extend(asked.programs);
            return is_trusted.then_some(asked.path);
        }
        self.remember(&asked.path);
        let mut agreed = self.agreed();
        let known = agreed.folders.first_mut()?;
        known.trusted = Some(asked.real);
        known.without_git |= !asked.git;
        agreed.programs.extend(asked.programs);
        Some(asked.path)
    }

    /// Whether bots may start in this folder at all.
    pub fn trusts(&self, path: &Path) -> bool {
        self.is_agreed_to(path) && self.rule(path).access != Access::Closed
    }

    /// Whether the user trusts exactly this folder, and not only one around it.
    pub fn is_agreed_to(&self, path: &Path) -> bool {
        if let Some(copy) = self.copy(path) {
            let is_same = path.canonicalize().is_ok_and(|now| now == copy.real);
            return is_same && self.is_agreed_to(&copy.source);
        }
        let real = {
            let agreed = self.agreed();
            let known = agreed.folders.iter().find(|known| known.path == path);
            known.and_then(|known| known.trusted.clone())
        };
        real.is_some_and(|real| path.canonicalize().is_ok_and(|now| now == real))
    }

    fn accepts_no_git(&self, path: &Path) -> bool {
        let agreed = self.agreed();
        let mut folders = agreed.folders.iter();
        folders.any(|known| known.path == path && known.without_git)
    }

    fn covers(&self, file: &PathBuf) -> bool {
        let agreed = self.agreed();
        // A worktree has the same files as its repository. The user does not have to
        // agree to the same thing twice, but to everything that is different.
        let original = agreed.copies.iter().find_map(|copy| {
            let inner = file.strip_prefix(&copy.root).ok()?;
            Some(copy.source_root.join(inner))
        });
        agreed.programs.contains(file)
            || original.is_some_and(|original| {
                agreed.programs.contains(&original) && is_same(file, &original)
            })
    }

    /// Whether the engine may be started in this folder.
    pub fn allows(&self, engine: Engine, folder: &Path) -> bool {
        let programs = engine.programs_in(folder);
        self.trusts(folder) && programs.iter().all(|file| self.covers(file))
    }
}

/// Without links. What is not there yet belongs to the folder that is.
fn real(path: &Path) -> PathBuf {
    let mut above = path.ancestors();
    let found = above.find_map(|folder| Some((folder, folder.canonicalize().ok()?)));
    match found {
        // An empty rest would leave a separator at the end.
        Some((folder, real)) if folder != path => path
            .strip_prefix(folder)
            .map_or(path.into(), |rest| real.join(rest)),
        Some((_, real)) => real,
        None => path.into(),
    }
}

/// Whether two files, or everything in two folders, are the same. In doubt they are
/// not.
fn is_same(one: &Path, other: &Path) -> bool {
    /// Nobody writes that much for an engine.
    const MAX_SIZE: u64 = 1024 * 1024;
    const MAX_ENTRIES: usize = 200;
    let kind = |path: &Path| path.symlink_metadata();
    let (Ok(a), Ok(b)) = (kind(one), kind(other)) else {
        return false;
    };
    if a.is_file() && b.is_file() {
        let is_small = a.len() == b.len() && a.len() <= MAX_SIZE;
        return is_small
            && fs::read(one)
                .ok()
                .is_some_and(|it| fs::read(other).ok() == Some(it));
    }
    let names = |folder: &Path| {
        let entries = fs::read_dir(folder).ok()?;
        let names: io::Result<Vec<_>> = entries
            .take(MAX_ENTRIES)
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect();
        let mut names = names.ok().filter(|names| names.len() < MAX_ENTRIES)?;
        names.sort();
        Some(names)
    };
    // Links could lead to different places.
    a.is_dir()
        && b.is_dir()
        && names(one).is_some_and(|all| {
            names(other).as_ref() == Some(&all)
                && all
                    .iter()
                    .all(|name| is_same(&one.join(name), &other.join(name)))
        })
}

pub struct Folder {
    pub path: PathBuf,
    /// It may be gone, or on a drive that is not connected.
    pub exists: bool,
    /// Whether git can undo what the agent does here.
    pub git: bool,
    /// Files with which the project makes the engines run programs.
    programs: Vec<PathBuf>,
    trust: Trust,
}

impl Folder {
    pub fn new(path: PathBuf, trust: Trust) -> Self {
        let git = has_git(&path);
        Self {
            exists: path.is_dir(),
            path,
            git,
            programs: Vec::new(),
            trust,
        }
    }

    /// Looks again, because the user may have set up git in the meantime.
    pub fn refresh(&mut self) {
        self.exists = self.path.is_dir();
        self.git = has_git(&self.path);
    }

    /// Only looks for what these engines run.
    pub fn look_for_programs(&mut self, engines: &[Engine]) {
        self.programs = programs_in(&self.path, engines);
    }

    /// Programs that the user has not agreed to yet.
    pub fn new_programs(&self) -> impl Iterator<Item = &Path> {
        let new = |file: &&PathBuf| !self.trust.covers(file);
        self.programs.iter().filter(new).map(PathBuf::as_path)
    }

    /// Whether an engine may be started here.
    pub fn is_trusted(&self) -> bool {
        self.trust.trusts(&self.path) && self.new_programs().next().is_none()
    }

    /// Whether the user has decided everything, so that the team can work here.
    pub fn is_ready(&self) -> bool {
        (self.git || self.trust.accepts_no_git(&self.path)) && self.is_trusted()
    }

    pub fn rule(&self) -> Rule {
        self.trust.rule(&self.path)
    }

    pub fn display(&self) -> String {
        display(&self.path)
    }
}

/// The path in the form people know it, such as `~/projects/app`.
pub fn display(path: &Path) -> String {
    let home = env::home_dir().filter(|home| home.parent().is_some());
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

fn programs_in(folder: &Path, engines: &[Engine]) -> Vec<PathBuf> {
    let programs = engines.iter().map(|engine| engine.programs_in(folder));
    programs.collect::<Vec<_>>().concat()
}

/// Runs git in the folder.
pub fn git(folder: &Path, args: &[&str]) -> io::Result<Output> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(folder)
        // The project could name a program here that git would run.
        .args(["-c", "core.fsmonitor=false"])
        // A bot may write files that make a folder look like a repository, with settings
        // that name programs. Only a real one with `.git` counts. Needs git 2.38.
        .args(["-c", "safe.bareRepository=explicit"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.output()
}

/// Whether the folder is in a git repository that does not ignore it.
pub fn has_git(folder: &Path) -> bool {
    let git = |args: &[&str]| git(folder, args);
    let inside = git(&["rev-parse", "--is-inside-work-tree"])
        .is_ok_and(|output| output.stdout.trim_ascii() == b"true");
    // Exits with 0 when the folder is ignored, and with 1 when it is not.
    inside && git(&["check-ignore", "-q", "."]).is_ok_and(|output| output.status.code() == Some(1))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An empty folder that is removed at the end of the test.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            let name = format!("nobebot-test-{:016x}", getrandom::u64().unwrap());
            let path = env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        pub fn git_init(&self) {
            let status = Command::new("git")
                .args(["init", "-q"])
                .current_dir(&self.0)
                .status();
            assert!(status.unwrap().success());
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Trust {
        /// The user has agreed to a folder with git.
        pub fn of(path: &Path) -> Self {
            let trust = Self::default();
            trust.add(path);
            trust
        }

        pub fn add(&self, path: &Path) {
            self.remember(path);
            self.agreed().folders[0].trusted = path.canonicalize().ok();
        }

        /// The user agrees to whatever there is.
        pub fn agree_to(&self, path: &Path) {
            let asked = self.ask(path, &Engine::ALL).unwrap().unwrap();
            assert_eq!(self.agree(asked.id).as_deref(), Some(path));
        }
    }

    #[test]
    fn trust_is_for_one_folder_and_can_be_forgotten() {
        let dir = TempDir::new();
        let inner = dir.0.join("inner");
        fs::create_dir(&inner).unwrap();
        dir.git_init();
        let trust = Trust::default();
        let ask = |path: &Path| trust.ask(path, &Engine::ALL).unwrap();
        let first = ask(&dir.0).unwrap();
        assert!(first.git && !first.is_trusted);
        assert!(!trust.trusts(&dir.0));
        // An answer to an older question does not count.
        let second = ask(&dir.0).unwrap();
        assert_eq!(trust.agree(first.id), None);
        assert!(!trust.trusts(&dir.0));
        assert_eq!(trust.agree(second.id), Some(dir.0.clone()));
        assert_eq!(trust.agree(second.id), None);
        assert!(trust.trusts(&dir.0) && ask(&dir.0).is_none());
        assert!(!trust.trusts(&inner) && !trust.trusts(dir.0.parent().unwrap()));

        // After a restart.
        let again = Trust::new(trust.folders());
        assert!(again.trusts(&dir.0));

        trust.forget(&dir.0);
        assert!(!trust.trusts(&dir.0) && ask(&dir.0).is_some());
        assert!(trust.ask(&dir.0.join("gone"), &Engine::ALL).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn trust_does_not_follow_a_link_that_leads_elsewhere() {
        let dir = TempDir::new();
        let [a, b, link] = ["a", "b", "link"].map(|name| dir.0.join(name));
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let trust = Trust::default();
        trust.agree_to(&link);
        assert!(trust.trusts(&link));
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&b, &link).unwrap();
        assert!(!trust.trusts(&link));
    }

    #[test]
    fn the_question_names_the_programs_that_the_user_agrees_to() {
        let dir = TempDir::new();
        let plugins = dir.0.join(".opencode").join("plugins");
        fs::create_dir_all(&plugins).unwrap();
        let add = |name: &str| fs::write(plugins.join(name), "").unwrap();
        add("a.ts");
        let trust = Trust::default();
        let ask = || trust.ask(&dir.0, &[Engine::OpenCode]).unwrap();
        let asked = ask().unwrap();
        assert_eq!(asked.programs.len(), 1);
        assert!(!asked.git);
        // Somebody is faster than the user.
        add("b.ts");
        trust.agree(asked.id);
        assert!(!trust.allows(Engine::OpenCode, &dir.0));
        let asked = ask().unwrap();
        assert!(asked.is_trusted && asked.programs[0].ends_with("b.ts"));
        trust.agree(asked.id);
        assert!(trust.allows(Engine::OpenCode, &dir.0) && ask().is_none());
        // Whoever decides again about the folder sees all of them.
        trust.forget(&dir.0);
        assert_eq!(ask().unwrap().programs.len(), 2);
    }

    #[test]
    fn the_question_names_what_git_runs_there() {
        let dir = TempDir::new();
        dir.git_init();
        let trust = Trust::default();
        let ask = || trust.ask(&dir.0, &Engine::ALL).unwrap();
        assert!(ask().unwrap().git_programs.is_empty());
        git(&dir.0, &["config", "core.hooksPath", "tools"]).unwrap();
        let asked = ask().unwrap();
        assert_eq!(asked.git_programs, ["core.hookspath = tools"]);
        trust.agree(asked.id).unwrap();
        assert_eq!(ask(), None);
    }

    #[test]
    fn the_last_folder_comes_first() {
        let trust = Trust::default();
        let paths = || {
            let folders = trust.folders().into_iter();
            folders
                .map(|known| known.path.display().to_string())
                .collect::<Vec<_>>()
        };
        for path in ["/a", "/b", "/c", "/a"] {
            trust.remember(Path::new(path));
        }
        assert_eq!(paths(), ["/a", "/c", "/b"]);
        trust.forget(Path::new("/c"));
        assert_eq!(paths(), ["/a", "/b"]);
    }

    #[test]
    fn knows_whether_git_can_undo_changes() {
        let dir = TempDir::new();
        let mut folder = Folder::new(dir.0.clone(), Trust::of(&dir.0));
        assert!(!folder.git && !folder.is_ready());

        dir.git_init();
        folder.refresh();
        assert!(folder.git && folder.is_ready());

        for name in ["src", "ignored"] {
            fs::create_dir(dir.0.join(name)).unwrap();
        }
        fs::write(dir.0.join(".gitignore"), "ignored/\n").unwrap();
        assert!(has_git(&dir.0.join("src")), "part of the repository");
        assert!(!has_git(&dir.0.join("ignored")), "git does not track it");
        assert!(!has_git(&dir.0.join(".git")), "not a place to work in");
    }

    #[test]
    fn a_copy_is_trusted_as_long_as_its_source() {
        let (source, copy) = (TempDir::new(), TempDir::new());
        source.git_init();
        copy.git_init();
        let trust = Trust::default();
        let settings = r#"{ "plugin": ["x"] }"#;
        fs::write(source.0.join("opencode.json"), settings).unwrap();
        fs::write(copy.0.join("opencode.json"), settings).unwrap();
        let allows = || trust.allows(Engine::OpenCode, &copy.0);
        assert!(!trust.trusts(&copy.0));
        trust.add_copy(&copy.0, &source.0, &copy.0, &source.0);
        assert!(!trust.trusts(&copy.0), "nobody trusts the source");
        trust.agree_to(&source.0);
        assert!(trust.trusts(&copy.0) && allows());
        // A bot, or an older commit, has something else there.
        fs::write(copy.0.join("opencode.json"), r#"{ "plugin": ["y"] }"#).unwrap();
        assert!(trust.trusts(&copy.0) && !allows());
        let asked = trust.ask(&copy.0, &Engine::ALL).unwrap().unwrap();
        assert!(asked.is_trusted);
        assert_eq!(asked.programs, [copy.0.join("opencode.json")]);
        trust.agree(asked.id).unwrap();
        assert!(allows());
        // It is no folder that the user has chosen.
        assert_eq!(trust.folders().len(), 1);
        trust.forget(&source.0);
        assert!(!trust.trusts(&copy.0) && !allows());
    }

    /// The user decides about a folder, and nobody has to look at it.
    fn decide(trust: &Trust, path: &Path, access: Access) {
        trust.remember(path);
        assert!(trust.set_access(path, access));
    }

    #[test]
    fn a_block_holds_inside_and_around_a_folder() {
        let dir = TempDir::new();
        let [outer, middle, inner, other] =
            ["a", "a/b", "a/b/c", "ab"].map(|name| dir.0.join(name));
        fs::create_dir_all(&inner).unwrap();
        fs::create_dir(&other).unwrap();
        let trust = Trust::default();
        let access = |path: &Path| trust.rule(path).access;
        decide(&trust, &middle, Access::Closed);
        for path in [&outer, &middle, &inner, &inner.join("new")] {
            assert_eq!(access(path), Access::Closed, "{}", path.display());
        }
        assert_eq!(access(&other), Access::Normal);
        assert_eq!(trust.rule(&middle).because_of, None);
        assert_eq!(trust.rule(&inner).because_of, Some(middle.clone()));

        // What is allowed here does not open what is closed there.
        decide(&trust, &inner, Access::Unasked);
        decide(&trust, &outer, Access::Unasked);
        trust.never_ask(true);
        for path in [&outer, &inner] {
            assert_eq!(access(path), Access::Closed);
        }
        // The strictest one wins.
        decide(&trust, &inner, Access::ReadOnly);
        assert_eq!(access(&inner), Access::Closed);
        assert_eq!(trust.blocks().len(), 2);
        decide(&trust, &middle, Access::Normal);
        assert_eq!(access(&inner), Access::ReadOnly);
        assert_eq!(access(&middle), Access::ReadOnly);
        assert!(!trust.set_access(&dir.0, Access::Normal), "not in the list");
    }

    #[test]
    fn working_without_questions_is_for_exactly_one_folder() {
        let dir = TempDir::new();
        let inner = dir.0.join("inner");
        fs::create_dir(&inner).unwrap();
        let trust = Trust::default();
        assert!(trust.asks_in(&dir.0));
        decide(&trust, &dir.0, Access::Unasked);
        assert!(!trust.asks_in(&dir.0));
        assert!(trust.asks_in(&inner) && trust.asks_in(dir.0.parent().unwrap()));
        assert!(!trust.trusts(&dir.0), "nobody has agreed to work here");
        // The copies for the board as well.
        let copy = TempDir::new();
        trust.add_copy(&copy.0, &dir.0, &copy.0, &dir.0);
        assert!(!trust.asks_in(&copy.0));
        decide(&trust, &dir.0, Access::ReadOnly);
        assert!(trust.asks_in(&copy.0));
        assert_eq!(trust.rule(&copy.0).access, Access::ReadOnly);
        trust.never_ask(true);
        assert!(!trust.asks_in(&inner));
        assert_eq!(trust.rule(&copy.0).access, Access::ReadOnly);
    }

    #[cfg(unix)]
    #[test]
    fn a_block_also_holds_for_what_is_not_there_yet() {
        let dir = TempDir::new();
        let [folder, link] = ["a", "link"].map(|name| dir.0.join(name));
        fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        let trust = Trust::default();
        decide(&trust, &folder, Access::Closed);
        for path in ["new", "new/inner"] {
            assert_eq!(trust.rule(&link.join(path)).access, Access::Closed);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_no_way_around_a_block() {
        let dir = TempDir::new();
        let [folder, link] = ["a", "link"].map(|name| dir.0.join(name));
        fs::create_dir_all(folder.join("inner")).unwrap();
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        for (closed, tried) in [(&folder, &link), (&link, &folder)] {
            let trust = Trust::default();
            decide(&trust, closed, Access::Closed);
            assert_eq!(trust.rule(tried).access, Access::Closed);
            assert_eq!(trust.rule(&tried.join("inner")).access, Access::Closed);
            let around = tried.join("inner/..");
            assert_eq!(trust.rule(&around).access, Access::Closed);
        }
    }

    #[test]
    fn a_closed_folder_never_leaves_the_list_by_itself() {
        let trust = Trust::default();
        decide(&trust, Path::new("/closed"), Access::Closed);
        for number in 0..=MAX_KNOWN {
            trust.remember(&PathBuf::from(format!("/{number}")));
        }
        assert_eq!(trust.folders().len(), MAX_KNOWN);
        let access = |path: &str| trust.rule(Path::new(path)).access;
        assert_eq!(access("/closed"), Access::Closed);
    }

    #[test]
    fn what_is_saved_about_a_folder_can_only_be_misread_as_closed() {
        let read = |access: &str| {
            let json = format!(r#"{{ "path": "/a"{access} }}"#);
            serde_json::from_str::<Known>(&json).unwrap().access
        };
        // From before there was anything to choose.
        assert_eq!(read(""), Access::Normal);
        assert_eq!(read(r#", "access": "unasked""#), Access::Unasked);
        assert_eq!(read(r#", "access": "from the future""#), Access::Closed);
        for access in [
            Access::Normal,
            Access::ReadOnly,
            Access::Closed,
            Access::Unasked,
        ] {
            let json = serde_json::to_string(&access).unwrap();
            assert_eq!(read(&format!(r#", "access": {json}"#)), access);
        }
    }

    #[test]
    fn a_new_program_in_a_copy_is_new_to_the_user() {
        let (source, copy) = (TempDir::new(), TempDir::new());
        source.git_init();
        copy.git_init();
        let trust = Trust::of(&source.0);
        trust.add_copy(&copy.0, &source.0, &copy.0, &source.0);
        assert!(trust.allows(Engine::OpenCode, &copy.0));
        let plugins = |dir: &TempDir| dir.0.join(".opencode/plugins/mine");
        for dir in [&source, &copy] {
            fs::create_dir_all(plugins(dir)).unwrap();
            fs::write(plugins(dir).join("index.ts"), "same").unwrap();
        }
        // The user has not agreed to it anywhere.
        assert!(!trust.allows(Engine::OpenCode, &copy.0));
        trust.agree_to(&source.0);
        assert!(trust.allows(Engine::OpenCode, &copy.0));
        fs::write(plugins(&copy).join("more.ts"), "new").unwrap();
        assert!(!trust.allows(Engine::OpenCode, &copy.0));
    }
}
