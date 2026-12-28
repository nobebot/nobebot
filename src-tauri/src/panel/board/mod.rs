//! The board: what the user wants to have done in a folder, card by card.
//!
//! A card is worked on in a conversation of its own, see `office::cards`. The folder of
//! that is a worktree with its own branch, see `repo`, so that nothing happens to the
//! files of the user before they have accepted the work.

pub mod checks;
pub mod commands;
pub mod job;
pub mod repo;
pub mod split;
mod store;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool, mpsc::Sender},
};

use serde::{Deserialize, Serialize};

use super::{changes::Change, view::Notice};
use crate::{
    agent::engine::Engine,
    team::{self, Bot, BotId, Player, TabId, TeamId},
};
use checks::Verdict;
use repo::{Changes, Problem, Size, Work, history};
pub use store::Store;

/// Must match `MAX_TITLE` and `MAX_TEXT` in src/panel/card.ts.
const MAX_TITLE: usize = 100;
const MAX_TEXT: usize = 4000;
/// Must match `MAX_FILES` in src/panel/card.ts.
const MAX_FILES: usize = 40;
const MAX_PATH: usize = 200;
/// More would only make the board hard to read.
const MAX_CARDS: usize = 200;

/// Only unique on its board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CardId(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    /// The first card is the most important one.
    #[default]
    Queue,
    Progress,
    Review,
    Done,
}

/// How the tests of the project went with the work on a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tests {
    /// Nobody has looked yet.
    #[default]
    Unknown,
    /// The project has none, so the user has to decide without them.
    Missing,
    /// The user has to say that they may run.
    Waiting,
    Passed,
    Failed,
    NotInstalled,
    TooSlow,
}

impl From<Verdict> for Tests {
    fn from(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Passed => Self::Passed,
            Verdict::Failed => Self::Failed,
            Verdict::NotInstalled => Self::NotInstalled,
            Verdict::TooSlow => Self::TooSlow,
            Verdict::Cancelled => Self::Waiting,
        }
    }
}

/// Why nobody goes on with a card, or what the user should know about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "why")]
pub enum Stop {
    /// The bot has asked something.
    Question,
    /// By the user, or by the end of the app.
    Stopped,
    /// For example because of a limit of the engine.
    Failed {
        notice: Notice,
        engine: Engine,
        detail: Option<String>,
    },
    Git {
        problem: Problem,
        detail: String,
    },
    /// The branch of the user has changed the same in the meantime.
    Conflict {
        files: Vec<String>,
    },
    /// The bot has tried to put both together, but it has not worked.
    Unsolved {
        /// Where there are still two versions. None if the tests have failed.
        files: Vec<String>,
    },
    /// Somebody works in the folder of the user right now.
    Busy,
    /// The branch of the user has moved on, so this is something new.
    Updated,
    /// Somebody has changed something in the worktree after the tests.
    Changed,
}

/// A bot puts the work on a card together with what is new on the branch of the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Solving {
    /// The commit of the user that is being brought in.
    pub with: String,
    /// Where there are two versions, as git calls the files. None once they are together, but
    /// the tests may not agree yet.
    pub files: Vec<String>,
    /// The titles of what the user has done there in the meantime.
    #[serde(default)]
    pub theirs: Vec<String>,
    /// How often the bot has said that it is done.
    pub tries: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub id: CardId,
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// What it will probably change: files and folders in the folder of the board. Cards with
    /// the same ones wait for each other.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub column: Column,
    /// Whose bots work on it.
    pub team: TeamId,
    /// `None` for the whole team, led by its boss.
    #[serde(default)]
    pub bot: Option<BotId>,
    /// What the bot, or the boss, works with here instead of its own choice.
    #[serde(default)]
    pub player: Option<Player>,
    /// The conversation about it.
    #[serde(default)]
    pub tab: Option<TabId>,
    #[serde(default)]
    pub work: Option<Work>,
    #[serde(default)]
    pub size: Size,
    #[serde(default)]
    pub tests: Tests,
    /// How to test the project.
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub stop: Option<Stop>,
    /// Files that look like secrets, so they are only in the worktree.
    #[serde(default)]
    pub left_out: Vec<String>,
    /// What the user has said when they sent it back. The bot does not know yet.
    #[serde(default)]
    pub wish: Option<String>,
    /// Until the result is ready for the user.
    #[serde(default)]
    pub solving: Option<Solving>,
    /// The branch of the user has moved on, so somebody has to look whether it still fits.
    /// Not saved, because nothing goes on by itself after a restart.
    #[serde(skip)]
    pub is_behind: bool,
    #[serde(skip)]
    pub job: Option<Running>,
    /// What the tests have printed. Not saved, like everything that commands print.
    #[serde(skip)]
    pub output: String,
    /// The user was told that somebody waits for them.
    #[serde(skip)]
    pub is_waiting: bool,
    #[serde(skip)]
    pub compared: Compared<Changes>,
}

/// What is different, as far as the app has looked.
#[derive(Clone, Debug)]
pub struct Compared<T> {
    /// Nothing before the first answer.
    pub known: Option<Result<T, Problem>>,
    pub is_looking: bool,
    /// Something may have changed since it has begun to look.
    pub is_outdated: bool,
}

impl<T> Default for Compared<T> {
    fn default() -> Self {
        Self {
            known: None,
            is_looking: false,
            is_outdated: false,
        }
    }
}

impl<T> Compared<T> {
    /// Whether somebody has to look now. Otherwise it happens after the look that is not
    /// over yet.
    pub fn begin(&mut self) -> bool {
        self.is_outdated = self.is_looking;
        !std::mem::replace(&mut self.is_looking, true)
    }

    /// Whether somebody has to look again.
    pub fn end(&mut self) -> bool {
        self.is_looking = false;
        std::mem::take(&mut self.is_outdated)
    }
}

/// What the app itself does with a card at the moment.
#[derive(Clone, Debug)]
pub struct Running {
    pub number: u64,
    pub what: Doing,
    pub is_cancelled: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Preparing,
    Finishing,
    /// Brings in what is new on the branch of the user.
    Updating,
    Testing,
    Accepting,
    Removing,
}

/// What the user can say about a card. Matches `CardDraft` in src/panel/view.ts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Draft {
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub bot: Option<BotId>,
    #[serde(default)]
    pub player: Option<Player>,
}

impl Draft {
    /// `None` if there is nothing to do.
    fn clean(self) -> Option<Self> {
        let text = team::clean_text(&self.text, MAX_TEXT);
        let title = team::clean_line(&self.title, MAX_TITLE);
        (!title.is_empty()).then_some(Self {
            title,
            text,
            files: clean_files(&self.files),
            ..self
        })
    }
}

/// All of them in the same form, so that they can be compared.
fn clean_files(files: &[String]) -> Vec<String> {
    let mut clean = Vec::new();
    for file in files {
        let file = team::clean_line(file, MAX_PATH).replace('\\', "/");
        let parts = file.split('/').filter(|part| !matches!(*part, "" | "."));
        let file = parts.collect::<Vec<_>>().join("/");
        if !file.is_empty() && !clean.contains(&file) {
            clean.push(file);
        }
    }
    clean.truncate(MAX_FILES);
    clean
}

/// Whether one is the other, or a folder around it.
fn is_shared(one: &str, other: &str) -> bool {
    let is_in = |file: &str, folder: &str| {
        let rest = file.strip_prefix(folder);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    is_in(one, other) || is_in(other, one)
}

/// One for every folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Board {
    pub folder: PathBuf,
    /// In every column, the first one comes first.
    #[serde(default)]
    pub cards: Vec<Card>,
    #[serde(default)]
    last_id: u32,
    /// Where something has happened while the user was away.
    #[serde(default)]
    pub news: Vec<CardId>,
    /// Takes one card after the other. Ends with the app.
    #[serde(skip)]
    pub is_auto: bool,
    /// The card that has ended that.
    #[serde(skip)]
    pub stopped_by: Option<CardId>,
    /// Why no card can start.
    #[serde(skip)]
    pub problem: Option<(Problem, String)>,
    /// The branch that the cards start from.
    #[serde(skip)]
    pub branch: Option<String>,
    #[serde(skip)]
    pub is_looking: bool,
    /// What is in the folder, but in no commit.
    #[serde(skip)]
    pub uncommitted: Compared<Vec<Change>>,
    /// Something is not on the disk yet.
    #[serde(skip)]
    pub is_unsaved: bool,
}

#[derive(Debug)]
pub enum Input {
    /// The user looks at the board, and git may have changed since the last time.
    Look,
    /// The user has agreed to a repository with everything in the folder.
    SetUpGit,
    Add(Vec<Draft>),
    Change(CardId, Draft),
    /// To the place before another card in the queue, or to the end.
    Move(CardId, Option<CardId>),
    /// Takes the first card.
    Start,
    SetAuto(bool),
    /// Goes on with a card where somebody has stopped.
    Continue(CardId),
    /// Lets the bot put a card together with the branch of the user, also once more.
    Solve(CardId),
    Stop(CardId),
    /// The user agrees that the tests run.
    Test(CardId),
    Accept(CardId),
    /// Back to the queue, with a wish.
    Reject(CardId, String),
    Remove {
        card: CardId,
        with_branch: bool,
    },
    /// The user has read what has happened while they were away.
    Dismiss,
    /// Everything about a card that is not on the board.
    Find(CardId, Sender<Details>),
    /// The folder of the board, if the app may look for changes there.
    Root(Sender<PathBuf>),
    /// The same, with all cards that have a branch.
    Traces(Sender<(PathBuf, Vec<history::Known>)>),
    /// Who would split a goal into cards.
    Boss(Sender<Lead>),
}

#[derive(Debug)]
pub struct Details {
    pub root: PathBuf,
    pub work: Option<Work>,
    /// What the board already knows about its changes.
    pub files: Option<Vec<Change>>,
    pub is_merged: bool,
    pub output: String,
}

#[derive(Debug)]
pub struct Lead {
    pub root: PathBuf,
    pub boss: Bot,
    /// What is on the board already, and not done.
    pub planned: Vec<Planned>,
}

#[derive(Debug)]
pub struct Planned {
    pub title: String,
    pub files: Vec<String>,
}

impl Board {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            cards: Vec::new(),
            last_id: 0,
            news: Vec::new(),
            is_auto: false,
            stopped_by: None,
            problem: None,
            branch: None,
            is_looking: false,
            uncommitted: Compared::default(),
            is_unsaved: false,
        }
    }

    pub fn is_for(&self, folder: &Path) -> bool {
        let real = |path: &Path| path.canonicalize().ok();
        self.folder == folder || real(folder).is_some_and(|it| real(&self.folder) == Some(it))
    }

    pub fn card(&self, id: CardId) -> Option<&Card> {
        self.cards.iter().find(|card| card.id == id)
    }

    pub fn card_mut(&mut self, id: CardId) -> Option<&mut Card> {
        self.is_unsaved = true;
        self.cards.iter_mut().find(|card| card.id == id)
    }

    pub fn add(&mut self, draft: Draft, team: TeamId) {
        let Some(draft) = draft.clean().filter(|_| self.cards.len() < MAX_CARDS) else {
            return;
        };
        self.is_unsaved = true;
        self.last_id += 1;
        self.cards.push(Card {
            id: CardId(self.last_id),
            title: draft.title,
            text: draft.text,
            files: draft.files,
            column: Column::Queue,
            team,
            bot: draft.bot,
            player: draft.player,
            tab: None,
            work: None,
            size: Size::default(),
            tests: Tests::Unknown,
            commands: Vec::new(),
            stop: None,
            left_out: Vec::new(),
            wish: None,
            solving: None,
            is_behind: false,
            job: None,
            output: String::new(),
            is_waiting: false,
            compared: Compared::default(),
        });
    }

    /// Only what nobody works on. A bot of another team brings its team with it.
    pub fn change(&mut self, id: CardId, draft: Draft, team: TeamId) {
        if let Some(draft) = draft.clean()
            && let Some(card) = self.card_mut(id)
            && card.column == Column::Queue
        {
            card.title = draft.title;
            card.text = draft.text;
            card.files = draft.files;
            if (card.bot, &card.player) != (draft.bot, &draft.player) {
                card.team = team;
            }
            card.bot = draft.bot;
            card.player = draft.player;
        }
    }

    /// Changes the order of the queue.
    pub fn arrange(&mut self, id: CardId, before: Option<CardId>) {
        let is_queued = |id: CardId| {
            let card = self.card(id);
            card.is_some_and(|card| card.column == Column::Queue)
        };
        if !is_queued(id) || before == Some(id) || before.is_some_and(|other| !is_queued(other)) {
            return;
        }
        let from = self.cards.iter().position(|card| card.id == id);
        let card = self.cards.remove(from.expect("it is in the queue"));
        let to = self.cards.iter().position(|card| Some(card.id) == before);
        self.cards.insert(to.unwrap_or(self.cards.len()), card);
        self.is_unsaved = true;
    }

    /// Puts a card at the end of a column.
    pub fn put(&mut self, id: CardId, column: Column) {
        if let Some(index) = self.cards.iter().position(|card| card.id == id) {
            let mut card = self.cards.remove(index);
            card.column = column;
            self.cards.push(card);
            self.is_unsaved = true;
        }
    }

    /// Nothing could begin, so it is the next one again.
    pub fn put_back(&mut self, id: CardId) {
        self.put(id, Column::Queue);
        let first = self.cards.iter().find(|card| card.column == Column::Queue);
        self.arrange(id, first.map(|card| card.id));
    }

    /// The first one that does not have to wait for another.
    pub fn next(&self) -> Option<CardId> {
        let mut cards = self.cards.iter();
        let is_free = |card: &&Card| {
            card.column == Column::Queue && card.job.is_none() && self.blocker(card).is_none()
        };
        cards.find(is_free).map(|card| card.id)
    }

    /// The card that has to be done before this one can start, because both change the same
    /// files. Every card starts from the branch of the user, so only then this one begins with
    /// the work of the other. Whoever is in the queue only waits for those before it.
    pub fn blocker(&self, card: &Card) -> Option<&Card> {
        if card.column != Column::Queue || card.files.is_empty() {
            return None;
        }
        let at = self.cards.iter().position(|other| other.id == card.id)?;
        let mut others = self.cards.iter().enumerate();
        let is_it = |(index, other): &(usize, &Card)| {
            let is_first = match other.column {
                Column::Queue => *index < at,
                Column::Progress | Column::Review => true,
                Column::Done => false,
            };
            let files = other.touched();
            let is_known = |file: &String| files.iter().any(|other| is_shared(file, other));
            is_first && card.files.iter().any(is_known)
        };
        others.find(is_it).map(|(_, other)| other)
    }

    pub fn remove(&mut self, id: CardId) {
        self.cards.retain(|card| card.id != id);
        self.news.retain(|card| *card != id);
        self.is_unsaved = true;
    }

    /// The app has ended in the middle of something.
    pub fn wake_up(&mut self) {
        for card in &mut self.cards {
            if card.column == Column::Progress && card.stop.is_none() {
                card.stop = Some(Stop::Stopped);
            }
            if card.column == Column::Review && card.tests == Tests::Unknown {
                // It is not known either whether they were found.
                card.column = Column::Progress;
                card.stop = Some(Stop::Stopped);
            }
        }
    }
}

impl Card {
    /// What the bot gets to read the first time.
    pub fn task(&self) -> String {
        if self.text.is_empty() {
            self.title.clone()
        } else {
            format!("{}\n\n{}", self.title, self.text)
        }
    }

    /// The user has accepted it. The branch of the user has the work, and the worktree is
    /// gone.
    pub fn is_done(&self) -> bool {
        self.column == Column::Done
    }

    /// The files that it wants to change, and those that it has changed.
    fn touched(&self) -> Vec<String> {
        let mut files = self.files.clone();
        if let (Some(work), Some(Ok(changes))) = (&self.work, &self.compared.known) {
            // Git counts from the root of the repository.
            let inner = work
                .folder
                .strip_prefix(&work.place)
                .unwrap_or(Path::new(""));
            let own = changes.files.iter();
            let own = own.filter_map(|change| change.path.strip_prefix(inner).ok());
            files.extend(own.map(|path| path.to_string_lossy().replace('\\', "/")));
        }
        files
    }

    /// Whether it does not fit to the branch of the user, as far as the app knows.
    pub fn has_conflict(&self) -> bool {
        self.solving.is_some()
            || matches!(
                self.stop,
                Some(
                    Stop::Conflict { .. }
                        | Stop::Unsolved { .. }
                        | Stop::Git {
                            problem: Problem::Unmerged,
                            ..
                        }
                )
            )
    }

    /// Whether the user may decide that it is done.
    pub fn is_acceptable(&self) -> bool {
        self.column == Column::Review
            && self.job.is_none()
            && self.work.is_some()
            && matches!(self.tests, Tests::Passed | Tests::Missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(titles: &[&str]) -> Board {
        let mut board = Board::new("/shop".into());
        for title in titles {
            let draft = Draft {
                title: title.to_string(),
                ..Draft::default()
            };
            board.add(draft, TeamId(1));
        }
        board
    }

    fn queue(board: &Board) -> String {
        let cards = board.cards.iter();
        let cards = cards.filter(|card| card.column == Column::Queue);
        let titles: Vec<&str> = cards.map(|card| card.title.as_str()).collect();
        titles.join(" ")
    }

    #[test]
    fn the_order_of_the_queue_is_the_priority() {
        let mut board = board(&["a", "b", "c", "d"]);
        board.arrange(CardId(4), Some(CardId(1)));
        assert_eq!(queue(&board), "d a b c");
        board.arrange(CardId(1), None);
        assert_eq!(queue(&board), "d b c a");
        board.arrange(CardId(2), Some(CardId(2)));
        assert_eq!(queue(&board), "d b c a");
        assert_eq!(board.next(), Some(CardId(4)));
        board.put(CardId(4), Column::Review);
        // Only the queue has an order that matters.
        board.arrange(CardId(4), Some(CardId(2)));
        board.arrange(CardId(2), Some(CardId(4)));
        assert_eq!(queue(&board), "b c a");
        board.put(CardId(4), Column::Queue);
        assert_eq!(queue(&board), "b c a d");
        board.put_back(CardId(1));
        assert_eq!(queue(&board), "a b c d");
    }

    #[test]
    fn cards_with_the_same_files_go_one_after_the_other() {
        let mut board = Board::new("/shop".into());
        let cards: [(&str, &[&str]); 5] = [
            ("a", &["./src\\cart.ts", "README.md", "src/cart.ts"]),
            ("b", &["src/cart.ts"]),
            ("c", &["src/cart"]),
            ("d", &["src/"]),
            ("e", &[]),
        ];
        for (title, files) in cards {
            let draft = Draft {
                title: title.into(),
                files: files.iter().map(|file| file.to_string()).collect(),
                ..Draft::default()
            };
            board.add(draft, TeamId(1));
        }
        assert_eq!(board.cards[0].files, ["src/cart.ts", "README.md"]);
        let after = |board: &Board, id: u32| {
            let card = board.card(CardId(id)).unwrap();
            board.blocker(card).map(|card| card.id.0)
        };
        let all = |board: &Board| [1, 2, 3, 4, 5].map(|id| after(board, id));
        assert_eq!(all(&board), [None, Some(1), None, Some(1), None]);
        assert_eq!(board.next(), Some(CardId(1)));
        // Not only until somebody has begun, but until the user has it.
        for column in [Column::Progress, Column::Review] {
            board.put(CardId(1), column);
            assert_eq!(after(&board, 2), Some(1), "{column:?}");
            assert_eq!(board.next(), Some(CardId(3)), "the others do not wait");
        }
        board.put(CardId(1), Column::Done);
        assert_eq!(all(&board), [None, None, None, Some(2), None]);
        // The order of the queue decides, so they never wait for each other.
        board.arrange(CardId(4), Some(CardId(2)));
        assert_eq!(all(&board), [None, Some(4), Some(4), None, None]);
    }

    #[test]
    fn a_card_needs_a_title() {
        let mut board = board(&["  ", "\u{7}\n", "Fix\nthe   login"]);
        assert_eq!(board.cards.len(), 1);
        assert_eq!(board.cards[0].title, "Fix the login");
        let id = board.cards[0].id;
        board.change(id, Draft::default(), TeamId(1));
        assert_eq!(board.cards[0].title, "Fix the login");
        board.put(id, Column::Progress);
        let draft = Draft {
            title: "Other".into(),
            ..Draft::default()
        };
        board.change(id, draft, TeamId(1));
        assert_eq!(
            board.cards[0].title, "Fix the login",
            "somebody works on it"
        );
    }

    #[test]
    fn auto_and_work_end_with_the_app() {
        let mut board = board(&["a", "b", "c"]);
        board.is_auto = true;
        board.put(CardId(1), Column::Progress);
        board.put(CardId(2), Column::Review);
        let card = board.card_mut(CardId(2)).unwrap();
        card.tests = Tests::Passed;
        let json = serde_json::to_vec(&board).unwrap();
        let mut board: Board = serde_json::from_slice(&json).unwrap();
        board.wake_up();
        assert!(!board.is_auto);
        assert_eq!(board.card(CardId(1)).unwrap().stop, Some(Stop::Stopped));
        assert_eq!(board.card(CardId(2)).unwrap().stop, None);
        assert_eq!(queue(&board), "c");
    }
}
