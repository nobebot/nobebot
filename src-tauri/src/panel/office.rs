//! All teams and their tabs. Every tab has its own conversation, folder and
//! agents, and does not know about the others. They work at the same time, but
//! not in the same folder: nobody could tell who has changed what, so changes
//! could not be taken back.

mod cards;

pub use cards::change_view;

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
};

use super::{
    board::{
        self, Board,
        job::{Job, Report},
        repo::{self, Problem},
    },
    chat::{self, Chat, MAX_CHANGES, Outside, Room},
    folder::{Access, Known, Trust},
    saved::Saved,
    view::{
        Author, BoardView, DockBot, DockObstacle, DockTeam, DockView, FolderChange, FolderChanges,
        FolderSource, OfficeView, OtherView, TabView, TalkNews, TeamView, WorkView,
    },
};
use crate::{
    agent::engine::Engine,
    skills::SkillId,
    team::{Bot, BotId, Player, Role, TabId, Team, TeamId},
};

/// What the teams need from the rest of the app.
pub trait World {
    type Outside: Outside;
    fn outside(&self, tab: TabId) -> Self::Outside;
    /// The user looks at this tab now.
    fn select(&mut self, team: TeamId, tab: TabId);
    fn remove_team(&mut self, team: TeamId);
    fn save_folders(&mut self, folders: Vec<Known>);
    fn save_tab(&mut self, tab: &Saved);
    /// Also deletes what the engines remember, as far as that is possible.
    fn remove_tab(&mut self, tab: TabId, sessions: Vec<(Engine, String)>);
    /// What its bots work with.
    fn first_player(&self) -> Player;
    /// The user has the panel in front of them.
    fn is_watched(&self) -> bool;
    fn save_board(&mut self, board: &Board);
    /// Where the worktrees of a board go. Nowhere if the app saves nothing.
    fn home_for(&self, folder: &Path) -> Option<PathBuf>;
    /// Does something for a board in the background, and answers with
    /// `Input::Worked`.
    fn work(&mut self, job: Job);
    /// A number that was never used before.
    fn new_id(&mut self) -> u32;
    fn give_skills(&mut self, _bot: BotId, _skills: &[SkillId]) {}
}

/// What the app knows from the last time.
pub struct Past {
    /// There is always at least one team.
    pub teams: Vec<Team>,
    /// The team that the user has looked at.
    pub current: TeamId,
    /// The same for the tabs of every team.
    pub open: HashMap<TeamId, TabId>,
    pub tabs: Vec<Saved>,
    pub boards: Vec<Board>,
    /// Whether the user wants to see these tabs again.
    pub restore: bool,
}

/// Why nobody has got a message from the dock, if somebody knows.
pub type Given = Result<(), Option<DockObstacle>>;

#[derive(Debug)]
pub enum Input {
    /// The panel was loaded and needs everything.
    Load,
    /// For one tab. It names the tab, because the user may look at another one by
    /// now.
    Tab(TabId, chat::Input),
    /// A message from the dock. Answers whether the bots have got it.
    Give {
        tab: TabId,
        room: Room,
        text: String,
        answer: Sender<Given>,
    },
    /// For the board of the folder of this tab.
    Board(TabId, board::Input),
    /// Something for the board in this folder is done.
    Worked(PathBuf, u64, Report),
    Select(TabId),
    /// The user reads this conversation in the panel.
    Read(TabId, Room),
    /// The user has seen in the dock how the work in this tab has ended.
    Seen(TabId),
    /// The dock was loaded and needs everything.
    LoadDock,
    /// The user has turned to the panel.
    Watched,
    /// Another conversation in the folder of this tab.
    AddTab(TabId),
    RemoveTab(TabId),
    /// The user wants to work in this folder. A conversation about another one
    /// stays as it is, so this may open a new tab.
    ChooseFolder(TabId, PathBuf),
    SelectTeam(TeamId),
    /// The same, but in the folder of this tab.
    SelectTeamHere(TeamId, TabId),
    /// With the usual bots.
    CreateTeam(String),
    /// With bots that the user has agreed to. The boss is the first one. Everything about
    /// the folder is decided.
    FoundTeam {
        name: String,
        bots: Vec<Bot>,
        folder: Option<PathBuf>,
    },
    RenameTeam(TeamId, String),
    RemoveTeam(TeamId),
    /// With these skills from the library.
    AddBot(TeamId, Bot, Vec<SkillId>),
    ChangeBot(TeamId, Bot),
    RemoveBot(TeamId, BotId),
    /// The user takes a folder off the list. Answers whether that was possible.
    ForgetFolder(PathBuf, Sender<bool>),
    /// The user decides what the bots may do in a folder of the list. Answers whether it
    /// is there.
    SetAccess(PathBuf, Access, Sender<bool>),
    /// The user has decided whether they want to be asked at all.
    AccessChanged,
    /// Opens the tabs of the last time after all.
    BringBack,
    /// Forgets all conversations. Answers whether that was possible.
    ClearHistory(Sender<bool>),
    /// The user has agreed to something.
    TrustChanged,
    /// There is a new version of a program.
    RestartAgents,
    /// The user wants another profile. Ends the office, if nobody is working.
    /// Answers whether it has ended, and only when everything is on the disk.
    Leave(Sender<bool>),
    /// Something else needs all teams to rest until it says how it has ended. After
    /// `true`, the office ends as well. Answers whether they do.
    Rest(Sender<bool>, Receiver<bool>),
    /// The app ends, so everything has to be on the disk. Answers when it is.
    Save(Sender<()>),
}

pub struct Office<W: World> {
    world: W,
    trust: Trust,
    /// In the order of the list. Everything else about them is in their tabs, and
    /// every team has at least one.
    teams: Vec<TeamId>,
    tabs: Vec<Chat<W::Outside>>,
    /// Tabs of the last time that the user did not want to see. They stay on the
    /// disk.
    shelf: Vec<Saved>,
    /// The tab that the user has looked at last in every team.
    open: HashMap<TeamId, TabId>,
    /// The tab that the user looks at.
    current: TabId,
    /// At most one for every folder.
    boards: Vec<Board>,
    /// How much was done for them in the background.
    last_job: u64,
    /// What the panel knows about the others.
    shown: Option<Others>,
    /// What the dock knows.
    docked: Option<DockView>,
}

/// What the panel shows around the tab.
#[derive(Clone, PartialEq)]
struct Others {
    teams: Vec<TeamView>,
    tabs: Vec<TabView>,
    blocked: Option<OtherView>,
    needy: Option<OtherView>,
    shelved: usize,
    card: Option<board::CardId>,
    board: Option<BoardView>,
    together: FolderChanges,
    work: Option<WorkView>,
}

impl<W: World> Office<W> {
    pub fn new(world: W, past: Past, trust: Trust) -> Self {
        let mut office = Self {
            world,
            trust,
            teams: past.teams.iter().map(|team| team.id).collect(),
            tabs: Vec::new(),
            shelf: Vec::new(),
            open: past.open,
            current: TabId(0),
            boards: past.boards,
            last_job: 0,
            shown: None,
            docked: None,
        };
        for saved in past.tabs {
            // Tabs of teams that are gone were removed together with them.
            let Some(team) = past.teams.iter().find(|team| team.id == saved.team) else {
                continue;
            };
            if past.restore || office.is_of_card(saved.id) {
                office.restore(team.clone(), saved);
            } else if saved.is_empty() {
                // Otherwise there would be one more with every start.
                office.world.remove_tab(saved.id, saved.sessions());
            } else {
                office.shelf.push(saved);
            }
        }
        for team in past.teams {
            if office.own_tabs_of(team.id).next().is_none() {
                let folder = team.folder.clone();
                office.add_tab(team, folder);
            }
        }
        office.open_boards();
        office.show(office.open_tab(past.current));
        office
    }

    pub fn is_busy(&self) -> bool {
        self.tabs.iter().any(Chat::is_busy) || self.has_jobs()
    }

    /// Whether somebody goes on without the user.
    pub fn is_working(&self) -> bool {
        self.tabs
            .iter()
            .any(|chat| chat.is_busy() && !chat.is_waiting())
            || self.has_jobs()
    }

    pub fn handle(&mut self, input: Input) {
        self.take(input);
        self.follow_cards();
    }

    fn take(&mut self, input: Input) {
        match input {
            Input::Load => {
                // The panel has forgotten everything.
                self.shown = None;
                self.show(self.current);
            }
            Input::Tab(tab, input) => self.tell(tab, input),
            Input::Give {
                tab,
                room,
                text,
                answer,
            } => {
                let _ = answer.send(self.give(tab, room, text));
            }
            Input::Board(tab, input) => self.board_input(tab, input),
            Input::Worked(folder, number, report) => self.worked(&folder, number, report),
            Input::Select(tab) => self.show(tab),
            Input::Read(tab, room) => {
                self.show(tab);
                self.tell(tab, chat::Input::Show(room));
            }
            Input::Seen(tab) => {
                if let Some(chat) = self.tab_mut(tab) {
                    chat.seen();
                }
            }
            Input::LoadDock => self.docked = None,
            // The update after every input finds out.
            Input::Watched => {}
            Input::AddTab(tab) => {
                if let Some(chat) = self.tab(tab) {
                    let folder = self.home_of(tab);
                    let team = chat.own_team();
                    let tab = self.add_tab(team, folder);
                    self.show(tab);
                }
            }
            Input::RemoveTab(tab) => self.remove_tab(tab),
            Input::ChooseFolder(tab, folder) => self.choose_folder(tab, folder),
            Input::SelectTeam(team) => {
                if self.teams.contains(&team) {
                    self.show(self.open_tab(team));
                }
            }
            Input::SelectTeamHere(team, tab) => self.select_team_here(team, tab),
            Input::CreateTeam(name) => {
                let player = self.world.first_player();
                let bots = Role::STANDARD.map(|role| {
                    let mut bot = Bot::new(BotId(0), role);
                    bot.play_with(&player);
                    bot
                });
                self.create_team(&name, bots.into());
            }
            Input::FoundTeam { name, bots, folder } => {
                let tab = self.create_team(&name, bots);
                if let Some((tab, folder)) = tab.zip(folder) {
                    self.choose_folder(tab, folder);
                }
            }
            Input::RenameTeam(team, name) => {
                self.tell_team(team, || chat::Input::Rename(name.clone()));
            }
            Input::RemoveTeam(team) => self.remove_team(team),
            Input::AddBot(team, mut bot, skills) => {
                bot.id = BotId(self.world.new_id());
                self.world.give_skills(bot.id, &skills);
                self.change_bots(team, || chat::Input::SaveBot(bot.clone()));
            }
            Input::ChangeBot(team, bot) => {
                self.change_bots(team, || chat::Input::SaveBot(bot.clone()));
            }
            Input::RemoveBot(team, bot) => {
                self.change_bots(team, || chat::Input::RemoveBot(bot));
            }
            Input::ForgetFolder(folder, answer) => {
                // Only fails when nobody waits any more.
                let _ = answer.send(self.forget_folder(&folder));
            }
            Input::SetAccess(folder, access, answer) => {
                let is_known = self.trust.set_access(&folder, access);
                if is_known {
                    self.world.save_folders(self.trust.folders());
                    self.access_changed();
                }
                let _ = answer.send(is_known);
            }
            Input::AccessChanged => self.access_changed(),
            Input::TrustChanged => {
                for chat in &mut self.tabs {
                    chat.status_changed();
                }
                self.world.save_folders(self.trust.folders());
                self.compare_tab(self.current);
            }
            Input::BringBack => self.bring_back(),
            Input::ClearHistory(answer) => {
                let _ = answer.send(self.clear_history());
            }
            // Only `run` can end the office or let it wait.
            Input::Leave(answer) | Input::Rest(answer, _) => {
                let _ = answer.send(false);
            }
            Input::RestartAgents => {
                for chat in &mut self.tabs {
                    chat.rest();
                }
            }
            Input::Save(answer) => {
                self.save();
                let _ = answer.send(());
            }
        }
    }

    fn tab(&self, id: TabId) -> Option<&Chat<W::Outside>> {
        self.tabs.iter().find(|chat| chat.id() == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Chat<W::Outside>> {
        self.tabs.iter_mut().find(|chat| chat.id() == id)
    }

    fn tabs_of(&self, team: TeamId) -> impl Iterator<Item = &Chat<W::Outside>> {
        self.tabs.iter().filter(move |chat| chat.team().id == team)
    }

    /// Without those of the cards. There is always one.
    fn own_tabs_of(&self, team: TeamId) -> impl Iterator<Item = &Chat<W::Outside>> {
        self.tabs_of(team)
            .filter(|chat| !self.is_of_card(chat.id()))
    }

    /// The tab where the user was last in this team.
    fn open_tab(&self, team: TeamId) -> TabId {
        let mut tabs = self.tabs_of(team).map(Chat::id);
        let last = self.open.get(&team);
        let is_last = |tab: &TabId| Some(tab) == last;
        tabs.find(is_last)
            .or_else(|| self.own_tabs_of(team).next().map(Chat::id))
            .unwrap_or(self.current)
    }

    /// Who has to finish before this tab can work.
    fn blocker(&self, tab: TabId) -> Option<&Chat<W::Outside>> {
        let folder = self.tab(tab)?.folder()?;
        let mut others = self.tabs.iter().filter(|chat| chat.id() != tab);
        others.find(|chat| {
            let is_near = |other| is_shared(folder, other);
            chat.is_busy() && chat.folder().is_some_and(is_near)
        })
    }

    /// Another tab where somebody waits for the user.
    fn needy(&self) -> Option<&Chat<W::Outside>> {
        let mut others = self.tabs.iter().filter(|chat| chat.id() != self.current);
        others.find(|chat| chat.is_waiting())
    }

    fn tell(&mut self, tab: TabId, input: chat::Input) {
        // The button is disabled, but a click may have been on its way.
        // Nothing is taken back either while somebody else works in the folder.
        let needs_rest = matches!(
            input,
            chat::Input::Send(..)
                | chat::Input::SendWith { .. }
                | chat::Input::Compact(_)
                | chat::Input::Undo { .. }
        );
        if needs_rest && (self.blocker(tab).is_some() || self.has_job(tab)) {
            return;
        }
        let Some(index) = self.tabs.iter().position(|chat| chat.id() == tab) else {
            return;
        };
        let is_look = matches!(input, chat::Input::RefreshFolder);
        let is_news = is_look
            || matches!(
                input,
                chat::Input::Scanned(..) | chat::Input::ChooseFolder(_)
            );
        self.tabs[index].handle(input);
        if is_news {
            self.compare_tab(tab);
        }
        if is_look && tab == self.current {
            self.refresh_neighbors();
        }
        // All tabs of a team know the same about it.
        let team = self.tabs[index].own_team();
        for chat in &mut self.tabs {
            if chat.team().id == team.id {
                chat.follow(&team);
            }
        }
    }

    /// The panel shows what all of them know about the folder.
    fn refresh_neighbors(&mut self) {
        let others: Vec<TabId> = self
            .neighbors()
            .iter()
            .map(|chat| chat.id())
            .filter(|tab| *tab != self.current)
            .collect();
        for chat in &mut self.tabs {
            if others.contains(&chat.id()) {
                chat.handle(chat::Input::RefreshFolder);
            }
        }
    }

    fn tell_team(&mut self, team: TeamId, input: impl Fn() -> chat::Input) {
        for chat in &mut self.tabs {
            if chat.team().id == team {
                chat.handle(input());
            }
        }
    }

    /// The bots work in all tabs of their team, so all of them have to rest.
    fn change_bots(&mut self, team: TeamId, input: impl Fn() -> chat::Input) {
        if !self.tabs_of(team).any(Chat::is_busy) {
            self.tell_team(team, input);
        }
    }

    fn show(&mut self, tab: TabId) {
        let Some(team) = self.tab(tab).map(|chat| chat.team().id) else {
            return;
        };
        if tab != self.current {
            self.current = tab;
            self.open.insert(team, tab);
            self.world.select(team, tab);
        }
        for chat in &mut self.tabs {
            chat.set_open(chat.id() == tab);
        }
        if let Some(chat) = self.tab_mut(tab) {
            // Git and the files may have changed while nobody was looking.
            chat.handle(chat::Input::RefreshFolder);
            chat.handle(chat::Input::Load);
        }
        self.refresh_neighbors();
        self.compare_tab(tab);
    }

    fn add_tab(&mut self, team: Team, folder: Option<PathBuf>) -> TabId {
        let id = TabId(self.world.new_id());
        let outside = self.world.outside(id);
        let mut chat = Chat::new(outside, id, team, folder, self.trust.clone());
        chat.set_open(false);
        self.tabs.push(chat);
        id
    }

    fn restore(&mut self, team: Team, saved: Saved) {
        let outside = self.world.outside(saved.id);
        let mut chat = Chat::restore(outside, team, saved, self.trust.clone());
        chat.set_open(false);
        self.tabs.push(chat);
    }

    /// The user stays where they are.
    fn bring_back(&mut self) {
        for saved in std::mem::take(&mut self.shelf) {
            let team = self.tabs_of(saved.team).next();
            if let Some(team) = team.map(Chat::own_team) {
                self.restore(team, saved);
            }
        }
        // As if they had never been away.
        self.tabs.sort_by_key(|chat| chat.id().0);
    }

    /// Its files stay. There is always another tab in the team.
    fn remove_tab(&mut self, tab: TabId) {
        let Some(index) = self.tabs.iter().position(|chat| chat.id() == tab) else {
            return;
        };
        // The conversation about a card goes with its card.
        if self.tabs[index].is_busy() || self.is_of_card(tab) {
            return;
        }
        let team = self.tabs[index].own_team();
        let folder = self.tabs[index].folder().map(Path::to_owned);
        if self.own_tabs_of(team.id).count() == 1 {
            self.add_tab(team.clone(), folder);
        }
        let of_team: Vec<TabId> = self.own_tabs_of(team.id).map(Chat::id).collect();
        let place = of_team.iter().position(|known| *known == tab).unwrap_or(0);
        self.drop_tab(index);
        if self.current == tab {
            let next = of_team
                .get(place + 1)
                .or(of_team.get(place.wrapping_sub(1)));
            self.show(*next.expect("there is another one"));
        }
    }

    fn drop_tab(&mut self, index: usize) {
        // Its agents end when they are dropped.
        let chat = self.tabs.remove(index);
        self.world.remove_tab(chat.id(), chat.sessions());
    }

    /// Every team goes on with an empty tab in the folder where it was last.
    fn clear_history(&mut self) -> bool {
        if self.is_busy() {
            return false;
        }
        let shown = self.tab(self.current).map(|chat| chat.team().id);
        let old: Vec<TabId> = self.tabs.iter().map(Chat::id).collect();
        for team in self.teams.clone() {
            let Some(chat) = self.tab(self.open_tab(team)) else {
                continue;
            };
            let folder = self.home_of(chat.id());
            let tab = self.add_tab(chat.own_team(), folder);
            self.open.insert(team, tab);
        }
        let shelf = std::mem::take(&mut self.shelf).into_iter();
        let mut gone: Vec<_> = shelf.map(|tab| (tab.id, tab.sessions())).collect();
        self.tabs.retain(|chat| {
            let is_old = old.contains(&chat.id());
            if is_old {
                gone.push((chat.id(), chat.sessions()));
            }
            !is_old
        });
        self.forget_tabs(&old);
        // All at once, because an engine has to start for it.
        let sessions = gone.iter_mut().flat_map(|(_, all)| std::mem::take(all));
        let sessions: Vec<_> = sessions.collect();
        let mut sessions = Some(sessions);
        for (tab, _) in gone {
            self.world
                .remove_tab(tab, sessions.take().unwrap_or_default());
        }
        if let Some(team) = shown {
            self.show(self.open_tab(team));
        }
        true
    }

    fn choose_folder(&mut self, tab: TabId, folder: PathBuf) {
        self.world.save_folders(self.trust.folders());
        let Some(chat) = self.tab(tab) else {
            return;
        };
        // The conversation about a card stays in its worktree.
        let is_free = chat.is_empty() && !self.is_of_card(tab);
        if is_free || chat.folder() == Some(&folder) {
            return self.tell(tab, chat::Input::ChooseFolder(folder));
        }
        let team = chat.own_team();
        let tab = self.add_tab(team, None);
        self.tell(tab, chat::Input::ChooseFolder(folder));
        self.show(tab);
    }

    /// Another team, in the folder that the user looks at. If it has no conversation
    /// there, it gets one.
    fn select_team_here(&mut self, team: TeamId, tab: TabId) {
        if !self.teams.contains(&team) {
            return;
        }
        let last = self.open_tab(team);
        let Some(folder) = self.home_of(tab) else {
            return self.show(last);
        };
        let mut tabs: Vec<_> = self.own_tabs_of(team).collect();
        tabs.sort_by_key(|chat| chat.id() != last);
        let is_here = |chat: &&&Chat<W::Outside>| chat.folder() == Some(&folder);
        let next = match tabs.iter().find(is_here) {
            Some(chat) => chat.id(),
            None => {
                let empty = tabs
                    .iter()
                    .find(|chat| chat.is_empty())
                    .map(|chat| chat.id());
                let team = tabs[0].own_team();
                let next = empty.unwrap_or_else(|| self.add_tab(team, None));
                self.tell(next, chat::Input::ChooseFolder(folder));
                next
            }
        };
        self.show(next);
    }

    /// The bots get numbers of their own. Nothing happens if they are no team.
    fn create_team(&mut self, name: &str, bots: Vec<Bot>) -> Option<TabId> {
        let mut bots = bots.into_iter();
        let mut boss = bots.next()?;
        let id = TeamId(self.world.new_id());
        boss.id = BotId(self.world.new_id());
        let mut team = Team {
            id,
            name: crate::team::clean(name),
            folder: None,
            bots: vec![boss.clone()],
            allowed: Vec::new(),
        };
        // One after the other, so that everybody gets a name of their own.
        team.save(boss);
        for mut bot in bots {
            bot.id = BotId(self.world.new_id());
            team.save(bot);
        }
        if !team.is_valid() {
            return None;
        }
        let tab = self.add_tab(team.clone(), None);
        self.world.outside(tab).save(&team);
        self.teams.push(team.id);
        self.show(tab);
        Some(tab)
    }

    /// The files stay, and so do the conversations about them.
    fn forget_folder(&mut self, folder: &Path) -> bool {
        let is_used = |chat: &Chat<W::Outside>| chat.is_busy() && chat.folder() == Some(folder);
        if self.tabs.iter().any(is_used) || self.is_used_by_cards(folder) {
            return false;
        }
        self.trust.forget(folder);
        for chat in &mut self.tabs {
            chat.forget_folder(folder);
        }
        self.world.save_folders(self.trust.folders());
        true
    }

    /// Whoever may not go on stops at once.
    fn access_changed(&mut self) {
        for chat in &mut self.tabs {
            chat.handle(chat::Input::AccessChanged);
        }
        self.board_access_changed();
    }

    /// The last team stays, and so does one that is working.
    fn remove_team(&mut self, team: TeamId) {
        let index = self.teams.iter().position(|known| *known == team);
        let is_busy = self.tabs_of(team).any(Chat::is_busy);
        let Some(index) = index.filter(|_| !is_busy && self.teams.len() > 1) else {
            return;
        };
        let was_shown = self
            .tab(self.current)
            .is_some_and(|chat| chat.team().id == team);
        while let Some(tab) = self.tabs.iter().position(|chat| chat.team().id == team) {
            self.forget_tabs(&[self.tabs[tab].id()]);
            self.drop_tab(tab);
        }
        let (gone, kept): (Vec<_>, _) = std::mem::take(&mut self.shelf)
            .into_iter()
            .partition(|saved| saved.team == team);
        self.shelf = kept;
        for saved in gone {
            self.world.remove_tab(saved.id, saved.sessions());
        }
        self.teams.remove(index);
        self.open.remove(&team);
        self.world.remove_team(team);
        if was_shown {
            self.show(self.open_tab(self.teams[index.saturating_sub(1)]));
        }
    }

    /// Writes down what is new.
    pub fn save(&mut self) {
        for chat in &mut self.tabs {
            if let Some(tab) = chat.save() {
                self.world.save_tab(&tab);
            }
        }
        self.save_boards();
    }

    fn others(&self, team: TeamId) -> Others {
        let teams = self.teams.iter().map(|id| {
            let any = |is: fn(&TabView) -> bool| self.tabs_of(*id).any(|chat| is(&chat.summary()));
            let mut tabs = self.tabs_of(*id);
            TeamView {
                id: *id,
                name: tabs
                    .next()
                    .map(|chat| chat.team().name.clone())
                    .unwrap_or_default(),
                busy: any(|tab| tab.busy),
                waiting: any(|tab| tab.waiting),
                talk: self.own_tabs_of(*id).map(Chat::summary).fold(
                    TalkNews::default(),
                    |all, tab| TalkNews {
                        waiting: all.waiting || tab.waiting,
                        news: all.news || tab.news,
                    },
                ),
            }
        });
        let show = |chat: &Chat<W::Outside>| {
            let TabView {
                id,
                name,
                title,
                waiting,
                ..
            } = chat.summary();
            OtherView {
                team: chat.team().id,
                tab: id,
                name: if name.is_empty() { title } else { name },
                waiting,
            }
        };
        Others {
            teams: teams.collect(),
            tabs: self
                .tabs_of(team)
                .map(|chat| TabView {
                    card: self.card_id(chat.id()),
                    ..chat.summary()
                })
                .collect(),
            blocked: self.blocker(self.current).map(show),
            needy: self.needy().map(show),
            shelved: self.shelf.len(),
            card: self.card_id(self.current),
            board: self.board_view(self.current),
            together: self.folder_changes(),
            work: self.work_view(self.current),
        }
    }

    /// All conversations in the folder of the user that the shown one is about. If it is in
    /// there itself, it is the first one. Then come those of its team.
    fn neighbors(&self) -> Vec<&Chat<W::Outside>> {
        let Some((shown, folder)) = self.tab(self.current).zip(self.home_of(self.current)) else {
            return Vec::new();
        };
        let mut chats: Vec<_> = self.tabs.iter().collect();
        chats.retain(|chat| chat.folder() == Some(&folder));
        chats.sort_by_key(|chat| (chat.id() != shown.id(), chat.team().id != shown.team().id));
        chats
    }

    /// What git knows about the folder. The conversations add who has done it.
    fn folder_changes(&self) -> FolderChanges {
        let chats = self.chat_changes();
        let (source, changes) = match self.uncommitted() {
            None => return chats,
            Some(uncommitted) => match &uncommitted.known {
                Some(Ok(changes)) => (FolderSource::Git, &changes[..]),
                Some(Err(Problem::NoGit | Problem::NoCommit)) => return chats,
                Some(Err(_)) => (FolderSource::Failed, &[][..]),
                None if uncommitted.is_looking && chats.files.is_empty() => {
                    (FolderSource::Looking, &[][..])
                }
                None => return chats,
            },
        };
        let known: HashMap<&Path, &FolderChange> = chats
            .files
            .iter()
            .map(|file| (Path::new(&file.change.path), file))
            .collect();
        let first = self.neighbors().first().map(|chat| chat.id());
        let files = changes.iter().take(MAX_CHANGES).map(|change| {
            let mut view = change_view(change);
            let known = known.get(Path::new(&view.path));
            view.undo = known.is_some_and(|known| known.change.undo);
            FolderChange {
                own: match known {
                    Some(known) => known.own.clone(),
                    None => first.map(|_| view.path.clone()),
                },
                tab: known
                    .map(|known| known.tab)
                    .or(first)
                    .unwrap_or(self.current),
                teams: known.map(|known| known.teams.clone()).unwrap_or_default(),
                change: view,
            }
        });
        FolderChanges {
            source,
            files: files.collect(),
            size: repo::size(changes),
            partial: false,
        }
    }

    /// Every conversation compares with the time when it has begun, so each may know
    /// about other files.
    fn chat_changes(&self) -> FolderChanges {
        let mut files: BTreeMap<String, FolderChange> = BTreeMap::new();
        let mut partial = false;
        for chat in self.neighbors() {
            partial |= chat.has_more_changes();
            for (change, is_sure) in chat.changed_files() {
                let path = change.path.clone();
                let known = files.entry(path).or_insert_with_key(|path| FolderChange {
                    change: change.clone(),
                    own: Some(path.clone()),
                    tab: chat.id(),
                    teams: Vec::new(),
                });
                // Only this one can take it back.
                if change.undo && !known.change.undo {
                    known.change = change;
                    known.tab = chat.id();
                }
                let Some(sure) = is_sure else {
                    continue;
                };
                let team = chat.team().id;
                match known.teams.iter_mut().find(|author| author.team == team) {
                    Some(author) => author.sure |= sure,
                    None => known.teams.push(Author { team, sure }),
                }
            }
        }
        let files: Vec<FolderChange> = files.into_values().collect();
        FolderChanges {
            source: FolderSource::Chats,
            size: repo::size_of(files.iter().map(|file| file.change.lines)),
            files,
            partial,
        }
    }

    /// What changed since the last call.
    pub fn update(&mut self) -> Option<OfficeView> {
        let tab = self.current;
        let team = self.tab(tab)?.team().id;
        let others = self.others(team);
        let is_news = self.shown.as_ref() != Some(&others);
        let chat = self.tab_mut(tab)?;
        if is_news {
            chat.status_changed();
        }
        let update = chat.update()?;
        self.shown = Some(others.clone());
        let Others {
            teams,
            tabs,
            blocked,
            needy,
            shelved,
            card,
            board,
            together,
            work,
        } = others;
        Some(OfficeView {
            team,
            teams,
            tab,
            tabs,
            blocked,
            needy,
            shelved,
            card,
            board,
            together,
            work,
            update,
        })
    }
}

/// What the dock shows, for all teams.
impl<W: World> Office<W> {
    /// Everybody, if something is different since the last call.
    pub fn update_dock(&mut self) -> Option<DockView> {
        if self.world.is_watched()
            && let Some(chat) = self.tab_mut(self.current)
        {
            chat.watched();
        }
        let teams = self.teams.iter().filter_map(|id| {
            let team = self.tabs_of(*id).next()?.team();
            Some(DockTeam {
                id: *id,
                name: team.name.clone(),
                bots: team
                    .bots
                    .iter()
                    .map(|bot| self.dock_bot(bot, *id))
                    .collect(),
            })
        });
        let view = DockView {
            team: self.tab(self.current)?.team().id,
            teams: teams.collect(),
        };
        if self.docked.as_ref() == Some(&view) {
            return None;
        }
        self.docked = Some(view.clone());
        Some(view)
    }

    /// Unlike `tell`, it says so if nobody gets the message.
    fn give(&mut self, tab: TabId, room: Room, text: String) -> Given {
        let chat = self.tab(tab).ok_or(None)?;
        let is_there = room.is_none_or(|bot| chat.team().bot(bot).is_some());
        if !is_there || text.trim().is_empty() {
            return Err(None);
        }
        // The dock may not have known about it yet.
        if let Some(obstacle) = self.dock_obstacle(chat) {
            return Err(Some(obstacle));
        }
        self.tell(tab, chat::Input::Send(room, text));
        // Only the attempt shows whether the folder is still as it was.
        let is_ready = self.tab(tab).is_some_and(Chat::is_ready);
        is_ready.then_some(()).ok_or(Some(DockObstacle::Folder))
    }

    /// Why nobody can write to the bots of this tab now.
    fn dock_obstacle(&self, chat: &Chat<W::Outside>) -> Option<DockObstacle> {
        if !chat.is_ready() {
            Some(DockObstacle::Folder)
        } else if chat.is_busy() || self.has_job(chat.id()) {
            Some(DockObstacle::Busy)
        } else {
            self.blocker(chat.id()).map(|_| DockObstacle::Blocked)
        }
    }

    fn dock_bot(&self, bot: &Bot, team: TeamId) -> DockBot {
        let open = self.open_tab(team);
        // Nobody can write any more where a card is done.
        let tabs = self
            .tabs_of(team)
            .filter(|chat| !self.is_of_done_card(chat.id()));
        let pages = tabs.map(|chat| (chat, chat.page(bot.id)));
        // It may work in one tab while it waits in another one.
        let first = pages.max_by_key(|(chat, page)| (page.mood, page.ended, chat.id() == open));
        let (chat, page) = first.expect("every team has a tab of its own");
        let has_more = self.tabs_of(team).nth(1).is_some();
        DockBot {
            id: bot.id,
            role: bot.role,
            name: bot.name.clone(),
            shape: bot.shape,
            color: bot.color,
            tab: chat.id(),
            tab_name: has_more.then(|| {
                let TabView { name, title, .. } = chat.summary();
                if name.is_empty() { title } else { name }
            }),
            obstacle: self.dock_obstacle(chat),
            page,
        }
    }
}

/// Whether one of the folders is the other one, or lies in it.
fn is_shared(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let (a, b) = (real(a), real(b));
    a.starts_with(&b) || b.starts_with(&a)
}

#[cfg(test)]
#[path = "office_tests.rs"]
mod tests;
