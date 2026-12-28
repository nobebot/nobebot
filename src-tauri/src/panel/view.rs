//! What the panel shows. The frontend draws it and decides nothing, see
//! src/panel/view.ts.

use std::{collections::HashMap, path::Path};

use serde::{Deserialize, Serialize};

use super::{
    attach,
    board::{
        CardId, Column, Doing, Stop, Tests,
        repo::{Problem, Size},
    },
    changes::{ChangeKind, Lines},
    chat::{Room, reveal},
    diary::{Entry, Mood, Progress},
    folder::{Access, Asked},
    undo::{Action, Obstacle},
};
use crate::{
    agent::engine::Engine,
    team::{Bot, BotId, Color, Player, Role, Shape, TabId, TeamId},
};

/// Sent to the panel after every change.
#[derive(Clone, Debug, Serialize)]
pub struct Update {
    #[serde(flatten)]
    pub status: Status,
    /// Replaces everything in the conversation from this position on.
    pub first: usize,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub folder: Option<FolderView>,
    /// The boss is the first one.
    pub bots: Vec<Bot>,
    /// One of them works with something else in this tab, for a card of the board.
    pub swap: Option<(BotId, Player)>,
    /// Bots that are gone, but still appear in the conversation.
    pub former: Vec<Bot>,
    pub phase: Phase,
    /// Whose turn it is.
    pub active: BotId,
    /// Somebody waits for the user to allow something.
    pub waiting: bool,
    /// The conversation that the user looks at: with one bot, or with the whole
    /// team.
    pub talk: Option<BotId>,
    /// Where somebody works.
    pub place: Option<BotId>,
    /// Where something has ended while the user was looking elsewhere.
    pub news: Vec<Option<BotId>>,
    /// Who has reported to the boss since the last message to the team.
    pub reported: Vec<BotId>,
    /// Whose task for the team was not finished.
    pub interrupted: Option<BotId>,
    /// The beginning of the last thing that every bot has said, as Markdown.
    pub lines: HashMap<BotId, String>,
    pub orders: Count,
    pub fixes: Count,
    /// What was done since the last message in this conversation.
    pub steps: Vec<Step>,
    /// What is different in the folder since the team began to work.
    pub changes: ChangesView,
    /// The bots work here without any question.
    pub unasked: bool,
    /// Commands that the user has allowed for good in this folder.
    pub allowed: Vec<AllowedView>,
}

/// The teams and the tabs, and what happens in the tab that the user looks at.
#[derive(Clone, Debug, Serialize)]
pub struct OfficeView {
    pub team: TeamId,
    pub teams: Vec<TeamView>,
    /// The tab that everything else is about.
    pub tab: TabId,
    /// Those of the team.
    pub tabs: Vec<TabView>,
    /// Who has to finish before anybody can work in this tab, because it is in the
    /// same folder.
    pub blocked: Option<OtherView>,
    /// Another tab where somebody waits for the user.
    pub needy: Option<OtherView>,
    /// How many tabs of the last time could be opened again.
    pub shelved: usize,
    /// The tab is about this card of the board.
    pub card: Option<CardId>,
    /// The board of the folder. Nothing without a folder.
    pub board: Option<BoardView>,
    /// `changes` is only about this tab.
    pub together: FolderChanges,
    /// What the card of the tab has changed. It takes the place of the other two.
    pub work: Option<WorkView>,
    #[serde(flatten)]
    pub update: Update,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TeamView {
    pub id: TeamId,
    /// Empty for the first team, until the user gives it a name.
    pub name: String,
    pub busy: bool,
    /// Somebody waits for the user to allow something.
    pub waiting: bool,
    /// About the conversations of the user, without those about cards.
    pub talk: TalkNews,
}

/// What the user should know about conversations that they do not see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TalkNews {
    pub waiting: bool,
    /// Something has ended while the user was looking elsewhere.
    pub news: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TabView {
    pub id: TabId,
    /// Empty until the user gives it one.
    pub name: String,
    /// How the conversation begins. Empty if there is none.
    pub title: String,
    pub folder: Option<String>,
    pub busy: bool,
    pub waiting: bool,
    /// Something has ended while the user was looking elsewhere.
    pub news: bool,
    /// Nobody has said anything yet.
    pub empty: bool,
    /// It is about this card of the board.
    pub card: Option<CardId>,
}

/// What the user wants to have done in a folder.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BoardView {
    pub folder: String,
    /// Where the cards start from, once the app has looked.
    pub branch: Option<String>,
    /// Why no card can start, and what git has said.
    pub problem: Option<(Problem, String)>,
    /// Takes one card after the other.
    pub auto: bool,
    /// The card that has ended that.
    pub stopped_by: Option<CardId>,
    /// The card that has to move on before the next one can start.
    pub waits_for: Option<CardId>,
    /// Where something has happened while the user was away.
    pub news: Vec<CardId>,
    /// In every column, the first one comes first.
    pub cards: Vec<CardView>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CardView {
    pub id: CardId,
    pub title: String,
    pub text: String,
    /// What it will probably change, as far as somebody has said so.
    pub files: Vec<String>,
    /// The card that has to be done first, because both change the same files.
    pub after: Option<CardId>,
    pub column: Column,
    pub team: TeamId,
    /// `None` for the whole team.
    pub bot: Option<BotId>,
    pub player: Option<Player>,
    /// Who works on it, or the boss for the whole team, with the model for this card.
    pub worker: Bot,
    /// The conversation about it.
    pub tab: Option<TabId>,
    /// What the app itself does with it.
    pub doing: Option<Doing>,
    /// Somebody works on it.
    pub working: bool,
    /// Somebody waits for the user to allow something.
    pub waiting: bool,
    /// The work is done, but has to be put together with the branch of the user.
    pub solving: bool,
    /// Soon the app looks whether it still fits to the branch of the user.
    pub behind: bool,
    pub stop: Option<Stop>,
    pub tests: Tests,
    pub commands: Vec<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub size: Size,
    /// Different whenever its changes are. Nothing as long as nobody knows them.
    pub version: Option<String>,
    pub left_out: Vec<String>,
    /// The user may decide that it is done.
    pub acceptable: bool,
}

/// Everybody in the profile, for the dock. Matches `Update` in src/dock/view.ts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DockView {
    /// The team that the user has chosen.
    pub team: TeamId,
    pub teams: Vec<DockTeam>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DockTeam {
    pub id: TeamId,
    /// Empty for the first team, until the user gives it a name.
    pub name: String,
    pub bots: Vec<DockBot>,
}

/// A bot, and the tab where the most important thing happens to it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DockBot {
    pub id: BotId,
    pub role: Role,
    pub name: String,
    pub shape: Shape,
    pub color: Color,
    pub tab: TabId,
    /// Only if the team has more than one.
    pub tab_name: Option<String>,
    /// Why it cannot get a message now.
    pub obstacle: Option<DockObstacle>,
    #[serde(flatten)]
    pub page: DockPage,
}

/// What a bot does in one tab.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DockPage {
    pub mood: Mood,
    /// Where messages to it belong.
    pub talk: Room,
    pub task: String,
    /// What it is doing right now.
    pub step: Option<(StepKind, String)>,
    /// What it has said last, if there is no step.
    pub said: String,
    /// What went wrong, and what the bot is played by.
    pub notice: Option<(Notice, Engine)>,
    /// Whose report the boss waits for.
    pub awaits: Option<BotId>,
    pub progress: Option<Progress>,
    pub entries: Vec<Entry>,
    pub question: Option<Question>,
    /// The user has pressed stop.
    pub stopping: bool,
    /// When its work has ended.
    #[serde(skip)]
    pub ended: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DockObstacle {
    /// The user has to choose or to trust one first.
    Folder,
    /// Somebody else in the team works.
    Busy,
    /// Another tab works in the same folder.
    Blocked,
}

/// Another tab, maybe of another team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OtherView {
    pub team: TeamId,
    pub tab: TabId,
    pub name: String,
    pub waiting: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ChangesView {
    pub files: Vec<ChangeView>,
    /// How many there are, because the panel does not get all of them.
    pub total: usize,
    /// The folder is too big, so there may be more.
    pub partial: bool,
    /// The message that led to the last changes of the bots.
    pub last_task: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangeView {
    /// Relative to the folder.
    pub path: String,
    pub kind: ChangeKind,
    pub lines: Lines,
    /// Bots have changed it, and that can perhaps be taken back.
    pub undo: bool,
}

/// What a card has changed since it has left the branch of the user, or what that has got
/// from it. Git knows that, also after a restart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkView {
    pub state: WorkState,
    pub files: Vec<WorkFile>,
    /// Of all files, because the panel does not get all of them. The same as on the board.
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
    Looking,
    Known,
    /// Git cannot tell.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkFile {
    /// Its path is that in the repository.
    #[serde(flatten)]
    pub change: ChangeView,
    /// How the tab calls the file, if it is in its folder.
    pub own: Option<String>,
}

/// What is different in the folder of the user, also if the tab is about a card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FolderChanges {
    pub source: FolderSource,
    pub files: Vec<FolderChange>,
    /// Of all files, because the panel does not get all of them.
    pub size: Size,
    /// There may be more.
    pub partial: bool,
}

/// Who knows what is different in a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderSource {
    /// Without git, only the conversations there. Each compares with its beginning.
    #[default]
    Chats,
    /// It is everything that is not committed.
    Git,
    /// Git has not answered yet.
    Looking,
    /// Git cannot tell.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FolderChange {
    #[serde(flatten)]
    pub change: ChangeView,
    /// How the tab calls the file. Nothing if there is no tab in the folder.
    pub own: Option<String>,
    /// The tab that knows what the bots have done, and can take it back.
    pub tab: TabId,
    /// Whose bots have changed it since the app has started. Nobody if it is not
    /// known, for example because it was the user.
    pub teams: Vec<Author>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Author {
    pub team: TeamId,
    /// Otherwise it changed while a command of a bot ran, and somebody else could have
    /// done it.
    pub sure: bool,
}

/// What would happen if the user took something back.
#[derive(Clone, Debug, Serialize)]
pub struct PlanView {
    pub id: u32,
    pub files: Vec<UndoView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UndoView {
    pub path: String,
    pub action: Action,
    /// Why it stays as it is.
    pub obstacle: Option<Obstacle>,
    /// The command that has changed it.
    pub during: Option<String>,
    /// It goes back to a version of the user, not to the first one.
    pub keeps_yours: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReportView {
    pub done: Vec<String>,
    pub kept: Vec<(String, Obstacle)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Count {
    pub used: u32,
    pub limit: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct FolderView {
    pub path: String,
    /// It may be gone, or on a drive that is not connected.
    pub exists: bool,
    pub git: bool,
    /// The user trusts the folder.
    pub trusted: bool,
    /// Files that would run programs without asking. The user has not agreed to
    /// them yet.
    pub programs: Vec<String>,
    pub ready: bool,
    pub access: Access,
    /// The folder that the user has decided about, if it is another one.
    pub because_of: Option<String>,
}

/// What the user has to decide before the team can work in a folder.
#[derive(Clone, Debug, Serialize)]
pub struct TrustView {
    pub id: u32,
    /// All of it, and not as `~`.
    pub path: String,
    /// Where it really is, if the path is a link.
    pub real: Option<String>,
    pub git: bool,
    /// Files that run programs without asking.
    pub programs: Vec<String>,
    /// Settings of the repository with which git runs programs, as `name = value`.
    pub git_programs: Vec<String>,
    /// The user trusts the folder, and this is only about something new there.
    pub trusted: bool,
}

impl TrustView {
    pub fn new(asked: &Asked) -> Self {
        let show = |path: &Path| reveal(&path.display().to_string());
        Self {
            id: asked.id,
            path: show(&asked.path),
            real: cfg!(unix)
                .then(|| show(&asked.real))
                .filter(|_| asked.real != asked.path),
            git: asked.git,
            programs: asked.programs.iter().map(|file| show(file)).collect(),
            git_programs: asked.git_programs.iter().map(|it| reveal(it)).collect(),
            trusted: asked.is_trusted,
        }
    }
}

/// A folder in the list of those that the user has connected.
#[derive(Clone, Debug, Serialize)]
pub struct KnownView {
    pub path: String,
    pub name: String,
    /// It may be gone, or on a drive that is not connected.
    pub exists: bool,
    /// The user has agreed that the engines may start here.
    pub trusted: bool,
    /// What the user has chosen for it.
    pub access: Access,
    /// Another folder, and what holds here because of it.
    pub limit: Option<LimitView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LimitView {
    pub access: Access,
    pub folder: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// The user can write.
    Ready,
    /// The program is starting.
    Starting,
    Working,
    /// The user pressed stop, and the agent has not stopped yet.
    Stopping,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AllowedView {
    pub command: String,
    pub place: String,
    /// The place is the chosen folder itself.
    pub here: bool,
}

/// Something the user has allowed for good in OpenCode.
#[derive(Clone, Debug, Serialize)]
pub struct ApprovalView {
    pub id: String,
    pub action: String,
    pub resource: String,
    /// It covers more than one thing.
    pub broad: bool,
}

/// One thing in the conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Item {
    User {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<attach::File>,
    },
    /// Markdown.
    Agent {
        bot: BotId,
        text: String,
    },
    /// The boss gives somebody a task.
    Order {
        to: BotId,
        text: String,
        /// Counts from 1 for every message of the user.
        number: u32,
        limit: u32,
        /// What the bot has told the boss in the end, as Markdown.
        report: Option<String>,
    },
    Question(Question),
    Notice {
        code: Notice,
        /// What the bot whose turn it was is played by.
        engine: Engine,
        /// Details from the engine, in whatever language it uses.
        detail: Option<String>,
    },
}

/// Somebody asks for permission.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: u64,
    /// Who asks.
    pub bot: BotId,
    pub kind: StepKind,
    /// The exact command, path or address.
    pub target: String,
    /// Where a command runs, if that is not the chosen folder.
    pub place: Option<String>,
    pub options: Vec<Choice>,
    /// The kind of the chosen option, or `cancelled`.
    pub answer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    /// `allow_once`, `allow_always`, `reject_once` or `reject_always`.
    pub kind: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    NotInstalled,
    Unsupported,
    NotSignedIn,
    /// The account may not ask anything more for now. Nobody tries again on their own.
    Limit,
    /// Could not start, or answered with an error.
    Failed,
    /// Exited unexpectedly.
    Crashed,
    /// The engine does not know the conversation any more.
    Forgotten,
    /// What a bot remembers is only a summary from now on.
    Compacted,
    /// The engine did not shorten the memory of a bot.
    NotCompacted,
    /// A bot has started anew, and does not know what was said before.
    NewMemory,
    /// The boss wanted to hand out a task where nobody else can hear it.
    OnlyInTeam,
    /// The project has new files that would run programs without asking.
    NotTrusted,
    /// The user has switched the engine off.
    SwitchedOff,
    /// The chosen model is not available.
    NoModel,
    /// A command would have done what the switches of the bot or a closed folder forbid.
    Blocked,
    /// The user has closed the folder.
    Closed,
    /// The user allows less than before, and the engine only gets to know that with the
    /// next message.
    AccessChanged,
    /// An engine has opened a file without the question that it should have asked.
    Unasked,
    /// OpenCode did not ask, because the user has once told it not to.
    OldApproval,
    /// The files of a skill are not as the app has left them, so the bot does not get it.
    SkillChanged,
    /// Somebody did something that the rules forbid, so do not trust them.
    RulesIgnored,
    Stopped,
    TooLong,
    Refused,
    /// The boss may not hand out any more tasks.
    NoMoreOrders,
    /// The builder may not be sent back any more.
    NoMoreFixes,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    /// Empty when the turn is over.
    #[serde(skip)]
    pub call: String,
    pub bot: BotId,
    pub kind: StepKind,
    pub target: String,
    pub status: StepStatus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Read,
    Search,
    Edit,
    Run,
    Test,
    Fetch,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Running,
    Done,
    Failed,
    Stopped,
}
