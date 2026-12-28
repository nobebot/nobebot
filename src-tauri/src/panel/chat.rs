//! One tab, which holds the conversations with a team: everything between the buttons of the panel
//! and the messages of the agents. Every bot has a session of its own, in a
//! process of OpenCode, Antigravity, Claude Code or Codex. Only one of them works at a time.
//!
//! The user can talk to the whole team, or to one bot alone. A bot has only one
//! memory for both, because its session is the same.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Component, Path, PathBuf},
    sync::{Arc, mpsc::Sender},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    attach::Part,
    changes::{Change, File, Snapshot},
    consent::{Scene, Shelf, Verdict, resolve},
    diary::{Diary, Event, Mood, Progress, What, plain},
    folder::{Access, Block, Folder, Trust, display},
    orders::{self, Job, Limit, MAX_FIXES, MAX_ORDERS, Reply},
    saved::{Saved, SavedMember, SavedTalk, Working},
    secrets::{has_secret, redact},
    undo::{Before, Ledger, Plan, Report, Target},
    view::{
        AllowedView, ChangeView, ChangesView, Choice, Count, DockPage, FolderView, Item, Notice,
        Phase, PlanView, Question, ReportView, Status, Step, StepKind, StepStatus, TabView,
        UndoView, Update,
    },
};
use crate::{
    agent::{
        acp::{AUTH_REQUIRED, Agent, COMPACT, FORGOTTEN, LIMIT, Message, RpcError},
        codex,
        engine::{Engine, Host, LaunchError},
        options,
        test_command::{TestRun, test_run},
    },
    event::{Activity, Outcome},
    news::{News, is_question},
    skills::Kit,
    stats::{Fact, Model, Tokens},
    team::{self, Allowed, Bot, BotId, Player, TabId, Team},
};

const PROTOCOL_VERSION: u64 = 1;
/// How much of a message the panel shows as the name of a task.
const MAX_TITLE: usize = 80;
/// How much of the first message a tab without a name shows.
const MAX_TAB_TITLE: usize = 40;
/// How much of the last thing that a bot has said the list of bots gets.
const MAX_LINE: usize = 400;
/// How much of it the dock gets.
const MAX_SAID: usize = 140;
/// How many changed files the panel shows.
pub const MAX_CHANGES: usize = 300;
/// Our own option for a question. The engine never gets to see it.
const ALWAYS: &str = "nobebot_always";

/// What the conversation needs from the rest of the app.
pub trait Outside {
    /// Starts the agent in the background and answers with `Input::Launched`.
    fn launch(&mut self, run: u32, host: Host, folder: &Path, team: &Team);
    /// Remembers the folder as it is, and compares it with what it was. `known`
    /// is the last scan, which makes this one faster. Answers with
    /// `Input::Scanned`.
    fn scan(
        &mut self,
        scan: u32,
        folder: &Path,
        before: Option<Arc<Snapshot>>,
        known: Option<Arc<Snapshot>>,
    );
    /// Remembers the team after a change.
    fn save(&mut self, team: &Team);
    /// Whether the user wants to use the engine at all.
    fn is_on(&self, engine: Engine) -> bool;
    /// The agent needs the user, who may have closed the panel.
    fn call_user(&mut self);
    /// Tells the user about it, if they are not looking.
    fn notify(&mut self, news: News, bot: &Bot, folder: Option<&Path>);
    /// For the statistics.
    fn count(&mut self, fact: Fact);
    /// The skills that the user has given to a bot, as they are now.
    fn kit(&self, _bot: &Bot) -> Kit {
        Kit::default()
    }
    /// What they are called.
    fn skills_of(&self, _bot: BotId) -> Vec<String> {
        Vec::new()
    }
    /// The folder with the skills of all bots.
    fn library(&self) -> Option<PathBuf> {
        None
    }
    /// Something that one of the bots should show.
    fn bot(&mut self, bot: BotId, engine: Engine, session: Option<&str>, event: BotEvent);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BotEvent {
    TurnStarted,
    ToolStarted {
        call: String,
        activity: Activity,
    },
    ToolFinished {
        call: String,
        outcome: Outcome,
    },
    /// For the user, or not any more.
    Waiting(bool),
    TurnFinished {
        outcome: Outcome,
    },
}

/// How the work on a message has ended, for the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// The bot, or the app, wants the user to say how it goes on.
    Question,
    /// By the user.
    Stopped,
    /// For example because a limit of the engine is used up.
    Failed {
        notice: Notice,
        engine: Engine,
        detail: Option<String>,
    },
}

/// One bot works with something else in this tab.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Swap {
    bot: BotId,
    here: Player,
    /// What it works with everywhere else.
    own: Player,
}

/// Which conversation: with one bot, or `None` for the whole team.
pub type Room = Option<BotId>;

#[derive(Debug)]
pub enum Input {
    /// The panel was loaded and needs everything.
    Load,
    /// The user gives the tab a name.
    Name(String),
    /// Where the tab works, and who is in the team.
    Where(Sender<(Option<PathBuf>, Vec<Engine>)>),
    ChooseFolder(PathBuf),
    /// The user has decided something about this folder, or about being asked.
    AccessChanged,
    /// The user wants to be asked about this command again.
    Forget {
        command: String,
        place: String,
    },
    Rename(String),
    /// Adds a bot, or changes the one with the same ID.
    SaveBot(Bot),
    RemoveBot(BotId),
    RefreshFolder,
    /// The user looks at this conversation now.
    Show(Room),
    Send(Room, String),
    /// With files that the user has added.
    SendWith {
        room: Room,
        text: String,
        files: Vec<Part>,
    },
    /// Whether one of the messages came with this file.
    HasFile(PathBuf, Sender<bool>),
    /// Who would get a message in this conversation.
    Listener(Room, Sender<Bot>),
    /// A task from the board. The bot reads the note first, and the user does not see
    /// it.
    Task {
        room: Room,
        text: String,
        note: String,
    },
    /// Shortens the memory of the bot there to a summary.
    Compact(Room),
    Stop,
    Answer {
        question: u64,
        choice: String,
        /// Whoever answers may not decide anything for good.
        only_once: bool,
    },
    NewChat(Room),
    /// The number tells runs of the agent apart. Messages of old ones do not
    /// count any more.
    Launched(u32, Result<Agent, LaunchError>),
    Message(u32, Message),
    Gone(u32),
    /// The number tells scans of different folders and conversations apart.
    Scanned(u32, Scan),
    /// Where to find the changes of a file from the list. No answer if it is
    /// not there any more.
    FindChange(String, Sender<Found>),
    /// What would happen if the user took something back. Without a path, all of
    /// the last task. No answer if that is not possible now.
    PlanUndo(Option<String>, Sender<PlanView>),
    Undo {
        /// Its number, so that nothing happens that the user has not seen.
        plan: u32,
        /// Also if the user has changed the file after the bots.
        force: bool,
        answer: Sender<ReportView>,
    },
}

#[derive(Debug)]
pub struct Scan {
    pub now: Snapshot,
    /// What is different since the first message.
    pub changes: Vec<Change>,
}

impl Scan {
    /// May take a few seconds.
    pub fn new(folder: &Path, before: Option<&Snapshot>, known: Option<&Snapshot>) -> Self {
        let now = match known.or(before) {
            Some(known) => known.refresh(folder),
            None => Snapshot::take(folder),
        };
        Self {
            changes: before.map_or_else(Vec::new, |before| before.compare(&now)),
            now,
        }
    }
}

/// A changed file, and what it was before.
#[derive(Debug)]
pub struct Found {
    pub folder: PathBuf,
    pub path: PathBuf,
    pub before: Arc<Snapshot>,
}

/// What is different in the folder.
#[derive(Default)]
struct Changes {
    /// The folder before the first message.
    before: Option<Arc<Snapshot>>,
    /// The folder at the last scan.
    now: Option<Arc<Snapshot>>,
    files: Vec<Change>,
    scan: u32,
    /// How many scans have begun.
    started: u64,
    is_scanning: bool,
    /// Something may have changed since the scan has begun.
    is_outdated: bool,
    /// What goes on after a scan, and which one.
    waiting: Vec<(u64, Next)>,
    /// The time in the ledger when the scan for `now` has begun, and when the
    /// one that runs has.
    now_since: u64,
    scan_since: u64,
    /// `now` is from after the last turn.
    is_fresh: bool,
    /// What the bots have done.
    ledger: Ledger,
    /// What tools do that have not finished, by their call.
    open: HashMap<String, Work>,
    /// What the user was asked about, and its number.
    plan: Option<Plan>,
    last_plan: u32,
}

/// Something that needs to know how the folder is.
enum Next {
    Turn,
    /// The user or the rules allow a command, which can change anything.
    Start {
        run: u32,
        request: Value,
        option: String,
        call: String,
        /// The files that will change, if that is all.
        edits: Option<Vec<PathBuf>>,
    },
    Finish(Work),
    /// The user wants to take something back.
    Plan(Option<String>, Sender<PlanView>),
}

/// What a tool may have changed.
#[derive(Default)]
struct Work {
    task: usize,
    /// The engine has waited until the app knew the files.
    asked: bool,
    /// The files that it has named, as they were.
    files: BTreeMap<PathBuf, Before>,
    command: Option<Command>,
}

struct Command {
    name: String,
    before: Arc<Snapshot>,
    /// The time in the ledger.
    since: u64,
}

/// The request to the agent that we wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Initialize,
    Open,
    /// The name of the option.
    Set(&'static str),
    Prompt,
}

/// A permission request that has not been answered.
struct Permission {
    question: u64,
    request: Value,
    call: String,
    /// The option that allows it this time.
    once: String,
    /// The files that will change, if that is all.
    edits: Option<Vec<PathBuf>>,
}

/// What we know about a tool call. It arrives in pieces.
#[derive(Default)]
struct Tool {
    name: String,
    kind: String,
    title: String,
    paths: Vec<PathBuf>,
    command: Option<String>,
    input: Value,
    /// What the bot was told.
    shown: Option<Activity>,
    refused: bool,
    /// By the user, or by the rules that they have chosen.
    allowed: bool,
    /// Where a command runs. Unknown if the engine does not tell.
    place: Option<PathBuf>,
}

/// The session of one bot.
#[derive(Default)]
struct Member {
    /// Outlives the agent, so that the conversation can go on in a new one.
    session: Option<String>,
    /// Whether the running agent has opened the session.
    open: bool,
    /// The options of the open session, as the agent reports them.
    options: Value,
    /// The model of a new session.
    default_model: Option<String>,
    /// The effort of a new session.
    default_effort: Option<String>,
    /// The bot has read who it is, in a message from the user.
    introduced: bool,
    /// A fingerprint of what the bot knows about its skills. `None` if it has none.
    skills: Option<String>,
    /// Skills that the bot does not get. The user knows about them.
    left_out: Vec<String>,
    /// What the user has taken back, and the bot does not know.
    undone: Vec<PathBuf>,
    /// What the engine has counted for the whole session, up to the end of the last turn.
    /// The next turn is the difference.
    spent: Value,
}

/// One conversation, and what was done after the last message in it.
#[derive(Default)]
struct Talk {
    items: Vec<Item>,
    steps: Vec<Step>,
    job: Job,
    /// Who has reported to the boss.
    reported: Vec<BotId>,
    /// Something has ended here while the user was looking elsewhere.
    news: bool,
}

/// A program that plays one or more bots.
struct Running {
    run: u32,
    agent: Agent,
}

/// A message that somebody is writing.
struct Draft {
    id: String,
    text: String,
    /// Where it is in the conversation, once there is something to see.
    item: Option<usize>,
}

pub struct Chat<O> {
    outside: O,
    id: TabId,
    /// Empty until the user gives it one.
    name: String,
    /// The user looks at this tab.
    is_open: bool,
    /// Something is not on the disk yet.
    is_unsaved: bool,
    folder: Option<Folder>,
    trust: Trust,
    /// The bots only read, because nobody may change anything in the folder. The engines
    /// and their sessions have the rules for that.
    only_reads: bool,
    /// The user knows that OpenCode has permissions of its own.
    told_of_old: bool,
    /// The user knows that an engine has opened these without a question.
    told_of: Vec<PathBuf>,
    /// The beginning of the last thing that every bot has said.
    lines: HashMap<BotId, String>,
    /// What the dock shows about them.
    diary: Diary,
    changes: Changes,
    /// Where somebody works, or did last.
    room: Room,
    /// The conversation there.
    talk: Talk,
    /// The other conversations.
    others: HashMap<Room, Talk>,
    /// The one that the user looks at.
    shown: Room,
    phase: Phase,
    /// With `swap`, so save `own_team` instead.
    team: Team,
    swap: Option<Swap>,
    /// Nobody has asked for it yet.
    end: Option<End>,
    /// Bots that are gone, but took part in the conversation.
    former: Vec<Bot>,
    agents: HashMap<Host, Running>,
    /// The one that is being started.
    launching: Option<(u32, Host)>,
    /// How many were started.
    run: u32,
    /// The last option that was set. An agent may ignore that.
    tried: Option<&'static str>,
    members: HashMap<BotId, Member>,
    /// A fingerprint of who the boss thinks is in the team.
    announced: Option<String>,
    /// Whose turn it is.
    active: BotId,
    /// The skills of this turn. What the user changes holds for the next one.
    kit: Kit,
    shelf: Shelf,
    /// With whom the user has worked alone. The boss does not know yet.
    visited: Vec<BotId>,
    /// The team has reached a limit, and the boss sums up.
    closing: bool,
    /// The boss was told that its order was not understood.
    corrected: bool,
    /// Who did not finish the last task. The boss does not know yet.
    interrupted: Option<BotId>,
    /// A report that the boss could not get, because their turn did not start.
    unread: Option<String>,
    /// What was written in this turn.
    drafts: Vec<Draft>,
    /// This turn only shortens the memory of the bot. Whether the engine has said
    /// that it is done.
    compaction: Option<bool>,
    pending: Option<(u64, Pending)>,
    prompt: String,
    /// The last one that is on its way.
    sent: String,
    /// What the user has added to it. They can be big, so nobody keeps them for long.
    files: Vec<Part>,
    sent_files: Vec<Part>,
    tools: HashMap<String, Tool>,
    /// What an engine that never asks has got with the last message. It holds until the
    /// end of the turn, whatever the user decides in the meantime.
    given: Option<codex::Rules>,
    permissions: Vec<Permission>,
    last_question: u64,
    /// The first item that the panel has not seen in its current form.
    changed_from: Option<usize>,
}

impl<O: Outside> Chat<O> {
    pub fn new(outside: O, id: TabId, team: Team, folder: Option<PathBuf>, trust: Trust) -> Self {
        let mut chat = Self {
            outside,
            id,
            name: String::new(),
            is_open: true,
            is_unsaved: true,
            folder: folder.map(|path| Folder::new(path, trust.clone())),
            trust,
            only_reads: false,
            told_of_old: false,
            told_of: Vec::new(),
            changes: Changes::default(),
            room: None,
            talk: Talk::default(),
            others: HashMap::new(),
            shown: None,
            phase: Phase::Ready,
            active: team.boss().id,
            kit: Kit::default(),
            shelf: Shelf::default(),
            team,
            swap: None,
            end: None,
            former: Vec::new(),
            agents: HashMap::new(),
            launching: None,
            run: 0,
            tried: None,
            members: HashMap::new(),
            announced: None,
            visited: Vec::new(),
            closing: false,
            corrected: false,
            interrupted: None,
            lines: HashMap::new(),
            diary: Diary::default(),
            unread: None,
            drafts: Vec::new(),
            compaction: None,
            pending: None,
            prompt: String::new(),
            sent: String::new(),
            files: Vec::new(),
            sent_files: Vec::new(),
            tools: HashMap::new(),
            given: None,
            permissions: Vec::new(),
            last_question: 0,
            changed_from: None,
        };
        chat.look_for_programs();
        chat.fit_to_folder();
        chat
    }

    /// Goes on after a restart. The programs start with the next message, and the
    /// engines still know what was said.
    pub fn restore(outside: O, team: Team, saved: Saved, trust: Trust) -> Self {
        let mut chat = Self::new(outside, saved.id, team, saved.folder, trust);
        chat.name = saved.name;
        chat.former = saved.former;
        chat.announced = saved.announced;
        chat.visited = saved.visited;
        chat.interrupted = saved.interrupted;
        chat.unread = saved.unread;
        for SavedTalk { bot, news, items } in saved.talks {
            let talk = Talk {
                items,
                news,
                ..Talk::default()
            };
            chat.others.insert(bot, talk);
        }
        chat.talk = chat.others.remove(&None).unwrap_or_default();
        for talk in chat.others.values_mut().chain([&mut chat.talk]) {
            chat.last_question = chat.last_question.max(close_questions(&mut talk.items));
            for item in &talk.items {
                if let Item::Agent { bot, text } = item {
                    let line = text.chars().take(MAX_LINE).collect();
                    chat.lines.insert(*bot, line);
                }
            }
        }
        for saved in saved.members {
            let Some(bot) = chat.team.bot(saved.bot) else {
                continue;
            };
            let is_same = bot.engine == saved.engine;
            let member = Member {
                session: Some(saved.session),
                default_model: saved.default_model,
                default_effort: saved.default_effort,
                introduced: saved.introduced,
                skills: saved.skills,
                undone: saved.undone,
                spent: saved.spent,
                ..Member::default()
            };
            chat.members.insert(saved.bot, member);
            if !is_same {
                chat.forget_session(saved.bot, saved.engine);
            }
        }
        if let Some(Working { talk, bot }) = saved.working {
            chat.enter(talk);
            if talk.is_none() && bot != chat.team.boss().id {
                chat.interrupted = Some(bot);
            }
            chat.notice(Notice::Stopped, None);
        }
        if chat.exists(saved.shown) {
            chat.shown = saved.shown;
        }
        // The user may have decided something else since the sessions began.
        chat.limit(saved.only_reads);
        chat.fit_to_folder();
        chat
    }

    /// What has to be on the disk, if there is something new. Nothing that looks
    /// like a key or a password.
    pub fn save(&mut self) -> Option<Saved> {
        if !std::mem::take(&mut self.is_unsaved) {
            return None;
        }
        let rooms = self.others.iter().map(|(room, talk)| (*room, talk));
        let talks = rooms.chain([(self.room, &self.talk)]);
        let talks = talks.filter(|(_, talk)| !talk.items.is_empty());
        let mut talks: Vec<SavedTalk> = talks
            .map(|(bot, talk)| SavedTalk {
                bot,
                news: talk.news,
                items: talk.items.iter().map(without_secrets).collect(),
            })
            .collect();
        talks.sort_by_key(|talk| talk.bot.map(|bot| bot.0));
        let mut members: Vec<SavedMember> = Vec::new();
        for bot in &self.team.bots {
            if let Some(member) = self.members.get(&bot.id)
                && let Some(session) = member.session.clone()
            {
                members.push(SavedMember {
                    bot: bot.id,
                    engine: bot.engine,
                    session,
                    default_model: member.default_model.clone(),
                    default_effort: member.default_effort.clone(),
                    introduced: member.introduced,
                    skills: member.skills.clone(),
                    undone: member.undone.clone(),
                    spent: member.spent.clone(),
                });
            }
        }
        let former = self.former.iter().map(|bot| Bot {
            job: redact(&bot.job),
            ..bot.clone()
        });
        Some(Saved {
            id: self.id,
            team: self.team.id,
            name: redact(&self.name),
            folder: self.folder().map(Path::to_owned),
            only_reads: self.only_reads,
            shown: self.shown,
            talks,
            former: former.collect(),
            members,
            announced: self.announced.clone(),
            visited: self.visited.clone(),
            interrupted: self.interrupted,
            unread: self.unread.as_deref().map(redact),
            working: self.is_busy().then_some(Working {
                talk: self.room,
                bot: self.active,
            }),
        })
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    /// What the engines remember about this tab.
    pub fn sessions(&self) -> Vec<(Engine, String)> {
        let session = |bot: &Bot| {
            let session = self.members.get(&bot.id)?.session.clone()?;
            Some((bot.engine, session))
        };
        self.team.bots.iter().filter_map(session).collect()
    }

    /// Whether the user looks at this tab.
    pub fn set_open(&mut self, is_open: bool) {
        self.is_open = is_open;
    }

    /// Another tab of the team has changed something about it, but not the bots.
    pub fn follow(&mut self, team: &Team) {
        if self.own_team() != *team {
            self.team = team.clone();
            self.apply_swap();
            self.status_changed();
        }
    }

    /// Nobody has said anything yet.
    pub fn is_empty(&self) -> bool {
        self.talks().all(|talk| talk.items.is_empty())
    }

    fn has_file(&self, path: &Path) -> bool {
        let mut items = self.talks().flat_map(|talk| &talk.items);
        items.any(|item| match item {
            Item::User { files, .. } => files.iter().any(|file| file.path == path),
            _ => false,
        })
    }

    fn talks(&self) -> impl Iterator<Item = &Talk> {
        [&self.talk].into_iter().chain(self.others.values())
    }

    /// How the conversation begins.
    fn title(&self) -> String {
        let first = |talk: &Talk| {
            talk.items.iter().find_map(|item| match item {
                Item::User { text, .. } => Some(short(text, MAX_TAB_TITLE)),
                _ => None,
            })
        };
        // The one with the team says most about it.
        let team = self.talk_in(None).and_then(first);
        let title = team.or_else(|| self.talks().find_map(first));
        title.unwrap_or_default()
    }

    /// As it is here. Take `own_team` for another tab.
    pub fn team(&self) -> &Team {
        &self.team
    }

    /// The team as the user has set it up.
    pub fn own_team(&self) -> Team {
        let mut team = self.team.clone();
        if let Some(swap) = &self.swap
            && let Some(bot) = team.bots.iter_mut().find(|bot| bot.id == swap.bot)
        {
            bot.play_with(&swap.own);
        }
        for bot in &mut team.bots {
            bot.only_reads = false;
        }
        team
    }

    /// The team has just come from somewhere else.
    fn apply_swap(&mut self) {
        let Some(swap) = &mut self.swap else {
            return;
        };
        if let Some(bot) = self.team.bots.iter_mut().find(|bot| bot.id == swap.bot) {
            swap.own = bot.player();
            bot.play_with(&swap.here);
        }
    }

    /// Lets one bot work with something else, only in this tab. Nobody may work.
    pub fn swap(&mut self, wish: Option<(BotId, Player)>) {
        let team = self.own_team();
        let before = self.swap.take();
        self.swap = wish.map(|(bot, here)| Swap {
            bot,
            own: here.clone(),
            here,
        });
        let affected = [before.as_ref(), self.swap.as_ref()];
        let affected: Vec<BotId> = affected.into_iter().flatten().map(|it| it.bot).collect();
        for id in affected {
            // Another engine does not know what was said.
            let engine = self.team.bot(id).map(|bot| bot.engine);
            let next = match &self.swap {
                Some(swap) if swap.bot == id => Some(swap.here.engine),
                _ => team.bot(id).map(|bot| bot.engine),
            };
            if let Some(engine) = engine
                && Some(engine) != next
            {
                self.forget_session(id, engine);
            }
        }
        self.team = team;
        self.apply_swap();
        self.limit(self.only_reads);
        self.clean_up();
    }

    /// How the last work has ended. Only answers once.
    pub fn take_end(&mut self) -> Option<End> {
        self.end.take()
    }

    /// Whether the tests of the project may run without a question. The same rules decide
    /// as for a bot that may do everything.
    pub fn may_test(&self, command: &str) -> bool {
        if self.access().is_block() {
            return false;
        }
        let blocks = self.trust.blocks();
        let scene = self.scene(&blocks).map(|scene| Scene {
            may: team::Permissions {
                read: true,
                edit: true,
                run: true,
            },
            ..scene
        });
        scene.is_some_and(|scene| scene.command(command, self.folder()) == Verdict::Pass)
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_ref().map(|folder| folder.path.as_path())
    }

    /// The folder is gone for good, so nobody can work here any more. What was said stays.
    pub fn leave_folder(&mut self) {
        if self.folder.is_some() && !self.is_busy() {
            self.hang_up();
            self.folder = None;
            self.forget_changes();
        }
    }

    /// The user has taken it off the list, so nothing is allowed there any more.
    pub fn forget_folder(&mut self, folder: &Path) {
        if self
            .team
            .allowed
            .iter()
            .any(|allowed| allowed.folder == folder)
        {
            self.team.allowed.retain(|allowed| allowed.folder != folder);
            self.outside.save(&self.own_team());
        }
        if self.folder() == Some(folder) {
            self.rest();
            self.status_changed();
        }
    }

    /// For the list of all tabs.
    pub fn summary(&self) -> TabView {
        TabView {
            id: self.id,
            name: self.name.clone(),
            title: self.title(),
            folder: self.folder.as_ref().map(Folder::display),
            busy: self.is_busy(),
            waiting: self.is_waiting(),
            news: self.talks().any(|talk| talk.news),
            empty: self.is_empty(),
            // The office knows.
            card: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.phase != Phase::Ready
    }

    /// Whether somebody needs the user.
    pub fn is_waiting(&self) -> bool {
        !self.permissions.is_empty()
    }

    /// Whether the bots may work in the folder.
    pub fn is_ready(&self) -> bool {
        self.folder.as_ref().is_some_and(Folder::is_ready)
    }

    /// The user has seen in the dock how the work has ended. That is no answer to a
    /// question.
    pub fn seen(&mut self) {
        self.diary.forget_ends(|end| end.mood != Mood::Waiting);
    }

    /// The user has the conversation in front of them.
    pub fn watched(&mut self) {
        let room = self.shown;
        self.diary.forget_ends(|end| end.room == room);
    }

    /// What the dock shows about one of the team.
    pub fn page(&self, bot: BotId) -> DockPage {
        let page = self.diary.page(bot);
        let end = page.and_then(|page| page.end.as_ref());
        let is_boss = bot == self.team.boss().id;
        let home = (!is_boss).then_some(bot);
        let is_active = self.is_busy() && self.active == bot;
        let permission = self.permissions.first().filter(|_| is_active);
        let question = permission.and_then(|wait| self.question(wait.question));
        let mood = match end {
            _ if question.is_some() => Mood::Waiting,
            _ if is_active => Mood::Working,
            Some(end) => end.mood,
            None => Mood::Free,
        };
        let mut steps = self.talk.steps.iter().rev();
        let step = steps.find(|step| step.status == StepStatus::Running && step.bot == bot);
        let step = step.filter(|_| is_active);
        // An old answer says nothing about the new task.
        let said = match mood {
            Mood::Working => self.drafts.last().map(|draft| draft.text.as_str()),
            Mood::Waiting | Mood::Done => self.lines.get(&bot).map(String::as_str),
            Mood::Free | Mood::Failed => None,
        };
        DockPage {
            mood,
            talk: match end {
                _ if is_active => self.room,
                Some(end) => end.room,
                None => home,
            },
            task: page.map(|page| page.task.clone()).unwrap_or_default(),
            step: step.map(|step| (step.kind, redact(&step.target))),
            said: said
                .map(|text| plain(&redact(text), MAX_SAID))
                .unwrap_or_default(),
            notice: end.and_then(|end| end.notice),
            awaits: (self.is_busy() && is_boss && !is_active && self.room.is_none())
                .then_some(self.active),
            progress: page.and_then(|page| page.progress),
            entries: page
                .map(|page| page.entries.iter().cloned().collect())
                .unwrap_or_default(),
            question: question.cloned(),
            stopping: is_active && self.phase == Phase::Stopping,
            ended: end.map_or(0, |end| end.at),
        }
    }

    fn short_target(&self, call: &str) -> String {
        let tool = self.tools.get(call);
        tool.map_or_else(String::new, |tool| {
            tool.short_target(self.folder(), &self.shelf)
        })
    }

    fn log(&mut self, what: What, target: &str) {
        let target = short(&redact(target), MAX_TITLE);
        self.diary.log(self.active, what, target);
    }

    /// What changed since the last call.
    pub fn update(&mut self) -> Option<Update> {
        let first = self.changed_from.take()?;
        let folder = self.folder.as_ref().map(|folder| FolderView {
            path: folder.display(),
            exists: folder.exists,
            git: folder.git,
            trusted: self.trust.is_agreed_to(&folder.path),
            programs: folder
                .new_programs()
                .map(|file| reveal(&file.display().to_string()))
                .collect(),
            ready: folder.is_ready(),
            access: folder.rule().access,
            because_of: folder.rule().because_of.map(|path| display(&path)),
        });
        let empty = Talk::default();
        let shown = self.talk_in(self.shown).unwrap_or(&empty);
        let team = self.talk_in(None).unwrap_or(&empty);
        let rooms = self.others.iter().map(|(room, talk)| (*room, talk));
        let rooms = rooms.chain([(self.room, &self.talk)]);
        Some(Update {
            status: Status {
                folder,
                bots: self.own_team().bots,
                swap: self.swap.as_ref().map(|swap| (swap.bot, swap.here.clone())),
                former: self.former.clone(),
                phase: self.phase,
                active: self.active,
                waiting: self.is_waiting(),
                talk: self.shown,
                place: self.room,
                news: rooms
                    .filter(|(_, talk)| talk.news)
                    .map(|(room, _)| room)
                    .collect(),
                reported: team.reported.clone(),
                interrupted: self.interrupted,
                lines: self.lines.clone(),
                orders: Count {
                    used: shown.job.orders,
                    limit: MAX_ORDERS,
                },
                fixes: Count {
                    used: shown.job.fixes,
                    limit: MAX_FIXES,
                },
                steps: shown.steps.clone(),
                changes: self.changes_view(),
                unasked: self.is_unasked(),
                allowed: self
                    .allowed_here()
                    .map(|allowed| AllowedView {
                        command: allowed.command.clone(),
                        place: allowed.place.display().to_string(),
                        here: allowed.place == allowed.folder,
                    })
                    .collect(),
            },
            first,
            items: shown.items[first..].to_vec(),
        })
    }

    pub fn handle(&mut self, input: Input) {
        match input {
            Input::Load => self.show(self.shown),
            Input::Name(name) => {
                self.name = team::clean(&name);
                self.status_changed();
            }
            Input::Where(answer) => {
                let folder = self.folder.as_ref().filter(|folder| folder.exists);
                let folder = folder.map(|folder| folder.path.clone());
                // Only fails when nobody waits any more.
                let _ = answer.send((folder, engines(&self.team)));
            }
            Input::Show(room) => self.show(room),
            // The user has only decided something about it.
            Input::ChooseFolder(path) if self.folder() == Some(&path) => {
                self.refresh_folder();
                self.status_changed();
            }
            Input::ChooseFolder(path) if self.phase == Phase::Ready => {
                self.forget_everything();
                self.hang_up();
                self.told_of_old = false;
                self.told_of.clear();
                self.folder = Some(Folder::new(path.clone(), self.trust.clone()));
                self.team.folder = Some(path);
                self.outside.save(&self.own_team());
                self.look_for_programs();
                self.fit_to_folder();
            }
            Input::AccessChanged => self.access_changed(),
            Input::Forget { command, place } => {
                let folder = self.folder().map(Path::to_owned);
                self.team.allowed.retain(|allowed| {
                    let is_here = Some(&allowed.folder) == folder.as_ref();
                    let is_there = allowed.place.display().to_string() == place;
                    !(is_here && is_there && allowed.command == command)
                });
                self.outside.save(&self.own_team());
                self.status_changed();
            }
            Input::Rename(name) => {
                self.team.name = team::clean(&name);
                self.outside.save(&self.own_team());
                self.status_changed();
            }
            Input::SaveBot(bot) if self.phase == Phase::Ready => self.save_bot(bot),
            Input::RemoveBot(bot) if self.phase == Phase::Ready => self.remove_bot(bot),
            Input::RefreshFolder => {
                self.refresh_folder();
                self.look_for_changes();
            }
            Input::Scanned(scan, result) => self.scanned(scan, result),
            Input::FindChange(path, answer) => self.find_change(&path, &answer),
            Input::PlanUndo(path, answer) if self.phase == Phase::Ready => {
                self.in_turn(Next::Plan(path, answer));
            }
            Input::Undo {
                plan,
                force,
                answer,
            } if self.phase == Phase::Ready => self.undo(plan, force, &answer),
            Input::Send(room, text) if self.phase == Phase::Ready => {
                self.send(room, &text, "", Vec::new());
            }
            Input::SendWith { room, text, files } if self.phase == Phase::Ready => {
                self.send(room, &text, "", files);
            }
            Input::HasFile(path, answer) => {
                // Only fails when nobody waits any more.
                let _ = answer.send(self.has_file(&path));
            }
            Input::Listener(room, answer) => {
                let id = room.unwrap_or(self.team.boss().id);
                if let Some(bot) = self.team.bot(id) {
                    let _ = answer.send(bot.clone());
                }
            }
            Input::Task { room, text, note } if self.phase == Phase::Ready => {
                self.send(room, &text, &note, Vec::new());
            }
            Input::Compact(room) if self.phase == Phase::Ready => self.compact(room),
            Input::Stop => self.stop(),
            Input::Answer {
                question,
                choice,
                only_once,
            } => self.answer(question, &choice, only_once),
            Input::NewChat(room) if self.phase == Phase::Ready => self.new_chat(room),
            // The buttons are disabled, but a click may have been on its way.
            Input::ChooseFolder(_)
            | Input::Send(..)
            | Input::SendWith { .. }
            | Input::Task { .. }
            | Input::Compact(_)
            | Input::PlanUndo(..)
            | Input::Undo { .. }
            | Input::NewChat(_)
            | Input::SaveBot(_)
            | Input::RemoveBot(_) => {}
            Input::Launched(run, result) => self.launched(run, result),
            Input::Message(run, message) => self.message(run, message),
            Input::Gone(run) => self.gone(run),
        }
    }

    /// Something in the conversation where somebody works.
    fn changed(&mut self, index: usize) {
        if self.shown == self.room {
            self.draw_from(index);
        } else {
            self.status_changed();
        }
    }

    pub fn status_changed(&mut self) {
        let shown = self.talk_in(self.shown);
        self.draw_from(shown.map_or(0, |talk| talk.items.len()));
    }

    fn redraw(&mut self) {
        self.draw_from(0);
    }

    fn draw_from(&mut self, index: usize) {
        let first = self.changed_from.map_or(index, |first| first.min(index));
        self.changed_from = Some(first);
        self.is_unsaved = true;
    }

    // The changes in the folder.

    fn changes_view(&self) -> ChangesView {
        let Changes {
            before,
            files,
            ledger,
            ..
        } = &self.changes;
        ChangesView {
            files: files
                .iter()
                .take(MAX_CHANGES)
                .map(|change| ChangeView {
                    path: reveal(&change.path.display().to_string()),
                    kind: change.kind,
                    lines: change.lines,
                    undo: ledger.has(&change.path),
                })
                .collect(),
            last_task: ledger.last_task().map(|text| short(text, MAX_TITLE)),
            total: files.len(),
            partial: before.as_ref().is_some_and(|before| before.is_partial()),
        }
    }

    /// The files, and for each whether a bot of this conversation has changed it for
    /// sure, or perhaps, or not as far as we know.
    pub fn changed_files(&self) -> impl Iterator<Item = (ChangeView, Option<bool>)> {
        let files = self.changes.files.iter().take(MAX_CHANGES);
        let shown = self.changes_view().files.into_iter();
        shown.zip(files.map(|change| self.changes.ledger.is_sure(&change.path)))
    }

    /// How the panel calls a file of the folder, and whether the bots have changed it so
    /// that it can perhaps be taken back.
    pub fn name_of(&self, path: &Path) -> (String, bool) {
        let mut files = self.changes.files.iter();
        let known = files.find(|change| change.path == path);
        let path = known.map_or(path, |change| &change.path);
        let undo = known.is_some() && self.changes.ledger.has(path);
        (reveal(&path.display().to_string()), undo)
    }

    /// As if somebody had made this file. With a command, a bot has perhaps done it.
    #[cfg(test)]
    pub fn pretend(&mut self, path: &str, author: Option<Option<&str>>) {
        let path = PathBuf::from(path);
        let kind = super::changes::ChangeKind::Added;
        let lines = super::changes::Lines::Binary;
        self.changes.files.push(Change {
            path: path.clone(),
            kind,
            lines,
        });
        if let Some(during) = author {
            let ledger = &mut self.changes.ledger;
            ledger.begin("task");
            ledger.record(0, path, Before::Unknown, None, during.map(str::to_owned));
        }
    }

    /// As if it had always been about this folder.
    #[cfg(test)]
    pub fn pretend_in(&mut self, folder: &Path) {
        self.folder.as_mut().unwrap().path = folder.to_owned();
    }

    /// Whether there are more changes than it tells about.
    pub fn has_more_changes(&self) -> bool {
        let before = self.changes.before.as_ref();
        self.changes.files.len() > MAX_CHANGES || before.is_some_and(|before| before.is_partial())
    }

    fn scan(&mut self) {
        let Some(folder) = &self.folder else {
            return;
        };
        let changes = &mut self.changes;
        if changes.is_scanning {
            changes.is_outdated = true;
            return;
        }
        changes.is_scanning = true;
        changes.started += 1;
        changes.scan_since = changes.ledger.now();
        let (before, now) = (changes.before.clone(), changes.now.clone());
        self.outside.scan(changes.scan, &folder.path, before, now);
    }

    /// Goes on when it is known how the folder is from here on.
    fn after_scan(&mut self, next: Next) {
        self.scan();
        // One that runs already may have missed something.
        let extra = u64::from(self.changes.is_outdated);
        self.changes
            .waiting
            .push((self.changes.started + extra, next));
    }

    fn look_for_changes(&mut self) {
        if self.changes.before.is_some() {
            self.scan();
        }
    }

    fn scanned(&mut self, scan: u32, result: Scan) {
        if scan != self.changes.scan {
            return;
        }
        self.changes.is_scanning = false;
        let now = Arc::new(result.now);
        self.changes.before.get_or_insert_with(|| now.clone());
        self.changes.now = Some(now);
        self.changes.now_since = self.changes.scan_since;
        self.changes.is_fresh = true;
        if result.changes != self.changes.files {
            self.changes.files = result.changes;
            self.status_changed();
        }
        let done = self.changes.started;
        let is_outdated = std::mem::take(&mut self.changes.is_outdated);
        let waiting = std::mem::take(&mut self.changes.waiting);
        let (ready, waiting): (Vec<_>, Vec<_>) =
            waiting.into_iter().partition(|(scan, _)| *scan <= done);
        self.changes.waiting = waiting;
        for (_, next) in ready {
            self.go_on(next);
        }
        if is_outdated && !self.changes.is_scanning {
            self.scan();
        }
    }

    fn go_on(&mut self, next: Next) {
        match next {
            Next::Turn => self.start_turn(),
            Next::Start {
                run,
                request,
                option,
                call,
                edits,
            } => {
                let host = self.host();
                let is_it = |running: &&Running| running.run == run;
                if self.agents.get(&host).filter(is_it).is_none() {
                    return;
                }
                // Before it has asked, nobody could know when it begins.
                self.changes
                    .open
                    .retain(|known, work| *known != call || work.asked);
                match &edits {
                    Some(edits) => self.open_files(&call, edits),
                    None => self.open_command(&call),
                }
                if let Some(work) = self.changes.open.get_mut(&call) {
                    work.asked = true;
                }
                if let Some(agent) = self.agent() {
                    agent.respond(&request, selected(&option));
                }
            }
            Next::Finish(work) => self.close_command(work),
            Next::Plan(path, answer) if self.phase == Phase::Ready => {
                self.plan_undo(path, &answer);
            }
            // Somebody works again.
            Next::Plan(..) => {}
        }
    }

    // What the bots do to the files.

    /// Lets a tool work, once it is known how the files are now.
    fn allow(&mut self, request: Value, option: String, call: String, edits: Option<Vec<PathBuf>>) {
        let tool = &self.tools[&call];
        let only_looks = matches!(
            tool.step_kind(),
            StepKind::Read | StepKind::Search | StepKind::Fetch
        );
        if edits.is_none() && only_looks {
            if let Some(agent) = self.agent() {
                agent.respond(&request, selected(&option));
            }
            return;
        }
        let names_files = tool.step_kind() == StepKind::Edit && !tool.paths.is_empty();
        let edits = edits.or_else(|| names_files.then(|| tool.paths.clone()));
        let run = self.agents.get(&self.host()).map(|running| running.run);
        let is_command = edits.is_none();
        let next = Next::Start {
            run: run.unwrap_or_default(),
            request,
            option,
            call,
            edits,
        };
        if is_command {
            self.after_scan(next);
        } else {
            self.in_turn(next);
        }
    }

    /// Goes on at once, unless the work before it is not written down yet.
    fn in_turn(&mut self, next: Next) {
        match self.changes.waiting.last() {
            Some(&(scan, _)) => self.changes.waiting.push((scan, next)),
            None => self.go_on(next),
        }
    }

    fn work(&mut self, call: &str) -> &mut Work {
        let task = self.changes.ledger.task();
        let work = self.changes.open.entry(call.to_owned());
        work.or_insert_with(|| Work {
            task,
            ..Work::default()
        })
    }

    /// The path in the folder, if it is there.
    fn inner(&self, path: &Path) -> Option<PathBuf> {
        let folder = &self.folder.as_ref()?.path;
        let is_plain = |part: Component| matches!(part, Component::Normal(_));
        let inner = path.strip_prefix(folder).ok();
        if let Some(inner) = inner.filter(|inner| inner.components().all(is_plain)) {
            return Some(inner.to_owned());
        }
        // Either of them may be written with links.
        let real = resolve(path.parent()?)?.join(path.file_name()?);
        let inner = real.strip_prefix(folder.canonicalize().ok()?).ok()?;
        Some(inner.to_owned())
    }

    fn open_files(&mut self, call: &str, paths: &[PathBuf]) {
        let Some(folder) = self.folder.as_ref().map(|folder| folder.path.clone()) else {
            return;
        };
        for path in paths {
            let Some(path) = self.inner(path) else {
                continue;
            };
            let before = match File::look(&folder, &path) {
                Some(file) => Before::File(file),
                None if folder.join(&path).symlink_metadata().is_ok() => Before::Unknown,
                None => Before::Missing,
            };
            self.work(call).files.entry(path).or_insert(before);
        }
    }

    fn open_command(&mut self, call: &str) {
        let (Some(before), Some(tool)) = (self.changes.now.clone(), self.tools.get(call)) else {
            return;
        };
        let command = Command {
            name: reveal(tool.command.as_ref().unwrap_or(&tool.title)),
            before,
            since: self.changes.now_since,
        };
        // Another part of the same call may have begun before.
        self.work(call).command.get_or_insert(command);
    }

    /// An engine has begun something without asking. All that is known is how
    /// the folder was a moment ago.
    fn began_unasked(&mut self, call: &str) {
        let tool = &self.tools[call];
        if self.changes.open.contains_key(call) || tool.refused {
            return;
        }
        if tool.kind == "execute" {
            return self.open_command(call);
        }
        let Some(now) = self.changes.now.clone() else {
            return;
        };
        if tool.step_kind() != StepKind::Edit {
            return;
        }
        let paths = tool.paths.clone();
        let paths: Vec<PathBuf> = paths.iter().filter_map(|path| self.inner(path)).collect();
        if paths.is_empty() {
            return;
        }
        self.open_command(call);
        for path in paths {
            let known = self
                .changes
                .ledger
                .left_since(self.changes.now_since, &path);
            let before = known.unwrap_or_else(|| before(&now, &path));
            self.work(call).files.insert(path, before);
        }
    }

    /// A tool is done, or will never say so.
    fn finish_work(&mut self, call: &str, has_failed: bool) {
        let Some(mut work) = self.changes.open.remove(call) else {
            return;
        };
        let Some(folder) = self.folder.as_ref().map(|folder| folder.path.clone()) else {
            return;
        };
        let tool = self.tools.get(call);
        if !work.asked && (has_failed || tool.is_none_or(|tool| tool.refused)) {
            // It has hardly run, so whatever has changed is from the user.
            return;
        }
        let only_edits =
            !work.files.is_empty() && tool.is_some_and(|tool| tool.step_kind() == StepKind::Edit);
        // The files that it has named are known at once. Without a command, it
        // has asked first, and nobody else can have changed them.
        let name = work.command.as_ref().map(|command| command.name.clone());
        for (path, before) in std::mem::take(&mut work.files) {
            let after = File::look(&folder, &path);
            let during = name.clone();
            let ledger = &mut self.changes.ledger;
            ledger.record(work.task, path, before, after, during);
        }
        if work.command.is_some() && !only_edits {
            self.after_scan(Next::Finish(work));
        }
    }

    fn finish_all_work(&mut self) {
        let calls: Vec<String> = self.changes.open.keys().cloned().collect();
        for call in calls {
            self.finish_work(&call, false);
        }
    }

    fn close_command(&mut self, work: Work) {
        let (Some(command), Some(now)) = (work.command, self.changes.now.clone()) else {
            return;
        };
        let ledger = &mut self.changes.ledger;
        for path in command.before.differences(&now) {
            // Another tool may have worked at the same time.
            let known = ledger.left_since(command.since, path);
            let before = known.unwrap_or_else(|| before(&command.before, path));
            let after = now.get(path).cloned();
            let during = Some(command.name.clone());
            ledger.record(work.task, path.to_owned(), before, after, during);
        }
        self.status_changed();
    }

    fn plan_undo(&mut self, path: Option<String>, answer: &Sender<PlanView>) {
        let Some(folder) = &self.folder else {
            return;
        };
        let target = match path {
            None => Target::LastTask,
            Some(path) => {
                let mut files = self.changes.files.iter();
                let is_it = |change: &&Change| reveal(&change.path.display().to_string()) == path;
                let Some(change) = files.find(is_it) else {
                    return;
                };
                Target::File(change.path.clone())
            }
        };
        let plan = self.changes.ledger.plan(&folder.path, &target);
        self.changes.last_plan += 1;
        let show = |path: &Path| reveal(&path.display().to_string());
        let files = plan.files.iter().map(|step| UndoView {
            path: show(&step.path),
            action: step.action,
            obstacle: step.obstacle,
            during: step.during.clone(),
            keeps_yours: step.keeps_yours,
        });
        // Only fails when nobody waits any more.
        let _ = answer.send(PlanView {
            id: self.changes.last_plan,
            files: files.collect(),
        });
        self.changes.plan = Some(plan);
        // It may have found out that something is already as it was.
        self.status_changed();
    }

    fn undo(&mut self, id: u32, force: bool, answer: &Sender<ReportView>) {
        let Some(folder) = self.folder.as_ref().map(|folder| folder.path.clone()) else {
            return;
        };
        let plan = self.changes.plan.take();
        let Some(plan) = plan.filter(|_| id == self.changes.last_plan) else {
            return;
        };
        let Report { done, kept } = self.changes.ledger.undo(&folder, plan, force);
        let members = self.members.values_mut();
        for member in members.filter(|member| member.session.is_some()) {
            member.undone.extend(done.iter().cloned());
        }
        let show = |path: &Path| reveal(&path.display().to_string());
        let _ = answer.send(ReportView {
            done: done.iter().map(|path| show(path)).collect(),
            kept: kept
                .iter()
                .map(|(path, obstacle)| (show(path), *obstacle))
                .collect(),
        });
        self.status_changed();
        self.look_for_changes();
    }

    fn forget_changes(&mut self) {
        let scan = self.changes.scan + 1;
        self.changes = Changes {
            scan,
            // A question about the old changes may still be open.
            last_plan: self.changes.last_plan + 1,
            ..Changes::default()
        };
        self.status_changed();
    }

    fn find_change(&self, path: &str, answer: &Sender<Found>) {
        let mut files = self.changes.files.iter();
        let is_it = |change: &&Change| reveal(&change.path.display().to_string()) == path;
        if let (Some(folder), Some(before), Some(change)) =
            (&self.folder, &self.changes.before, files.find(is_it))
        {
            // Only fails when nobody waits any more.
            let _ = answer.send(Found {
                folder: folder.path.clone(),
                path: change.path.clone(),
                before: before.clone(),
            });
        }
    }

    // The conversations.

    /// `None` if nothing was said there.
    fn talk_in(&self, room: Room) -> Option<&Talk> {
        if room == self.room {
            Some(&self.talk)
        } else {
            self.others.get(&room)
        }
    }

    fn talk_in_mut(&mut self, room: Room) -> Option<&mut Talk> {
        if room == self.room {
            Some(&mut self.talk)
        } else {
            self.others.get_mut(&room)
        }
    }

    fn exists(&self, room: Room) -> bool {
        room.is_none_or(|bot| self.team.bot(bot).is_some())
    }

    fn show(&mut self, room: Room) {
        if !self.exists(room) {
            return;
        }
        self.shown = room;
        if let Some(talk) = self.talk_in_mut(room) {
            talk.news = false;
        }
        self.redraw();
    }

    /// The next work happens there.
    fn enter(&mut self, room: Room) {
        if room == self.room {
            return;
        }
        let next = self.others.remove(&room).unwrap_or_default();
        let last = std::mem::replace(&mut self.talk, next);
        self.others.insert(self.room, last);
        self.room = room;
        // They say where they are in the last one.
        self.drafts.clear();
    }

    /// Nothing is left of it.
    fn clear(&mut self, room: Room) {
        if room == self.room {
            self.start_over();
            self.talk = Talk::default();
        } else {
            self.others.remove(&room);
        }
    }

    fn push(&mut self, item: Item) {
        self.changed(self.talk.items.len());
        self.talk.items.push(item);
    }

    fn notice(&mut self, code: Notice, detail: Option<String>) {
        let engine = self.current().engine;
        self.push(Item::Notice {
            code,
            engine,
            detail,
        });
    }

    fn refresh_folder(&mut self) {
        if let Some(folder) = &mut self.folder {
            let look = |folder: &Folder| {
                let programs = folder.new_programs().map(Path::to_owned);
                (folder.git, programs.collect::<Vec<_>>())
            };
            let before = look(folder);
            folder.refresh();
            folder.look_for_programs(&engines(&self.team));
            if look(folder) != before {
                self.status_changed();
            }
        }
    }

    fn look_for_programs(&mut self) {
        if let Some(folder) = &mut self.folder {
            folder.look_for_programs(&engines(&self.team));
        }
    }

    /// The one whose turn it is. Bots only change between turns.
    fn current(&self) -> &Bot {
        self.team.bot(self.active).unwrap_or(self.team.boss())
    }

    fn host(&self) -> Host {
        self.current().engine.host(self.active)
    }

    fn agent(&mut self) -> Option<&mut Agent> {
        let host = self.host();
        self.agents.get_mut(&host).map(|running| &mut running.agent)
    }

    fn save_bot(&mut self, bot: Bot) {
        let id = bot.id;
        let before = self.team.bot(id).cloned();
        if !self.team.save(bot) {
            return;
        }
        if self.swap.as_ref().is_some_and(|swap| swap.bot == id) {
            self.apply_swap();
        }
        self.limit(self.only_reads);
        self.outside.save(&self.own_team());
        let now = self.team.bot(id).expect("just saved");
        let engine = now.engine;
        let rules = |bot: &Bot| (bot.role, bot.permissions());
        let is_same_role = |before: &Bot| rules(before) == rules(now);
        let is_known = |before: &Bot| {
            is_same_role(before) && before.name() == now.name() && before.job == now.job
        };
        let needs_restart = !before.as_ref().is_some_and(is_known);
        if let Some(before) = before
            && !(is_same_role(&before) && before.engine == engine)
        {
            // Another engine does not know the session, and in another role
            // the rules of the session would be wrong.
            self.forget_session(id, before.engine);
        }
        if needs_restart {
            // They have read about the bot when they started.
            for engine in Engine::ALL {
                self.hang_up_on(engine.host(id));
            }
        }
        self.clean_up();
    }

    fn remove_bot(&mut self, id: BotId) {
        let Some(bot) = self.team.remove(id) else {
            return;
        };
        self.swap.take_if(|swap| swap.bot == id);
        self.outside.save(&self.own_team());
        self.forget_session(id, bot.engine);
        self.hang_up_on(Host::OpenCode);
        self.clear(Some(id));
        self.enter(None);
        self.others.remove(&Some(id));
        if self.shown == Some(id) {
            self.shown = None;
        }
        self.visited.retain(|visited| *visited != id);
        if !self.talk.items.is_empty() {
            self.former.push(bot);
        }
        self.clean_up();
    }

    /// The bot starts with a new memory. The conversations that it took part in
    /// stay, and say so.
    fn forget_session(&mut self, id: BotId, engine: Engine) {
        self.close_session(id, engine);
        self.lines.remove(&id);
        self.diary.forget(id);
        let member = self.members.remove(&id);
        let is_boss = id == self.team.boss().id;
        if is_boss {
            self.announced = None;
        }
        if member.is_none_or(|member| member.session.is_none()) {
            return;
        }
        let notice = Item::Notice {
            code: Notice::NewMemory,
            engine,
            detail: None,
        };
        // The others get everything they need with every task.
        let rooms = [Some(id)].into_iter().chain(is_boss.then_some(None));
        for room in rooms {
            if let Some(talk) = self.talk_in_mut(room)
                && talk.items.last().is_some_and(|last| *last != notice)
            {
                talk.items.push(notice.clone());
            }
        }
        self.redraw();
    }

    /// After the team has changed.
    fn clean_up(&mut self) {
        let bots = self.team.bots.iter();
        let used: Vec<Host> = bots.map(|bot| bot.engine.host(bot.id)).collect();
        let hosts: Vec<Host> = self.agents.keys().copied().collect();
        for host in hosts.into_iter().filter(|host| !used.contains(host)) {
            self.hang_up_on(host);
        }
        self.look_for_programs();
        // The conversation shows their names and colors.
        self.redraw();
    }

    /// Also finds those who are gone.
    fn anybody(&self, id: BotId) -> Option<&Bot> {
        let mut former = self.former.iter();
        self.team
            .bot(id)
            .or_else(|| former.find(|bot| bot.id == id))
    }

    // The user's side.

    fn send(&mut self, room: Room, text: &str, note: &str, files: Vec<Part>) {
        self.refresh_folder();
        self.fit_to_folder();
        let text = text.trim();
        let is_ready = self.folder.as_ref().is_some_and(Folder::is_ready);
        if text.is_empty() || !is_ready || !self.exists(room) {
            return;
        }
        let interrupted = self.interrupted.and_then(|bot| self.anybody(bot));
        self.prompt = match (room, &self.unread, interrupted) {
            (None, Some(report), _) => format!("{report}\n\n{text}"),
            (None, None, Some(bot)) => orders::after_interruption(bot, text),
            _ => text.to_owned(),
        };
        if !note.is_empty() {
            self.prompt = format!("[{note}]\n\n{}", self.prompt);
        }
        self.end = None;
        self.enter(room);
        self.push(Item::User {
            text: text.to_owned(),
            files: files.iter().map(|part| part.file.clone()).collect(),
        });
        self.files = files;
        self.outside.count(Fact::Message);
        self.start_over();
        self.changes.ledger.begin(text);
        self.changes.plan = None;
        self.changes.is_fresh = false;
        self.active = room.unwrap_or(self.team.boss().id);
        self.diary.forget_ends(|_| true);
        self.diary.begin(self.active, title_of(text));
        self.phase = Phase::Starting;
        self.start_turn();
    }

    /// Nobody works in this turn, so the last task and its changes stay as they are.
    fn compact(&mut self, room: Room) {
        self.refresh_folder();
        self.fit_to_folder();
        let is_ready = self.folder.as_ref().is_some_and(Folder::is_ready);
        if !is_ready || !self.exists(room) {
            return;
        }
        self.enter(room);
        self.active = room.unwrap_or(self.team.boss().id);
        if self.session().is_none() {
            return self.notice(Notice::NotCompacted, None);
        }
        self.drafts.clear();
        self.prompt.clear();
        self.compaction = Some(false);
        self.phase = Phase::Starting;
        self.start_turn();
    }

    fn compacted(&mut self, is_confirmed: bool) {
        let engine = self.current().engine;
        let said = self.drafts.last().map(|draft| draft.text.trim().to_owned());
        let said = said.filter(|text| !text.is_empty() && !is_confirmed);
        // Antigravity does not say it in a way that we know.
        if !is_confirmed && engine != Engine::Antigravity {
            self.notice(Notice::NotCompacted, said);
            return self.end_job(Outcome::Failure);
        }
        // The summary may have left out who they are, and who is in the team.
        self.member().introduced = false;
        self.member().skills = None;
        if self.is_boss() {
            self.announced = None;
        }
        self.notice(Notice::Compacted, said);
        self.end_job(Outcome::Success);
    }

    /// Forgets the work on the last message in this conversation.
    fn start_over(&mut self) {
        self.active = self.team.boss().id;
        self.talk.job = Job::default();
        self.talk.reported.clear();
        self.closing = false;
        self.corrected = false;
        self.talk.steps.clear();
        self.tools.clear();
        self.drafts.clear();
    }

    fn stop(&mut self) {
        match self.phase {
            Phase::Ready => {}
            Phase::Working if self.is_prompted() => {
                self.cancel_permissions();
                let session = json!({ "sessionId": self.session() });
                if let Some(agent) = self.agent() {
                    agent.notify("session/cancel", session);
                }
                self.phase = Phase::Stopping;
                self.status_changed();
            }
            // Nothing to lose yet, or the agent does not react. The sessions
            // can be opened again.
            Phase::Starting | Phase::Working | Phase::Stopping => {
                if let Some(agent) = self.hang_up_on(self.host()) {
                    agent.kill();
                }
                self.notice(Notice::Stopped, None);
                self.end_job(Outcome::Cancelled);
            }
        }
    }

    /// Whether the agent is working on a prompt.
    fn is_prompted(&self) -> bool {
        matches!(self.pending, Some((_, Pending::Prompt)))
    }

    fn answer(&mut self, question: u64, choice: &str, only_once: bool) {
        let is_it = |permission: &Permission| permission.question == question;
        let Some(index) = self.permissions.iter().position(is_it) else {
            return;
        };
        let Some(kind) = self.question(question).and_then(|question| {
            let mut options = question.options.iter();
            let option = options.find(|option| option.id == choice)?;
            Some(option.kind.clone())
        }) else {
            return;
        };
        if only_once && !kind.ends_with("_once") {
            return;
        }
        let Permission {
            request,
            call,
            once,
            edits,
            ..
        } = self.permissions.remove(index);
        let is_allowed = kind.starts_with("allow");
        if let Some(tool) = self.tools.get_mut(&call) {
            tool.allowed = is_allowed;
            tool.refused = !is_allowed;
        }
        let choice = if choice == ALWAYS {
            self.remember(&call);
            once
        } else {
            choice.to_owned()
        };
        if is_allowed {
            self.allow(request, choice, call.clone(), edits);
        } else if let Some(agent) = self.agent() {
            agent.respond(&request, selected(&choice));
        }
        let what = match self.tools.get(&call) {
            Some(tool) if is_allowed => What::Step(tool.step_kind()),
            _ => What::Event(Event::Refused),
        };
        let target = self.short_target(&call);
        self.log(what, &target);
        self.settle(question, kind);
        if self.permissions.is_empty() {
            self.tell_bot(BotEvent::Waiting(false));
        }
        self.show_tool(&call);
    }

    fn new_chat(&mut self, room: Room) {
        let boss = self.team.boss().id;
        for bot in self.team.bots.clone() {
            let is_affected = match room {
                Some(id) => bot.id == id,
                // Those with whom the user talks alone would lose that as well.
                None => {
                    let talk = self.talk_in(Some(bot.id));
                    bot.id == boss || talk.is_none_or(|talk| talk.items.is_empty())
                }
            };
            if is_affected {
                self.forget_session(bot.id, bot.engine);
            }
        }
        self.clear(room);
        self.diary.forget_ends(|end| end.room == room);
        if room.is_none() {
            self.former.clear();
            self.interrupted = None;
            self.unread = None;
            self.visited.clear();
            self.forget_changes();
        }
        self.redraw();
    }

    /// All conversations, because they were about another folder.
    fn forget_everything(&mut self) {
        self.others.clear();
        self.clear(self.room);
        for bot in self.team.bots.clone() {
            self.forget_session(bot.id, bot.engine);
        }
        self.new_chat(None);
    }

    /// The engine can forget what it needed for the session.
    fn close_session(&mut self, bot: BotId, engine: Engine) {
        if let (Some(running), Some(member)) = (
            self.agents.get_mut(&engine.host(bot)),
            self.members.get_mut(&bot),
        ) && let (true, Some(session)) = (member.open, &member.session)
        {
            let params = json!({ "sessionId": session });
            running.agent.request("session/close", params);
        }
    }

    /// Ends the agents that wait, for example because there is a new version.
    pub fn rest(&mut self) {
        if !self.is_busy() {
            self.hang_up();
        }
    }

    /// Ends all agents without hurry. Nothing is going on.
    fn hang_up(&mut self) {
        let hosts: Vec<Host> = self.agents.keys().copied().collect();
        for host in hosts {
            self.hang_up_on(host);
        }
        self.launching = None;
    }

    /// Forgets an agent. It ends when the result is dropped.
    fn hang_up_on(&mut self, host: Host) -> Option<Agent> {
        self.launching.take_if(|(_, launching)| *launching == host);
        if host == self.host() {
            self.pending = None;
        }
        for bot in &self.team.bots {
            if let Some(member) = self.members.get_mut(&bot.id)
                && bot.engine.host(bot.id) == host
            {
                member.open = false;
            }
        }
        self.agents.remove(&host).map(|running| running.agent)
    }

    /// Whether it is the turn of the boss.
    fn is_boss(&self) -> bool {
        self.active == self.team.boss().id
    }

    fn member(&mut self) -> &mut Member {
        self.members.entry(self.active).or_default()
    }

    /// The session of the one whose turn it is.
    fn session(&self) -> Option<&str> {
        self.members.get(&self.active)?.session.as_deref()
    }

    fn tell_bot(&mut self, event: BotEvent) {
        let member = self.members.get(&self.active);
        let session = member.and_then(|member| member.session.as_deref());
        let engine = self.current().engine;
        self.outside.bot(self.active, engine, session, event);
    }

    // Getting the agent ready.

    fn launched(&mut self, run: u32, result: Result<Agent, LaunchError>) {
        let Some((_, host)) = self.launching.take_if(|(launching, _)| *launching == run) else {
            return;
        };
        match result {
            Ok(agent) => {
                self.agents.insert(host, Running { run, agent });
                let version = env!("CARGO_PKG_VERSION");
                let params = json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "clientCapabilities": {
                        "fs": { "readTextFile": false, "writeTextFile": false },
                        "terminal": false,
                    },
                    "clientInfo": { "name": "nobebot", "title": "NobeBot", "version": version },
                });
                self.request(Pending::Initialize, "initialize", params);
            }
            Err(LaunchError::NotInstalled) => self.fail(Notice::NotInstalled, None),
            Err(LaunchError::Failed(error)) => self.fail(Notice::Failed, Some(error)),
        }
    }

    fn open_session(&mut self) {
        let folder = self.folder.as_ref().map(|folder| &folder.path);
        let mut params = json!({ "cwd": folder, "mcpServers": [] });
        let method = match self.session() {
            Some(session) => {
                params["sessionId"] = session.into();
                // For the engines whose adapters are ours.
                if matches!(self.current().engine, Engine::Claude | Engine::Codex) {
                    let spent = self.members.get(&self.active).map(|member| &member.spent);
                    params["_meta"] = json!({ "nobebot": { "spent": spent } });
                }
                "session/resume"
            }
            None => {
                // The others got them when they started.
                if matches!(self.host(), Host::Antigravity(_)) && self.is_boss() {
                    let prompt = orders::boss_prompt(&self.team);
                    params["_meta"] =
                        json!({ "antigravity": { "systemPrompt": { "append": prompt } } });
                }
                "session/new"
            }
        };
        self.request(Pending::Open, method, params);
    }

    fn opened(&mut self, result: &Value) {
        let model = options::current(&result["configOptions"], "model").map(str::to_owned);
        if self.is_boss() && self.session().is_none() {
            self.announced = Some(fingerprint(&orders::members(&self.team)));
        }
        let member = self.member();
        if member.session.is_none() {
            member.introduced = false;
            member.skills = None;
            member.spent = Value::Null;
        }
        if let Some(session) = result["sessionId"].as_str() {
            member.session = Some(session.to_owned());
        }
        // A session that goes on may have the model of an earlier choice.
        if member.default_model.is_none() {
            member.default_model = model;
        }
        if member.default_effort.is_none() {
            let options = &result["configOptions"];
            let effort = options::effort(options).and_then(|id| options::current(options, id));
            member.default_effort = effort.map(str::to_owned);
        }
        if member.session.is_none() {
            return self.fail(Notice::Failed, None);
        }
        member.open = true;
        member.options = result["configOptions"].clone();
        self.tried = None;
        self.start_turn();
    }

    /// An option of the session that is not as it has to be, and its value.
    /// Every bot has rules of its own, so never work in another mode.
    fn wrong_option(&mut self) -> Option<(&'static str, String)> {
        let bot = self.current().clone();
        let mode = bot.engine.mode(&bot);
        let member = self.member();
        let model = bot.model.or_else(|| member.default_model.clone());
        let options = &member.options;
        let is_wrong = |id: &str, value: &str| options::current(options, id) != Some(value);
        // It depends on the model. What the model does not know is no choice.
        let effort = options::effort(options).map(|id| {
            let known = options::choices(options, id);
            let mut wanted = [
                bot.effort,
                Some("default".into()),
                member.default_effort.clone(),
            ]
            .into_iter()
            .flatten();
            let effort = wanted.find(|effort| known.iter().any(|known| known.id == *effort));
            (id, effort)
        });
        let wanted = [("mode", Some(mode)), ("model", model)];
        wanted
            .into_iter()
            .chain(effort)
            .filter_map(|(id, value)| Some((id, value?)))
            .find(|(id, value)| is_wrong(id, value))
    }

    /// Lets somebody else work on `prompt`.
    fn pass_to(&mut self, bot: BotId, prompt: String) {
        self.active = bot;
        self.prompt = prompt;
        self.status_changed();
        self.start_turn();
    }

    /// Sends the prompt. Before that, starts the agent, opens the session and
    /// sets its options, as far as necessary. Each of these ends up here again.
    fn start_turn(&mut self) {
        let host = self.host();
        if !self.outside.is_on(self.current().engine) {
            self.notice(Notice::SwitchedOff, None);
            return self.end_job(Outcome::Failure);
        }
        if self.is_closed_now() {
            self.notice(Notice::Closed, None);
            return self.end_job(Outcome::Failure);
        }
        // Somebody may have just written them.
        self.look_for_programs();
        if !self.folder.as_ref().is_some_and(Folder::is_trusted) {
            self.notice(Notice::NotTrusted, None);
            return self.end_job(Outcome::Failure);
        }
        if self.changes.before.is_none() && !self.changes.is_scanning {
            self.scan();
        }
        if !self.agents.contains_key(&host) {
            let Some(folder) = &self.folder else {
                return;
            };
            self.run += 1;
            self.launching = Some((self.run, host));
            return self
                .outside
                .launch(self.run, host, &folder.path, &self.team);
        }
        if !self.member().open {
            return self.open_session();
        }
        if let Some((id, value)) = self.wrong_option() {
            if self.tried == Some(id) {
                return self.fail(refused_option(id), None);
            }
            self.tried = Some(id);
            let params = json!({
                "sessionId": self.session(),
                "configId": id,
                "value": value,
            });
            return self.request(Pending::Set(id), "session/set_config_option", params);
        }
        self.tried = None;
        if self.compaction.is_some() {
            self.kit = Kit::default();
            self.shelf = Shelf::default();
            return self.send_prompt(COMPACT, &[]);
        }
        if self.changes.before.is_none() {
            // From here on, files can change.
            self.changes
                .waiting
                .push((self.changes.started, Next::Turn));
            return;
        }
        // These do not say so before they change a file.
        let is_silent = matches!(self.current().engine, Engine::Antigravity | Engine::Codex);
        if !self.changes.is_fresh {
            if is_silent {
                return self.after_scan(Next::Turn);
            }
            self.scan();
        }
        let mut text = std::mem::take(&mut self.prompt);
        self.sent.clone_from(&text);
        let files = std::mem::take(&mut self.files);
        self.sent_files.clone_from(&files);
        if self.room.is_some() {
            let introduced = std::mem::replace(&mut self.member().introduced, true);
            text = orders::direct(self.current(), &text, !introduced);
            if !self.is_boss() && !self.visited.contains(&self.active) {
                self.visited.push(self.active);
            }
        } else if self.is_boss() {
            self.interrupted = None;
            self.unread = None;
            let visited = std::mem::take(&mut self.visited);
            let visited = visited.iter().filter_map(|bot| self.team.bot(*bot));
            text = orders::after_visits(&visited.collect::<Vec<_>>(), text);
        }
        if self.is_boss() {
            let members = fingerprint(&orders::members(&self.team));
            if self.announced.as_ref() != Some(&members) {
                text = orders::after_change(&self.team, &text);
                self.announced = Some(members);
            }
        }
        let undone = std::mem::take(&mut self.member().undone);
        if !undone.is_empty() {
            text = orders::after_undo(&undone, &text);
        }
        text = self.with_skills(text);
        self.send_prompt(&orders::no_command(text), &files);
    }

    /// Tells the bot which skills it has, if it does not know that yet.
    fn with_skills(&mut self, text: String) -> String {
        self.kit = self.outside.kit(self.current());
        self.shelf = Shelf::new(self.outside.library().as_deref(), &self.kit);
        let left_out = self.kit.changed.clone();
        if self.member().left_out != left_out {
            self.member().left_out.clone_from(&left_out);
            if !left_out.is_empty() {
                self.notice(Notice::SkillChanged, Some(reveal(&left_out.join(", "))));
            }
        }
        // The boss hands out the work, so it has to know what the others can use.
        let others = self.team.members().iter().filter(|_| self.is_boss());
        let others = others.map(|bot| (bot.name(), self.outside.skills_of(bot.id)));
        let others: Vec<_> = others.filter(|(_, skills)| !skills.is_empty()).collect();
        let note = orders::skills(&self.kit.skills, &others);
        let known = note.as_deref().map(fingerprint);
        // Engines shorten a long memory on their own, and not all of them say so. A list
        // costs little, so a new task begins with it. A whole text would cost a lot.
        let is_task = self.room.is_none() && !self.is_boss();
        let is_list = self.kit.folders().next().is_some();
        let had_some = self
            .members
            .get(&self.active)
            .and_then(|it| it.skills.clone());
        let text = match note {
            Some(note) if had_some != known || is_task && is_list => format!("[{note}]\n\n{text}"),
            None if had_some.is_some() => format!("[{}]\n\n{text}", orders::NO_SKILLS),
            _ => text,
        };
        self.member().skills = known;
        text
    }

    fn send_prompt(&mut self, text: &str, files: &[Part]) {
        // Identifiers are unique only within a session.
        self.tools.clear();
        for step in &mut self.talk.steps {
            step.call.clear();
        }
        self.drafts.clear();
        let mut prompt = vec![json!({ "type": "text", "text": text })];
        prompt.extend(files.iter().map(Part::block));
        let mut params = json!({ "sessionId": self.session(), "prompt": prompt });
        self.given = None;
        if self.current().engine.never_asks() {
            let rules = self.rules();
            let Some(meta) = rules.write() else {
                // Somebody could get into a folder that the user has closed.
                return self.fail(Notice::Failed, None);
            };
            params["_meta"] = meta;
            self.given = Some(rules);
        } else if self.current().engine == Engine::Claude {
            let skills: Vec<&PathBuf> = self.kit.folders().collect();
            params["_meta"] = json!({ "nobebot": { "skills": skills } });
        }
        self.phase = Phase::Working;
        self.status_changed();
        self.tell_bot(BotEvent::TurnStarted);
        self.request(Pending::Prompt, "session/prompt", params);
    }

    fn request(&mut self, pending: Pending, method: &str, params: Value) {
        if let Some(agent) = self.agent() {
            self.pending = Some((agent.request(method, params), pending));
        }
    }

    // The agent's side.

    fn message(&mut self, run: u32, message: Message) {
        let current = self.host();
        let is_it = |(_, running): &(&Host, &mut Running)| running.run == run;
        let Some((host, running)) = self.agents.iter_mut().find(is_it) else {
            return;
        };
        if *host != current {
            // It is not their turn.
            if let Message::Request { id, .. } = message {
                running.agent.refuse(&id);
            }
            return;
        }
        match message {
            Message::Response { id, result } => {
                let Some((_, pending)) = self.pending.take_if(|(waiting, _)| *waiting == id) else {
                    return;
                };
                match result {
                    Ok(result) => self.succeeded(pending, &result),
                    Err(error) => self.failed(pending, error),
                }
            }
            Message::Notification { method, params } => {
                if method == "session/update" && self.is_ours(&params) {
                    self.session_update(&params["update"]);
                }
            }
            Message::Request { id, method, params } => {
                if method == "session/request_permission"
                    && self.is_ours(&params)
                    && self.compaction.is_none()
                {
                    self.permission_requested(id, &params);
                } else if let Some(agent) = self.agent() {
                    agent.refuse(&id);
                }
            }
        }
    }

    fn is_ours(&self, params: &Value) -> bool {
        self.session().is_some() && params["sessionId"].as_str() == self.session()
    }

    fn succeeded(&mut self, pending: Pending, result: &Value) {
        match pending {
            Pending::Initialize => {
                let is_supported = self.current().engine.is_supported(result);
                if is_supported && result["protocolVersion"] == PROTOCOL_VERSION {
                    self.start_turn();
                } else {
                    self.fail(Notice::Unsupported, None);
                }
            }
            Pending::Open => self.opened(result),
            Pending::Set(_) => {
                self.member().options = result["configOptions"].clone();
                self.start_turn();
            }
            Pending::Prompt => {
                self.count_tokens(result);
                self.count_turn();
                self.turn_finished(result["stopReason"].as_str());
            }
        }
    }

    /// Tokens count in any case, because the user pays for them.
    fn count_tokens(&mut self, used: &Value) {
        let engine = self.current().engine;
        let spent = &used["_meta"]["nobebot"]["spent"];
        if !spent.is_null() {
            self.member().spent = spent.clone();
        }
        self.is_unsaved = true;
        if let Some(tokens) = Tokens::read(&used["usage"]) {
            self.outside.count(Fact::Tokens { engine, tokens });
        }
    }

    fn count_turn(&mut self) {
        if self.compaction.is_some() {
            return;
        }
        let bot = self.current().clone();
        let engine = bot.engine;
        let model = options::model_in_use(&self.member().options);
        let model = model.map(|options::Choice { id, name }| Model { engine, id, name });
        let bot = Box::new(bot);
        self.outside.count(Fact::Turn { bot, model });
    }

    fn turn_finished(&mut self, reason: Option<&str>) {
        // The answer may have been ready just before the user pressed stop.
        if self.phase == Phase::Stopping || reason == Some("cancelled") {
            self.notice(Notice::Stopped, None);
            return self.end_job(Outcome::Cancelled);
        }
        let problem = match reason {
            Some("max_tokens" | "max_turn_requests") => Some(Notice::TooLong),
            Some("refusal") => Some(Notice::Refused),
            _ => None,
        };
        if let Some(notice) = problem {
            self.notice(notice, None);
            return self.end_job(Outcome::Failure);
        }
        if let Some(is_confirmed) = self.compaction {
            self.compacted(is_confirmed);
        } else if self.room.is_some() {
            self.answered_alone();
        } else if self.is_boss() {
            self.boss_answered();
        } else {
            self.reported();
        }
    }

    /// Nobody else has to know.
    fn answered_alone(&mut self) {
        self.show_draft(true);
        let is_order = |draft: &Draft| {
            let reply = orders::read(&draft.text, &self.team);
            matches!(reply, Reply::Order { .. })
        };
        if self.is_boss() && self.drafts.iter().any(is_order) {
            // It should not, but then the user has to know that nobody works.
            self.notice(Notice::OnlyInTeam, None);
        }
        self.end_job(Outcome::Success);
    }

    /// The boss has decided who works next, if anybody.
    fn boss_answered(&mut self) {
        // The last line may have looked like the beginning of an order.
        self.show_draft(true);
        let answers = self.drafts.iter().rev();
        let reply = answers
            .map(|draft| orders::read(&draft.text, &self.team))
            .find(|reply| *reply != Reply::Done);
        let prompt = match reply {
            // There is something left to do, so this is no success.
            _ if self.closing => return self.end_job(Outcome::Cancelled),
            Some(Reply::Order { to, task }) => {
                let bot = self
                    .team
                    .bot(to)
                    .expect("the order is for the team")
                    .clone();
                match self.talk.job.admit(&bot) {
                    Ok(()) => {
                        self.push(Item::Order {
                            to,
                            text: task.clone(),
                            number: self.talk.job.orders,
                            limit: MAX_ORDERS,
                            report: None,
                        });
                        self.end_turn(Outcome::Cancelled);
                        self.diary.begin(to, title_of(&task));
                        let prompt = orders::task(&bot, &task);
                        return self.pass_to(to, prompt);
                    }
                    Err(limit) => {
                        self.closing = true;
                        let notice = match limit {
                            Limit::Orders => Notice::NoMoreOrders,
                            Limit::Fixes => Notice::NoMoreFixes,
                        };
                        self.notice(notice, None);
                        orders::closing(limit)
                    }
                }
            }
            Some(Reply::Unclear) if !self.corrected => {
                self.corrected = true;
                orders::correction(&self.team)
            }
            _ => return self.end_job(Outcome::Success),
        };
        self.end_turn(Outcome::Cancelled);
        self.pass_to(self.team.boss().id, prompt);
    }

    /// Somebody is done with a task, and the boss has to know.
    fn reported(&mut self) {
        // Before the last message, they only say what they are doing.
        let mut messages = self.drafts.iter().rev().map(|draft| draft.text.trim());
        let report = messages.find(|text| !text.is_empty()).unwrap_or_default();
        let prompt = orders::report(self.current(), report, &self.talk.job);
        let report = Some(report.to_owned()).filter(|report| !report.is_empty());
        let is_order = |item: &Item| matches!(item, Item::Order { .. });
        if let Some(index) = self.talk.items.iter().rposition(is_order)
            && let Item::Order { report: shown, .. } = &mut self.talk.items[index]
        {
            *shown = report;
            self.changed(index);
        }
        self.log(What::Event(Event::Done), "");
        if !self.talk.reported.contains(&self.active) {
            self.talk.reported.push(self.active);
        }
        self.end_turn(Outcome::Cancelled);
        self.pass_to(self.team.boss().id, prompt);
    }

    fn failed(&mut self, pending: Pending, error: RpcError) {
        if pending == Pending::Prompt {
            self.count_tokens(&error.used);
        }
        let detail = Some(error.message);
        if error.code == AUTH_REQUIRED {
            self.fail(Notice::NotSignedIn, None);
        } else if error.code == LIMIT {
            self.fail(Notice::Limit, detail);
        } else if pending == Pending::Open && self.member().session.take().is_some() {
            if self.is_boss() || self.room.is_some() {
                self.fail(Notice::Forgotten, detail);
            } else {
                // The task says everything, so a new session will do.
                self.open_session();
            }
        } else if error.code == FORGOTTEN && self.member().session.take().is_some() {
            self.member().open = false;
            if self.is_boss() || self.room.is_some() {
                self.fail(Notice::Forgotten, None);
            } else {
                self.prompt = std::mem::take(&mut self.sent);
                self.files = std::mem::take(&mut self.sent_files);
                self.open_session();
            }
        } else if let Pending::Set(id) = pending {
            self.fail(refused_option(id), detail);
        } else if self.phase == Phase::Stopping {
            self.notice(Notice::Stopped, None);
            self.end_job(Outcome::Cancelled);
        } else {
            self.fail(Notice::Failed, detail);
        }
    }

    fn gone(&mut self, run: u32) {
        let is_it = |(_, running): &(&Host, &Running)| running.run == run;
        let running = self.agents.iter().find(is_it).map(|(host, _)| *host);
        let launching = self.launching.filter(|(launching, _)| *launching == run);
        let Some(host) = running.or(launching.map(|(_, host)| host)) else {
            return;
        };
        let is_current = host == self.host();
        self.hang_up_on(host);
        if !is_current {
            return;
        }
        if self.phase == Phase::Ready {
            self.cancel_permissions();
            self.status_changed();
        } else {
            self.fail(Notice::Crashed, None);
        }
    }

    fn fail(&mut self, notice: Notice, detail: Option<String>) {
        let needs_restart = matches!(notice, Notice::NotSignedIn | Notice::Unsupported);
        if !self.member().open || needs_restart {
            // Start from scratch next time.
            self.hang_up_on(self.host());
        }
        self.notice(notice, detail);
        self.end_job(Outcome::Failure);
    }

    /// Whether the switches of the bot allow a tool, as far as we know what it
    /// does. The rules for the engines are the same, but this does not rely on
    /// them.
    fn is_switched_on(&self, tool: &Tool) -> bool {
        let may = self.current().permissions();
        match tool.step_kind() {
            _ if tool.command.is_some() => may.run,
            StepKind::Run | StepKind::Test => may.run,
            StepKind::Edit => may.edit,
            StepKind::Read => may.read,
            // Without a path, it may be a search in the web.
            StepKind::Search => may.read || tool.paths.is_empty(),
            StepKind::Fetch | StepKind::Other => true,
        }
    }

    /// Whether somebody has done what our rules forbid. Then they do not work,
    /// for example because a new version of an engine reads them elsewhere.
    fn broke_the_rules(&self, tool: &Tool) -> bool {
        let asks_first = match self.current().engine {
            // Not again about what the user has allowed for good.
            Engine::OpenCode => false,
            // Its sandbox decides.
            Engine::Codex => false,
            Engine::Antigravity => tool.command.is_some(),
            Engine::Claude => tool.command.is_some() || tool.step_kind() == StepKind::Edit,
        };
        let blocks = self.trust.blocks();
        let only_shows = matches!(tool.step_kind(), StepKind::Read | StepKind::Search);
        let is_blocked = |scene: Scene| scene.is_blocked(&tool.paths, !only_shows);
        !self.is_switched_on(tool)
            || asks_first && !tool.allowed
            || self.scene(&blocks).is_some_and(is_blocked)
    }

    /// Not every engine can ask about everything. Then the user should at least know.
    fn tell_of_sensitive(&mut self, id: &str) {
        let tool = &self.tools[id];
        let changes = match tool.step_kind() {
            StepKind::Read => false,
            StepKind::Edit => true,
            _ => return,
        };
        let Some(scene) = self.scene(&[]).filter(|scene| scene.asks && !tool.allowed) else {
            return;
        };
        let mut paths = tool.paths.iter();
        let is_new =
            |path: &&PathBuf| !self.told_of.contains(path) && scene.is_sensitive(path, changes);
        if let Some(path) = paths.find(is_new).cloned() {
            self.told_of.push(path.clone());
            self.notice(Notice::Unasked, Some(reveal(&path.display().to_string())));
        }
    }

    fn stop_the_rule_breaker(&mut self) {
        if let Some(agent) = self.hang_up_on(self.host()) {
            agent.kill();
        }
        self.notice(Notice::RulesIgnored, None);
        self.end_job(Outcome::Failure);
    }

    /// The team is done with the message of the user, or cannot go on.
    fn end_job(&mut self, outcome: Outcome) {
        self.write_down_the_end(outcome);
        self.tell_user(outcome);
        self.end_turn(outcome);
        let is_turn = |next: &Next| matches!(next, Next::Turn);
        self.changes.waiting.retain(|(_, next)| !is_turn(next));
        self.talk.news = !self.is_open || self.shown != self.room;
        if self.room.is_some() {
            // The boss has nothing to do with it.
        } else if !self.is_boss() {
            self.interrupted = Some(self.active);
        } else if self.talk.job.orders > 0 && !self.prompt.is_empty() {
            self.unread = Some(std::mem::take(&mut self.prompt));
        }
        self.active = self.team.boss().id;
        self.compaction = None;
        self.files.clear();
        self.sent_files.clear();
        self.phase = Phase::Ready;
        self.status_changed();
    }

    /// Not about what the user has done themselves, or has waited for.
    fn tell_user(&mut self, outcome: Outcome) {
        if let Some(news) = self.news_of(outcome) {
            let bot = self.current().clone();
            self.notify(news, &bot);
        }
    }

    fn news_of(&self, outcome: Outcome) -> Option<News> {
        let mut answers = self.drafts.iter().rev().map(|draft| draft.text.trim());
        let answer = answers.find(|text| !text.is_empty()).unwrap_or_default();
        match outcome {
            _ if self.compaction.is_some() => None,
            Outcome::Failure => Some(News::Failed),
            Outcome::Success if is_question(answer) => Some(News::Question),
            Outcome::Success => Some(News::Done),
            // The team has reached a limit, so the user has to say what comes next.
            Outcome::Cancelled if self.closing && self.phase == Phase::Working => {
                Some(News::Question)
            }
            Outcome::Cancelled => None,
        }
    }

    fn write_down_the_end(&mut self, outcome: Outcome) {
        if self.compaction.is_some() {
            return;
        }
        self.end = Some(self.end_of(outcome));
        let Some(news) = self.news_of(outcome) else {
            return self.log(What::Event(Event::Stopped), "");
        };
        let (event, mood) = match news {
            News::Question | News::Permission => (Event::Question, Mood::Waiting),
            News::Done => (Event::Done, Mood::Done),
            News::Failed => (Event::Failed, Mood::Failed),
        };
        self.log(What::Event(event), "");
        let notice = match self.talk.items.last() {
            Some(Item::Notice { code, engine, .. }) if mood == Mood::Failed => {
                Some((*code, *engine))
            }
            _ => None,
        };
        self.diary.end(self.active, mood, self.room, notice);
    }

    fn end_of(&self, outcome: Outcome) -> End {
        match self.news_of(outcome) {
            Some(News::Done) => End::Done,
            Some(News::Question | News::Permission) => End::Question,
            Some(News::Failed) => {
                let (notice, engine, detail) = match self.talk.items.last() {
                    Some(Item::Notice {
                        code,
                        engine,
                        detail,
                    }) => (*code, *engine, detail.clone()),
                    _ => (Notice::Failed, self.current().engine, None),
                };
                End::Failed {
                    notice,
                    engine,
                    detail,
                }
            }
            None => End::Stopped,
        }
    }

    fn notify(&mut self, news: News, bot: &Bot) {
        let folder = self.folder.as_ref().map(|folder| folder.path.clone());
        self.outside.notify(news, bot, folder.as_deref());
    }

    /// Somebody is done with their part.
    fn end_turn(&mut self, outcome: Outcome) {
        if outcome != Outcome::Success {
            self.cancel_permissions();
            // Their failures may still arrive, but they are not news.
            self.finish_all_work();
            for tool in self.tools.values_mut() {
                tool.refused = true;
            }
        }
        for step in &mut self.talk.steps {
            if step.status == StepStatus::Running {
                step.status = StepStatus::Stopped;
            }
        }
        self.finish_all_work();
        self.changes.is_fresh = false;
        self.look_for_changes();
        self.tell_bot(BotEvent::TurnFinished { outcome });
    }

    fn session_update(&mut self, update: &Value) {
        let is_subagent = !update["_meta"]["opencode/child-session"].is_null();
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") if !is_subagent => self.agent_text(update),
            Some("plan") if !is_subagent => {
                let progress = Progress::read(&update["entries"]);
                self.diary.progress(self.active, progress);
            }
            Some("tool_call" | "tool_call_update") => self.tool_update(update),
            Some("session_info_update") if update["_meta"]["nobebot"]["sessionId"].is_string() => {
                self.renamed(&update["_meta"]["nobebot"]["sessionId"]);
            }
            Some("session_info_update") => {
                let status = &update["_meta"]["opencode/compaction"]["status"];
                if status == "completed" && self.compaction.is_some() {
                    self.compaction = Some(true);
                } else if status == "completed" {
                    // The engine has done it on its own.
                    self.member().skills = None;
                }
            }
            _ => {}
        }
    }

    /// Codex only names a conversation once it has begun.
    fn renamed(&mut self, session: &Value) {
        self.member().session = session.as_str().map(str::to_owned);
        self.is_unsaved = true;
        // For the bot, this is somebody else, who has not begun to work yet.
        self.tell_bot(BotEvent::TurnStarted);
    }

    fn agent_text(&mut self, update: &Value) {
        let Some(chunk) = update["content"]["text"].as_str() else {
            return;
        };
        let id = update["messageId"].as_str().unwrap_or_default();
        match self.drafts.last_mut() {
            Some(draft) if draft.id == id => draft.text.push_str(chunk),
            _ => self.drafts.push(Draft {
                id: id.to_owned(),
                text: chunk.to_owned(),
                item: None,
            }),
        }
        // It is about the memory, and no answer.
        if self.compaction.is_none() {
            self.show_draft(false);
        }
    }

    /// Shows the last message, without what is only for the app.
    fn show_draft(&mut self, is_complete: bool) {
        let bot = self.active;
        let is_boss = self.is_boss();
        let Some(draft) = self.drafts.last_mut() else {
            return;
        };
        let text = if is_boss {
            orders::for_user(&draft.text, &self.team, is_complete)
        } else {
            draft.text.trim_start()
        }
        .to_owned();
        if !text.is_empty() {
            let line = text.chars().take(MAX_LINE).collect();
            self.lines.insert(bot, line);
        }
        let Some(index) = draft.item else {
            if !text.is_empty() {
                draft.item = Some(self.talk.items.len());
                self.push(Item::Agent { bot, text });
            }
            return;
        };
        let item = Item::Agent { bot, text };
        if self.talk.items[index] != item {
            self.talk.items[index] = item;
            self.changed(index);
        }
    }

    /// Remembers what a message says about a tool call, and returns its ID.
    fn learn(&mut self, call: &Value) -> Option<String> {
        let id = call["toolCallId"].as_str()?;
        let tool = self.tools.entry(id.to_owned()).or_default();
        if let Some(kind) = call["kind"].as_str() {
            kind.clone_into(&mut tool.kind);
        }
        if let Some(name) = call["name"].as_str() {
            name.clone_into(&mut tool.name);
        }
        if let Some(title) = call["title"].as_str() {
            title.clone_into(&mut tool.title);
        }
        if let Some(locations) = call["locations"].as_array() {
            let paths = locations.iter().filter_map(|place| place["path"].as_str());
            tool.paths = paths.map(PathBuf::from).collect();
            tool.place = tool.paths.first().cloned();
        }
        // OpenCode and Antigravity have different names for the same things.
        let input = &call["rawInput"];
        let command = input["command"].as_str();
        if let Some(command) = command.or(input["CommandLine"].as_str()) {
            tool.command = Some(command.to_owned());
        }
        if let Some(input) = input.as_object() {
            if call["locations"].is_null() {
                let is_text =
                    |key: &str| matches!(key, "CommandLine" | "Content" | "Target" | "Replacement");
                let values = input.iter().filter(|(key, _)| !is_text(key));
                let paths = values.filter_map(|(_, value)| value.as_str().map(PathBuf::from));
                tool.paths = paths.filter(|path| path.is_absolute()).collect();
                let place = call["rawInput"]["Cwd"].as_str().map(PathBuf::from);
                tool.place = place.filter(|place| place.is_absolute());
            }
            tool.input = call["rawInput"].clone();
        }
        // OpenCode has a tool for it instead of a message.
        if tool.name == "todowrite"
            && let Some(progress) = Progress::read(&call["rawInput"]["todos"])
        {
            self.diary.progress(self.active, Some(progress));
        }
        Some(id.to_owned())
    }

    fn tool_update(&mut self, update: &Value) {
        let Some(id) = self.learn(update) else {
            return;
        };
        let status = match update["status"].as_str() {
            Some("completed") => StepStatus::Done,
            Some("failed") => StepStatus::Failed,
            Some("in_progress") => {
                self.began_unasked(&id);
                return self.show_tool(&id);
            }
            // The agent is still writing down what it wants to do.
            _ => return,
        };
        let is_known = self.talk.steps.iter().any(|step| step.call == id);
        if !is_known {
            // It failed before it ran, for example because the user pressed
            // stop. Nothing has happened, so there is nothing to show.
            if status == StepStatus::Failed {
                return;
            }
            self.show_tool(&id);
        }
        self.began_unasked(&id);
        let tool = &self.tools[&id];
        if status == StepStatus::Done && self.broke_the_rules(tool) {
            return self.stop_the_rule_breaker();
        }
        if status == StepStatus::Done {
            self.tell_of_sensitive(&id);
        }
        let tool = &self.tools[&id];
        let is_command = tool.kind == "execute" && tool.command.is_some();
        // The rules say that OpenCode has to ask, but it does not do so for what
        // the user has once allowed for good there.
        let is_opencode = self.current().engine == Engine::OpenCode;
        let is_old = is_opencode && is_command && !tool.allowed;
        if status == StepStatus::Done && is_old && !self.told_of_old {
            self.told_of_old = true;
            self.notice(Notice::OldApproval, None);
        }
        self.finish_work(&id, status == StepStatus::Failed);
        let tool = &self.tools[&id];
        let test = tool.command.as_deref().and_then(test_run);
        let output = &update["rawOutput"];
        let exit = output["metadata"]["exit"].as_i64();
        let exit = exit.or(output["exit_code"].as_i64());
        let outcome = match (status, test, exit) {
            _ if tool.refused || self.phase == Phase::Stopping => Outcome::Cancelled,
            (StepStatus::Failed, ..) => Outcome::Failure,
            (_, Some(TestRun::Conclusive), Some(0)) => Outcome::Success,
            (_, Some(TestRun::Conclusive), Some(_)) => Outcome::Failure,
            (_, Some(_), _) => Outcome::Cancelled,
            // Many commands exit with 1 without anything being wrong.
            _ => Outcome::Success,
        };
        let status = match outcome {
            Outcome::Success => StepStatus::Done,
            Outcome::Failure => StepStatus::Failed,
            Outcome::Cancelled if status == StepStatus::Done => StepStatus::Done,
            Outcome::Cancelled => StepStatus::Stopped,
        };
        if let Some(step) = self.talk.steps.iter_mut().find(|step| step.call == id) {
            step.status = status;
        }
        if !matches!(
            self.tools[&id].step_kind(),
            StepKind::Read | StepKind::Search
        ) {
            self.look_for_changes();
        }
        self.status_changed();
        self.finish_for_bot(id, outcome);
    }

    /// Shows that a tool is running.
    fn show_tool(&mut self, id: &str) {
        let is_waiting = self.permissions.iter().any(|wait| wait.call == id);
        let folder = self.folder.as_ref().map(|folder| folder.path.as_path());
        let Some(tool) = self.tools.get_mut(id) else {
            return;
        };
        let step = Step {
            call: id.to_owned(),
            bot: self.active,
            kind: tool.step_kind(),
            target: tool.short_target(folder, &self.shelf),
            status: StepStatus::Running,
        };
        let activity = tool.activity();
        let is_news = tool.shown != Some(activity) && !is_waiting && !tool.refused;
        if is_news {
            tool.shown = Some(activity);
        }
        let (kind, target) = (step.kind, step.target.clone());
        let is_new = match self.talk.steps.iter_mut().find(|step| step.call == id) {
            Some(known) => {
                *known = step;
                false
            }
            None => {
                self.talk.steps.push(step);
                true
            }
        };
        if is_new && !is_waiting {
            self.log(What::Step(kind), &target);
        }
        self.status_changed();
        if is_news {
            let call = id.to_owned();
            self.tell_bot(BotEvent::ToolStarted { call, activity });
        }
    }

    fn finish_for_bot(&mut self, call: String, outcome: Outcome) {
        if let Some(tool) = self.tools.get_mut(&call) {
            tool.shown = None;
        }
        self.tell_bot(BotEvent::ToolFinished { call, outcome });
    }

    // Permissions.

    fn permission_requested(&mut self, request: Value, params: &Value) {
        let options: Vec<Choice> = params["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                Some(Choice {
                    id: option["optionId"].as_str()?.to_owned(),
                    kind: option["kind"].as_str()?.to_owned(),
                })
            })
            .collect();
        // OpenCode would allow whole programs, and the app knows better what it
        // has allowed. Without this option, there is only our own.
        let mut options = options;
        options.retain(|option| option.kind != "allow_always");
        let edits = edits_in(&params["toolCall"]);
        let call = self.learn(&params["toolCall"]);
        let (Some(call), false, false) = (call, options.is_empty(), self.phase == Phase::Stopping)
        else {
            if let Some(agent) = self.agent() {
                agent.respond(&request, cancelled());
            }
            let call = params["toolCall"]["toolCallId"].as_str();
            if let Some(tool) = call.and_then(|call| self.tools.get_mut(call)) {
                tool.refused = true;
            }
            return;
        };

        let once = options.iter().find(|option| option.kind == "allow_once");
        let once = once.map(|option| option.id.clone()).unwrap_or_default();
        let verdict = if self.is_switched_on(&self.tools[&call]) {
            self.judge(&self.tools[&call], edits.as_ref())
        } else {
            Verdict::Refuse
        };
        let edits = edits.map(|edits| edits.paths);
        if verdict == Verdict::Pass && !once.is_empty() {
            if let Some(tool) = self.tools.get_mut(&call) {
                tool.allowed = true;
            }
            return self.allow(request, once, call, edits);
        }
        if verdict == Verdict::Refuse {
            // The user has already decided that.
            let refusal = options.iter().find(|option| option.kind == "reject_once");
            let outcome = refusal.map_or_else(cancelled, |option| selected(&option.id));
            if let Some(agent) = self.agent() {
                agent.respond(&request, outcome);
            }
            let is_on = self.is_switched_on(&self.tools[&call]);
            if let Some(tool) = self.tools.get_mut(&call) {
                tool.refused = true;
            }
            if is_on {
                // The engine may stop now, and the user would not know why.
                let command = self.tools[&call].full_target();
                self.notice(Notice::Blocked, Some(command));
            }
            return;
        }

        let folder = self.folder.as_ref().map(|folder| folder.path.as_path());
        let tool = &self.tools[&call];
        let kind = tool.step_kind();
        let runs = matches!(kind, StepKind::Run | StepKind::Test);
        let place = tool
            .paths
            .first()
            .filter(|path| runs && Some(path.as_path()) != folder);
        if !once.is_empty() && self.can_remember(tool) {
            let index = options.iter().position(|option| option.id == once);
            let always = Choice {
                id: ALWAYS.to_owned(),
                kind: "allow_always".to_owned(),
            };
            options.insert(index.map_or(0, |index| index + 1), always);
        }
        self.last_question += 1;
        let question = Question {
            id: self.last_question,
            bot: self.active,
            kind,
            target: tool.full_target(),
            place: place.map(|path| reveal(&path.display().to_string())),
            options,
            answer: None,
        };
        self.permissions.push(Permission {
            question: self.last_question,
            request,
            call: call.clone(),
            once,
            edits,
        });
        self.push(Item::Question(question));
        self.show_tool(&call);
        let target = self.short_target(&call);
        self.log(What::Event(Event::Asked), &target);
        // The bot should not look busy while it waits.
        self.finish_for_bot(call, Outcome::Cancelled);
        self.tell_bot(BotEvent::Waiting(true));
        let bot = self.current().clone();
        self.notify(News::Permission, &bot);
        self.outside.call_user();
    }

    /// Whether the bots work here without any question.
    fn is_unasked(&self) -> bool {
        let folder = self.folder().filter(|_| !self.access().is_block());
        folder.is_some_and(|folder| !self.trust.asks_in(folder))
    }

    /// What the user has decided about the folder.
    pub fn access(&self) -> Access {
        self.folder
            .as_ref()
            .map_or(Access::Normal, |folder| folder.rule().access)
    }

    fn limit(&mut self, only_reads: bool) {
        self.only_reads = only_reads;
        for bot in &mut self.team.bots {
            bot.only_reads = only_reads;
        }
    }

    /// Every bot only reads where nobody may change anything. Nobody may work. The sessions
    /// have the rules from before, so they end.
    fn fit_to_folder(&mut self) {
        let only_reads = match self.access() {
            Access::ReadOnly => true,
            Access::Normal | Access::Unasked => false,
            // Nobody starts there anyway.
            Access::Closed => return,
        };
        if only_reads == self.only_reads {
            return;
        }
        for bot in self.team.bots.clone() {
            self.forget_session(bot.id, bot.engine);
        }
        self.hang_up();
        self.limit(only_reads);
    }

    /// Whoever works in a folder that is closed now has to stop. The others notice with
    /// the next message.
    fn access_changed(&mut self) {
        if self.is_busy() && self.is_closed_now() {
            self.end_at_once(Notice::Closed);
        } else if self.is_prompted() && self.has_too_much() {
            self.end_at_once(Notice::AccessChanged);
        }
        if !self.is_busy() {
            self.fit_to_folder();
        }
        self.status_changed();
    }

    /// Whether somebody works with more than the folder allows.
    fn is_closed_now(&self) -> bool {
        match self.access() {
            Access::Closed => true,
            Access::ReadOnly => !self.only_reads,
            Access::Normal | Access::Unasked => false,
        }
    }

    /// For an engine that never asks.
    fn rules(&self) -> codex::Rules {
        let folder = self.folder();
        codex::Rules {
            asks: folder.is_none_or(|folder| self.trust.asks_in(folder)),
            blocks: self.trust.blocks(),
            skills: self.kit.folders().cloned().collect(),
        }
    }

    /// Whether an engine that never asks works with rules that the user has made stricter
    /// since then.
    fn has_too_much(&self) -> bool {
        let Some(given) = &self.given else {
            return false;
        };
        let now = self.rules();
        let is_new = |block: &Block| !given.blocks.contains(block);
        !given.asks && now.asks || now.blocks.iter().any(is_new)
    }

    /// Unlike `stop`, this does not wait until the agent says that it has stopped.
    fn end_at_once(&mut self, why: Notice) {
        self.cancel_permissions();
        if self.is_prompted() {
            // Its commands would go on without it.
            let session = json!({ "sessionId": self.session() });
            if let Some(agent) = self.agent() {
                agent.notify("session/cancel", session);
            }
        }
        self.hang_up();
        self.notice(why, None);
        self.end_job(Outcome::Cancelled);
    }

    /// Uses `blocks`, because they have to live somewhere.
    fn scene<'a>(&'a self, blocks: &'a [Block]) -> Option<Scene<'a>> {
        let folder = &self.folder.as_ref()?.path;
        Some(Scene {
            asks: self.trust.asks_in(folder),
            may: self.current().permissions(),
            folder,
            before: self.changes.before.as_deref(),
            blocks,
            shelf: &self.shelf,
        })
    }

    /// Whether a tool needs the user, once the switches allow it.
    fn judge(&self, tool: &Tool, edits: Option<&Edits>) -> Verdict {
        let blocks = self.trust.blocks();
        let Some(scene) = self.scene(&blocks) else {
            return Verdict::Ask;
        };
        let kind = tool.step_kind();
        let only_shows = matches!(kind, StepKind::Read | StepKind::Search);
        if scene.is_blocked(&tool.paths, !only_shows) {
            return Verdict::Refuse;
        }
        if only_shows && tool.command.is_none() && scene.opens_skills(&tool.paths) {
            return Verdict::Pass;
        }
        if let Some(Edits { paths, deletes }) = edits {
            if scene.changes_skills(paths) || scene.changes_skills(&tool.paths) {
                return Verdict::Refuse;
            }
            // Whoever may edit does so without asking. OpenCode only tells.
            let is_known = matches!(
                tool.name.as_str(),
                "edit" | "write" | "patch" | "apply_patch" | "execute"
            );
            return if is_known {
                scene.edit(paths, *deletes)
            } else {
                scene.other()
            };
        }
        match (tool.kind.as_str(), &tool.command) {
            ("execute", Some(command)) => {
                let place = tool.place.as_deref();
                let verdict = scene.command(command, place);
                if verdict == Verdict::Refuse || !scene.asks {
                    return verdict;
                }
                let is_allowed = place.is_some_and(|place| {
                    self.is_remembered(command, place) && scene.is_as_allowed(command, place)
                });
                if tool.is_special() {
                    Verdict::Ask
                } else if is_allowed {
                    Verdict::Pass
                } else {
                    verdict
                }
            }
            ("search", None) if tool.name == "grep" => scene.search(&tool.paths),
            ("read", None) if tool.name == "read" => scene.read(&tool.paths),
            ("other", _) if tool.name == "execute" => {
                scene.code(tool.input["code"].as_str().unwrap_or_default())
            }
            _ => scene.other(),
        }
    }

    /// What the user has allowed for good in this folder.
    fn allowed_here(&self) -> impl Iterator<Item = &Allowed> {
        let folder = self.folder.as_ref().map(|folder| &folder.path);
        let allowed = self.team.allowed.iter();
        allowed.filter(move |allowed| Some(&allowed.folder) == folder)
    }

    fn is_remembered(&self, command: &str, place: &Path) -> bool {
        let mut allowed = self.allowed_here();
        allowed.any(|allowed| allowed.command == command && allowed.place == place)
    }

    fn can_remember(&self, tool: &Tool) -> bool {
        let (Some(folder), Some(place)) = (&self.folder, &tool.place) else {
            return false;
        };
        let command = tool.command.as_deref().unwrap_or_default();
        let blocks = self.trust.blocks();
        let scene = self.scene(&blocks);
        tool.kind == "execute"
            && !tool.is_special()
            && place.to_str().is_some()
            && is_in(place, &folder.path)
            && scene.is_some_and(|scene| scene.may_remember(command, place))
            // It would have to be written down.
            && !has_secret(command)
            && !self.is_remembered(command, place)
    }

    fn remember(&mut self, call: &str) {
        let (Some(folder), Some(tool)) = (&self.folder, self.tools.get(call)) else {
            return;
        };
        let (Some(command), Some(place)) = (&tool.command, &tool.place) else {
            return;
        };
        self.team.allowed.push(Allowed {
            command: command.clone(),
            folder: folder.path.clone(),
            place: place.clone(),
        });
        self.outside.save(&self.own_team());
        self.status_changed();
    }

    fn cancel_permissions(&mut self) {
        let waiting = std::mem::take(&mut self.changes.waiting);
        for (scan, next) in waiting {
            match next {
                Next::Start { request, call, .. } => {
                    if let Some(agent) = self.agent() {
                        agent.respond(&request, cancelled());
                    }
                    if let Some(tool) = self.tools.get_mut(&call) {
                        tool.refused = true;
                    }
                }
                next => self.changes.waiting.push((scan, next)),
            }
        }
        for permission in std::mem::take(&mut self.permissions) {
            if let Some(agent) = self.agent() {
                agent.respond(&permission.request, cancelled());
            }
            if let Some(tool) = self.tools.get_mut(&permission.call) {
                tool.refused = true;
            }
            self.settle(permission.question, "cancelled".to_owned());
        }
    }

    /// Writes down how a question was answered.
    fn settle(&mut self, id: u64, answer: String) {
        let is_it = |item: &Item| matches!(item, Item::Question(question) if question.id == id);
        if let Some(index) = self.talk.items.iter().rposition(is_it) {
            if let Item::Question(question) = &mut self.talk.items[index] {
                question.answer = Some(answer);
            }
            self.changed(index);
        }
    }

    fn question(&self, id: u64) -> Option<&Question> {
        self.talk.items.iter().rev().find_map(|item| match item {
            Item::Question(question) if question.id == id => Some(question),
            _ => None,
        })
    }
}

/// All engines that somebody in the team plays with.
pub fn engines(team: &Team) -> Vec<Engine> {
    let mut engines = Vec::new();
    for bot in &team.bots {
        if !engines.contains(&bot.engine) {
            engines.push(bot.engine);
        }
    }
    engines
}

/// The first line of a message, for the name of something.
fn short(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    reveal(&line.chars().take(limit).collect::<String>())
}

/// The first line that says something, for the dock. It is on top of everything, so it
/// shows nothing that looks like a key or a password.
fn title_of(task: &str) -> String {
    plain(&redact(task), MAX_TITLE)
}

/// Enough to notice that something has changed.
fn fingerprint(text: &str) -> String {
    let digest = Sha256::digest(text);
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn without_secrets(item: &Item) -> Item {
    let mut item = item.clone();
    let hide = |text: &mut String| *text = redact(text);
    match &mut item {
        Item::User { text, .. } | Item::Agent { text, .. } => hide(text),
        Item::Order { text, report, .. } => {
            hide(text);
            report.as_mut().map(hide);
        }
        Item::Question(question) => hide(&mut question.target),
        Item::Notice { detail, .. } => {
            detail.as_mut().map(hide);
        }
    }
    item
}

/// Nobody waits for the answers any more. Returns the highest number.
fn close_questions(items: &mut [Item]) -> u64 {
    let mut last = 0;
    for item in items {
        if let Item::Question(question) = item {
            question
                .answer
                .get_or_insert_with(|| "cancelled".to_owned());
            last = last.max(question.id);
        }
    }
    last
}

fn refused_option(id: &str) -> Notice {
    match id {
        "model" => Notice::NoModel,
        // Our rules depend on it.
        "mode" => Notice::Unsupported,
        _ => Notice::Failed,
    }
}

/// What was there when the snapshot was taken.
fn before(snapshot: &Snapshot, path: &Path) -> Before {
    match snapshot.get(path) {
        Some(file) => Before::File(file.clone()),
        None if snapshot.was_absent(path) => Before::Missing,
        None => Before::Unknown,
    }
}

/// The files that somebody wants to change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edits {
    paths: Vec<PathBuf>,
    /// Nothing is left of one of them.
    deletes: bool,
}

/// What a request is about, if it is only about changing files. Then it shows how, for
/// every one of them.
fn edits_in(call: &Value) -> Option<Edits> {
    let paths = |list: &Value| -> Option<Vec<PathBuf>> {
        let paths = list.as_array()?.iter();
        let paths = paths.map(|entry| Some(PathBuf::from(entry["path"].as_str()?)));
        let mut paths = paths.collect::<Option<Vec<_>>>()?;
        paths.sort();
        paths.dedup();
        Some(paths).filter(|paths| !paths.is_empty())
    };
    let mut content = call["content"].as_array()?.iter();
    let places = paths(&call["locations"])?;
    let is_diff = content.all(|entry| entry["type"] == "diff");
    if !is_diff || paths(&call["content"])? != places {
        return None;
    }
    let deletes = |entry: &Value| {
        let is_empty = |text: &Value| text.as_str().is_none_or(str::is_empty);
        !is_empty(&entry["oldText"]) && is_empty(&entry["newText"])
    };
    let is_removal = matches!(call["kind"].as_str(), Some("delete" | "move"));
    Some(Edits {
        paths: places,
        deletes: is_removal || call["content"].as_array()?.iter().any(deletes),
    })
}

fn selected(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

/// Whether the place is in the folder, also after following links.
fn is_in(place: &Path, folder: &Path) -> bool {
    let (place, folder) = (place.canonicalize(), folder.canonicalize());
    matches!((place, folder), (Ok(place), Ok(folder)) if place.starts_with(&folder))
}

impl Tool {
    /// Whether a command runs in an unusual way, such as in the background.
    fn is_special(&self) -> bool {
        // Antigravity thinks that it is safe, or waits for it.
        let is_known = |key: &str| matches!(key, "SafeToAutoRun" | "Blocking");
        self.input.as_object().is_some_and(|input| {
            input.iter().any(|(key, value)| {
                value.is_object() || value.is_array() || *value == true && !is_known(key)
            })
        })
    }

    fn step_kind(&self) -> StepKind {
        match self.kind.as_str() {
            "read" => StepKind::Read,
            "search" => StepKind::Search,
            "edit" | "delete" | "move" => StepKind::Edit,
            "execute" if self.command.as_deref().and_then(test_run).is_some() => StepKind::Test,
            "execute" => StepKind::Run,
            "fetch" => StepKind::Fetch,
            _ => StepKind::Other,
        }
    }

    fn activity(&self) -> Activity {
        match self.step_kind() {
            StepKind::Read | StepKind::Search | StepKind::Fetch => Activity::Reading,
            StepKind::Edit => Activity::Writing,
            StepKind::Test => Activity::Testing,
            StepKind::Run | StepKind::Other => Activity::Other,
        }
    }

    /// For the list of steps.
    fn short_target(&self, folder: Option<&Path>, shelf: &Shelf) -> String {
        let target = match (self.step_kind(), self.paths.first(), &self.command) {
            (StepKind::Run | StepKind::Test, _, Some(command)) => command.clone(),
            (StepKind::Read | StepKind::Edit, Some(path), _) => {
                let inside = folder.and_then(|folder| path.strip_prefix(folder).ok());
                match shelf.find(path).filter(|_| inside.is_none()) {
                    // The names of files in a skill are the same on all systems.
                    Some((skill, inner)) => {
                        let names = inner.iter().map(|name| name.to_string_lossy());
                        let names: Vec<_> = [skill.into()].into_iter().chain(names).collect();
                        names.join("/")
                    }
                    None => inside.unwrap_or(path).display().to_string(),
                }
            }
            _ => self.title.clone(),
        };
        reveal(&target)
    }

    /// For permissions, where the user has to see exactly what will happen.
    fn full_target(&self) -> String {
        let target = match (self.step_kind(), self.paths.first(), &self.command) {
            (StepKind::Run | StepKind::Test, _, Some(command)) => command.clone(),
            (StepKind::Read | StepKind::Edit, Some(_), _) => {
                let paths = self.paths.iter().map(|path| path.display().to_string());
                paths.collect::<Vec<_>>().join("\n")
            }
            _ if self.input.is_object() => format!("{} {}", self.title, self.input),
            _ => self.title.clone(),
        };
        reveal(&target)
    }
}

/// Spells out invisible characters, which could make a command look like a
/// different one.
pub fn reveal(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for char in text.chars() {
        let is_hidden = char.is_control() && !matches!(char, '\n' | '\t')
            || matches!(
                char,
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}'
            );
        if is_hidden {
            result.push_str(&format!("<U+{:04X}>", u32::from(char)));
        } else {
            result.push(char);
        }
    }
    result
}

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;
