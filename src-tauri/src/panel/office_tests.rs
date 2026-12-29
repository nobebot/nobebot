use std::{cell::RefCell, path::Path, rc::Rc};

use super::*;
use crate::{
    agent::engine::{Engine, Host},
    news::News,
    panel::{
        changes::Snapshot,
        chat::{BotEvent, Input as ChatInput},
        diary::Mood,
        folder::tests::TempDir,
    },
    settings::Values,
    stats::Fact,
};

#[derive(Default)]
pub(super) struct Seen {
    pub values: Values,
    /// What is on the disk.
    pub tabs: Vec<Saved>,
    pub boards: Vec<Board>,
    /// What has to be done in the background.
    pub jobs: Vec<Job>,
    /// Where worktrees go.
    pub home: Option<PathBuf>,
    /// Agents and scans that somebody waits for.
    pub runs: Vec<(TabId, u32, PathBuf)>,
    pub scans: Vec<(TabId, u32, PathBuf, Scanned, Scanned)>,
    /// What the engines should forget.
    forgotten: Vec<(Engine, String)>,
    /// Who has started an agent, and where.
    launches: Vec<(TabId, std::path::PathBuf)>,
    /// The user has the panel in front of them.
    pub is_watched: bool,
}

#[derive(Clone)]
pub(super) struct Fake(Rc<RefCell<Seen>>, TabId);

impl World for Fake {
    type Outside = Self;
    fn outside(&self, tab: TabId) -> Self {
        Self(self.0.clone(), tab)
    }
    fn select(&mut self, team: TeamId, tab: TabId) {
        let values = &mut self.0.borrow_mut().values;
        values.current = team;
        values.open_tabs.insert(team, tab);
    }
    fn remove_team(&mut self, team: TeamId) {
        let values = &mut self.0.borrow_mut().values;
        values.teams.retain(|known| known.id != team);
    }
    fn save_folders(&mut self, folders: Vec<Known>) {
        self.0.borrow_mut().values.folders = Some(folders);
    }
    fn save_tab(&mut self, tab: &Saved) {
        let tabs = &mut self.0.borrow_mut().tabs;
        tabs.retain(|known| known.id != tab.id);
        tabs.push(tab.clone());
    }
    fn remove_tab(&mut self, tab: TabId, sessions: Vec<(Engine, String)>) {
        let mut seen = self.0.borrow_mut();
        seen.tabs.retain(|known| known.id != tab);
        seen.forgotten.extend(sessions);
    }
    fn save_board(&mut self, board: &Board) {
        let boards = &mut self.0.borrow_mut().boards;
        boards.retain(|known| known.folder != board.folder);
        // Like on the disk.
        let json = serde_json::to_vec(board).unwrap();
        boards.push(serde_json::from_slice(&json).unwrap());
    }
    fn home_for(&self, _: &Path) -> Option<PathBuf> {
        self.0.borrow().home.clone()
    }
    fn work(&mut self, job: Job) {
        self.0.borrow_mut().jobs.push(job);
    }
    fn is_watched(&self) -> bool {
        self.0.borrow().is_watched
    }
    fn first_player(&self) -> Player {
        self.0.borrow().values.new_bot.clone()
    }
    fn new_id(&mut self) -> u32 {
        self.0.borrow_mut().values.new_id()
    }
}

type Scanned = Option<std::sync::Arc<Snapshot>>;

impl Outside for Fake {
    fn launch(&mut self, run: u32, _: Host, folder: &Path, _: &Team) {
        let launch = (self.1, folder.to_owned());
        let mut seen = self.0.borrow_mut();
        seen.launches.push(launch);
        seen.runs.push((self.1, run, folder.to_owned()));
    }
    fn scan(&mut self, scan: u32, folder: &Path, before: Scanned, known: Scanned) {
        let scan = (self.1, scan, folder.to_owned(), before, known);
        self.0.borrow_mut().scans.push(scan);
    }
    fn save(&mut self, team: &Team) {
        self.0.borrow_mut().values.save(team);
    }
    fn is_on(&self, _: Engine) -> bool {
        true
    }
    fn call_user(&mut self) {}
    fn notify(&mut self, _: News, _: &Bot, _: Option<&Path>) {}
    fn count(&mut self, _: Fact) {}
    fn bot(&mut self, _: BotId, _: Engine, _: Option<&str>, _: BotEvent) {}
}

const FIRST: TeamId = TeamId(1);

struct Sim {
    office: Office<Fake>,
    seen: Rc<RefCell<Seen>>,
    dirs: [TempDir; 2],
    second: TeamId,
    /// The tabs of the two teams.
    tabs: [TabId; 2],
}

pub(super) fn office(seen: &Rc<RefCell<Seen>>, trust: Trust) -> Office<Fake> {
    let past = {
        let seen = seen.borrow();
        Past {
            teams: seen.values.teams.clone(),
            current: seen.values.current,
            open: seen.values.open_tabs.clone(),
            tabs: seen.tabs.clone(),
            boards: seen.boards.clone(),
            restore: seen.values.restore_tabs,
        }
    };
    Office::new(Fake(seen.clone(), TabId(0)), past, trust)
}

/// Two teams with a folder each. The user looks at the second one.
fn sim() -> Sim {
    let seen = Rc::<RefCell<Seen>>::default();
    let mut office = office(&seen, Trust::default());
    let first = office.current;
    office.handle(Input::CreateTeam("Shop: new".into()));
    let view = office.update().unwrap();
    let tabs = [first, view.tab];
    let dirs = tabs.map(|tab| {
        let dir = TempDir::new();
        dir.git_init();
        office.trust.add(&dir.0);
        office.handle(Input::ChooseFolder(tab, dir.0.clone()));
        dir
    });
    Sim {
        office,
        seen,
        dirs,
        second: view.team,
        tabs,
    }
}

impl Sim {
    fn send(&mut self, tab: TabId) {
        let input = ChatInput::Send(None, "hello".into());
        self.office.handle(Input::Tab(tab, input));
    }

    fn stop(&mut self, tab: TabId) {
        self.office.handle(Input::Tab(tab, ChatInput::Stop));
    }

    /// Says something, so that the tab has a conversation.
    fn talk(&mut self, tab: TabId) {
        self.send(tab);
        self.stop(tab);
    }

    fn update(&mut self) -> OfficeView {
        self.office.update().unwrap()
    }

    fn restart(&mut self) {
        self.office.save();
        let trust = Trust::new(self.office.trust.folders());
        self.office = office(&self.seen, trust);
        self.office.handle(Input::Load);
    }
}

#[test]
fn a_new_team_has_its_own_bots_and_is_remembered() {
    let sim = sim();
    let values = &sim.seen.borrow().values;
    assert_eq!(values.current, sim.second);
    let [first, second] = &values.teams[..] else {
        panic!("two teams");
    };
    assert_eq!(second.name, "Shop new");
    assert!(second.is_valid());
    assert!(second.bots.iter().all(|bot| first.bot(bot.id).is_none()));
    assert_eq!(first.folder.as_ref(), Some(&sim.dirs[0].0));
    assert_eq!(second.folder.as_ref(), Some(&sim.dirs[1].0));
}

#[test]
fn a_new_team_works_with_the_model_from_the_settings() {
    let mut sim = sim();
    let player = Player {
        engine: Engine::Claude,
        model: Some("haiku".into()),
        effort: None,
    };
    sim.seen.borrow_mut().values.new_bot = player;
    sim.office.handle(Input::CreateTeam("Third".into()));
    let teams = &sim.seen.borrow().values.teams;
    let models = |team: &Team| -> Vec<_> {
        let bots = team.bots.iter();
        bots.map(|bot| (bot.engine, bot.model.clone())).collect()
    };
    assert_eq!(models(&teams[1]), [const { (Engine::OpenCode, None) }; 4]);
    assert!(
        models(&teams[2])
            .iter()
            .all(|used| *used == (Engine::Claude, Some("haiku".into())))
    );
}

#[test]
fn a_team_that_the_user_has_agreed_to_is_just_like_any_other() {
    let mut sim = sim();
    let bot = |role, name: &str| Bot {
        name: name.into(),
        ..Bot::new(BotId(0), role)
    };
    let found = |bots: Vec<Bot>, folder| Input::FoundTeam {
        name: "Shop: two".into(),
        bots,
        folder,
    };
    let count = |sim: &Sim| sim.seen.borrow().values.teams.len();
    let before = count(&sim);
    sim.office.handle(found(Vec::new(), None));
    sim.office.handle(found(vec![bot(Role::Builder, "")], None));
    assert_eq!(count(&sim), before, "without a boss it is no team");

    let bots = vec![
        bot(Role::Boss, "Ola"),
        bot(Role::Builder, "Kasa"),
        bot(Role::Custom, "kasa"),
    ];
    let folder = sim.dirs[1].0.clone();
    sim.office.handle(found(bots, Some(folder.clone())));
    let values = &sim.seen.borrow().values;
    let team = values.teams.last().unwrap();
    assert_eq!((values.current, team.name.as_str()), (team.id, "Shop two"));
    let names: Vec<&str> = team.bots.iter().map(Bot::name).collect();
    assert_eq!(names, ["Ola", "Kasa", "kasa 2"]);
    assert_eq!(team.folder.as_ref(), Some(&folder));
    assert!(team.allowed.is_empty());
    let mut ids: Vec<u32> = values
        .teams
        .iter()
        .flat_map(|team| team.bots.iter().map(|bot| bot.id.0))
        .collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert!(ids.len() == all && ids[0] > 0);
}

#[test]
fn tabs_work_at_the_same_time_in_different_folders() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    sim.send(second);
    sim.send(first);
    let folders = [1, 0].map(|index| sim.dirs[index].0.clone());
    let expected: Vec<_> = [second, first].into_iter().zip(folders).collect();
    assert_eq!(sim.seen.borrow().launches, expected);

    sim.office.handle(Input::SelectTeam(FIRST));
    let view = sim.update();
    let busy: Vec<bool> = view.teams.iter().map(|team| team.busy).collect();
    assert_eq!(busy, [true, true]);
    assert!(view.blocked.is_none());
    // One of them stops, and the other one goes on.
    sim.stop(second);
    assert!(sim.office.tab(first).unwrap().is_busy());
    assert!(sim.office.is_busy());
}

#[test]
fn only_one_tab_works_in_a_folder_and_in_what_lies_in_it() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    let inner = sim.dirs[1].0.join("inner");
    std::fs::create_dir(&inner).unwrap();
    sim.office.trust.add(&inner);
    for folder in [sim.dirs[1].0.clone(), inner] {
        sim.office.handle(Input::ChooseFolder(first, folder));
        sim.office.handle(Input::SelectTeam(FIRST));
        for (works, waits) in [(first, second), (second, first)] {
            sim.send(works);
            sim.send(waits);
            assert!(!sim.office.tab(waits).unwrap().is_busy());
            sim.office.handle(Input::Load);
            let blocked = sim.update().blocked.map(|other| other.tab);
            assert_eq!(blocked, (waits == first).then_some(works));
            sim.stop(works);
            assert!(sim.update().blocked.is_none());
        }
        // It has no conversation, so that it can take another folder.
        let clear = ChatInput::NewChat(None);
        sim.office.handle(Input::Tab(first, clear));
    }
}

#[test]
fn another_team_goes_on_in_the_same_folder() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    let (team, folder) = (sim.second, sim.dirs[1].0.clone());
    // The first team has no conversation yet, so its empty tab is enough.
    sim.office.handle(Input::SelectTeamHere(FIRST, second));
    assert_eq!(sim.update().tab, first);
    assert_eq!(sim.office.tab(first).unwrap().folder(), Some(&*folder));
    // It goes back to the conversation that is there already.
    sim.office.handle(Input::SelectTeamHere(team, first));
    assert_eq!(sim.update().tab, second);

    // A conversation about another folder stays as it is.
    sim.talk(second);
    let other = sim.dirs[0].0.clone();
    sim.office.handle(Input::ChooseFolder(first, other.clone()));
    sim.office.handle(Input::SelectTeamHere(team, first));
    let view = sim.update();
    assert!(view.tab != second && view.team == team && view.tabs.len() == 2);
    assert_eq!(sim.office.tab(view.tab).unwrap().folder(), Some(&*other));
    assert_eq!(sim.office.tab(second).unwrap().folder(), Some(&*folder));
}

#[test]
fn tells_whose_bots_have_changed_a_file_only_if_it_is_known() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    let elsewhere = sim.update().together;
    assert!(elsewhere.files.is_empty());
    {
        let chat = sim.office.tab_mut(first).unwrap();
        chat.pretend("a", Some(None));
        chat.pretend("b", Some(Some("make")));
        chat.pretend("c", None);
    }
    let chat = sim.office.tab_mut(second).unwrap();
    chat.pretend("a", None);
    chat.pretend("b", Some(None));
    chat.pretend("d", None);

    // The first team works in another folder.
    sim.office.handle(Input::Load);
    let paths = |view: &OfficeView| {
        let files = view.together.files.iter();
        files
            .map(|file| file.change.path.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(&sim.update()), ["a", "b", "d"]);

    sim.office
        .tab_mut(first)
        .unwrap()
        .pretend_in(&sim.dirs[1].0);
    sim.office.handle(Input::Load);
    let view = sim.update();
    assert_eq!(paths(&view), ["a", "b", "c", "d"]);
    let author = |team, sure| Author { team, sure };
    let known: Vec<_> = view
        .together
        .files
        .iter()
        .map(|file| (file.tab, file.teams.clone()))
        .collect();
    assert_eq!(
        known,
        [
            // Only the first one can take it back.
            (first, vec![author(FIRST, true)]),
            (second, vec![author(sim.second, true), author(FIRST, false)]),
            (first, vec![]),
            (second, vec![]),
        ]
    );
}

#[test]
fn tells_which_team_has_news_in_its_conversations() {
    let mut sim = sim();
    let [first, _] = sim.tabs;
    assert_eq!(sim.update().teams[0].talk, TalkNews::default());
    sim.talk(first);
    sim.office.handle(Input::Load);
    let view = sim.update();
    let summary = sim.office.tab(first).unwrap().summary();
    assert_eq!(view.teams[0].talk.news, summary.news);
    assert_eq!(view.teams[0].talk.waiting, summary.waiting);
}

#[test]
fn removes_a_team_that_does_not_work() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    sim.send(second);
    sim.office.save();
    sim.office.handle(Input::RemoveTeam(sim.second));
    assert_eq!(sim.seen.borrow().values.teams.len(), 2);
    sim.stop(second);
    sim.office.handle(Input::RemoveTeam(sim.second));
    let view = sim.update();
    assert_eq!((view.team, view.tab, view.teams.len()), (FIRST, first, 1));
    assert_eq!(sim.seen.borrow().values.current, FIRST);
    assert!(sim.seen.borrow().tabs.iter().all(|tab| tab.id == first));
    assert!(sim.dirs[1].0.join(".git").exists(), "its files stay");

    // There is always one.
    sim.office.handle(Input::RemoveTeam(FIRST));
    assert_eq!(sim.office.update().map(|view| view.teams.len()), None);
    assert_eq!(sim.seen.borrow().values.teams.len(), 1);
}

#[test]
fn tabs_are_there_again_after_a_restart() {
    let mut sim = sim();
    let [_, second] = sim.tabs;
    sim.talk(second);
    sim.office.handle(Input::AddTab(second));
    let third = sim.update().tab;
    let name = ChatInput::Name("Ideas".into());
    sim.office.handle(Input::Tab(third, name));
    sim.restart();
    let view = sim.update();
    assert_eq!((view.team, view.tab), (sim.second, third));
    let tabs: Vec<_> = view
        .tabs
        .iter()
        .map(|tab| (tab.id, tab.name.as_str(), tab.title.as_str(), tab.empty))
        .collect();
    assert_eq!(
        tabs,
        [(second, "", "hello", false), (third, "Ideas", "", true)]
    );
    let folder = sim.dirs[1].0.clone();
    let is_there = |chat: &Chat<Fake>| chat.folder() == Some(&folder);
    assert!(sim.office.tabs_of(sim.second).all(is_there));
    assert!(view.update.status.folder.unwrap().ready, "still trusted");
}

#[test]
fn the_user_can_begin_without_the_tabs_of_the_last_time() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    sim.talk(second);
    sim.office.handle(Input::AddTab(second));
    let empty = sim.update().tab;
    sim.seen.borrow_mut().values.restore_tabs = false;
    sim.restart();
    let view = sim.update();
    assert_eq!(
        (view.team, view.tabs.len(), view.shelved),
        (sim.second, 1, 1)
    );
    assert!(view.tabs[0].empty && ![second, empty].contains(&view.tab));
    let folder = view.update.status.folder.unwrap();
    assert!(folder.ready, "in the folder of the team");
    // What nobody would miss does not pile up.
    let saved = |sim: &Sim| -> Vec<TabId> {
        let seen = sim.seen.borrow();
        seen.tabs.iter().map(|tab| tab.id).collect()
    };
    assert_eq!(saved(&sim)[..1], [second]);
    assert!(!saved(&sim).contains(&empty) && !saved(&sim).contains(&first));
    sim.restart();
    sim.office.save();
    assert_eq!(saved(&sim).len(), 3, "one, and a new one for every team");

    let now = sim.update().tab;
    sim.office.handle(Input::BringBack);
    let view = sim.update();
    assert_eq!((view.tab, view.shelved), (now, 0));
    let tabs: Vec<_> = view.tabs.iter().map(|tab| tab.title.as_str()).collect();
    assert_eq!(tabs, ["hello", ""]);
}

#[test]
fn forgets_all_conversations_and_nothing_else() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    // One that is closed, and one that is open.
    sim.talk(second);
    sim.seen.borrow_mut().values.restore_tabs = false;
    sim.restart();
    let open = sim.update().tab;
    sim.send(open);
    let clear = |sim: &mut Sim| {
        let (sender, answer) = std::sync::mpsc::channel();
        sim.office.handle(Input::ClearHistory(sender));
        answer.recv().unwrap()
    };
    assert!(!clear(&mut sim), "somebody works");
    assert_eq!(sim.update().tab, open);
    sim.stop(open);
    sim.office.save();
    let teams = sim.seen.borrow().values.teams.clone();

    assert!(clear(&mut sim));
    let view = sim.update();
    assert_eq!((view.team, view.shelved), (sim.second, 0));
    assert!(view.tabs.len() == 1 && view.tabs[0].empty);
    let folder = view.update.status.folder.unwrap();
    assert!(folder.ready, "in the same folder, and still trusted");
    sim.office.save();
    let seen = sim.seen.borrow();
    assert_eq!(seen.values.teams, teams);
    assert_eq!(seen.tabs.len(), 2, "an empty one for every team");
    for tab in &seen.tabs {
        assert!(tab.is_empty() && ![first, second, open].contains(&tab.id));
    }
}

#[test]
fn a_removed_team_takes_its_closed_tabs_along() {
    let mut sim = sim();
    let [_, second] = sim.tabs;
    sim.talk(second);
    sim.seen.borrow_mut().values.restore_tabs = false;
    sim.restart();
    sim.office.handle(Input::RemoveTeam(sim.second));
    assert_eq!(sim.update().shelved, 0);
    assert!(sim.seen.borrow().tabs.iter().all(|tab| tab.id != second));
}

#[test]
fn only_a_team_at_rest_makes_room_for_another_profile() {
    let leave = |sim: Sim| {
        let (sender, inputs) = std::sync::mpsc::channel();
        let (answer, answered) = std::sync::mpsc::channel();
        sender.send(Input::Leave(answer)).unwrap();
        drop(sender);
        crate::panel::run(sim.office, &inputs, |_| {});
        (answered.recv().unwrap(), sim.seen)
    };
    let mut busy = sim();
    busy.send(busy.tabs[0]);
    assert!(!leave(busy).0);

    let mut resting = sim();
    let [first, _] = resting.tabs;
    resting.talk(first);
    let (has_left, seen) = leave(resting);
    assert!(has_left);
    let seen = seen.borrow();
    let tab = seen.tabs.iter().find(|tab| tab.id == first);
    assert!(!tab.unwrap().is_empty(), "it is on the disk");
}

#[test]
fn an_update_waits_for_the_bots_and_the_bots_for_an_update() {
    use std::sync::mpsc::channel;

    // How the update has ended, or `None` if it could not begin. Then what came after it.
    let update = |sim: Sim, is_done: bool| {
        let tab = sim.tabs[0];
        let (sender, inputs) = channel();
        let (answer, answered) = channel();
        let (verdict, end) = channel();
        sender.send(Input::Rest(answer, end)).unwrap();
        // The user gives a bot something to do in the meantime.
        let (given, was_given) = channel();
        let task = Input::Give {
            tab,
            room: None,
            text: "Go on".into(),
            answer: given,
        };
        sender.send(task).unwrap();
        drop(sender);
        verdict.send(is_done).unwrap();
        crate::panel::run(sim.office, &inputs, |_| {});
        (answered.recv().unwrap(), was_given.try_recv().is_ok())
    };
    let mut busy = sim();
    busy.send(busy.tabs[0]);
    assert_eq!(update(busy, true), (false, true));
    assert_eq!(update(sim(), true), (true, false), "the app ends");
    assert_eq!(update(sim(), false), (true, true), "the old version stays");
}

#[test]
fn remembers_the_folders_whenever_the_list_changes() {
    let mut sim = sim();
    let folder = sim.dirs[1].0.clone();
    let known = |sim: &Sim| {
        let folders = sim.seen.borrow().values.known_folders();
        folders.iter().any(|known| known.path == folder)
    };
    assert!(known(&sim));
    let (answer, _) = std::sync::mpsc::channel();
    let forget = Input::ForgetFolder(folder.clone(), answer);
    sim.office.handle(forget);
    assert!(!known(&sim));
}

#[test]
fn another_folder_does_not_touch_the_conversation() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    let other = sim.dirs[0].0.clone();
    sim.talk(second);
    sim.office
        .handle(Input::ChooseFolder(second, other.clone()));
    let view = sim.update();
    assert!(view.tab != second && view.tabs.len() == 2);
    assert!(view.update.items.is_empty());
    assert_eq!(sim.office.tab(view.tab).unwrap().folder(), Some(&*other));
    let stays = sim.office.tab(second).unwrap();
    assert_eq!(stays.folder(), Some(&*sim.dirs[1].0));
    assert!(!stays.is_empty());

    // Nothing was said here, so there is nothing to keep.
    let folder = sim.dirs[1].0.clone();
    sim.office
        .handle(Input::ChooseFolder(first, folder.clone()));
    assert_eq!(sim.office.tabs_of(FIRST).count(), 1);
    assert_eq!(sim.office.tab(first).unwrap().folder(), Some(&*folder));
}

#[test]
fn removes_a_tab_and_shows_the_next_one() {
    let mut sim = sim();
    let [_, second] = sim.tabs;
    sim.office.handle(Input::AddTab(second));
    let third = sim.update().tab;
    sim.office.handle(Input::Select(second));
    sim.send(second);
    sim.office.handle(Input::RemoveTab(second));
    assert_eq!(sim.update().tab, second, "somebody works there");
    sim.stop(second);
    sim.office.save();
    sim.office.handle(Input::RemoveTab(second));
    assert_eq!(sim.update().tab, third);
    sim.office.save();
    let is_gone = |sim: &Sim, tab| sim.seen.borrow().tabs.iter().all(|known| known.id != tab);
    assert!(is_gone(&sim, second));

    // The last one makes room for a new one in the same folder.
    sim.office.handle(Input::RemoveTab(third));
    let view = sim.update();
    assert!(view.tabs.len() == 1 && view.tab != third);
    assert_eq!(
        sim.office.tab(view.tab).unwrap().folder(),
        Some(&*sim.dirs[1].0)
    );
}

#[test]
fn all_tabs_of_a_team_know_the_same_bots() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    sim.office.handle(Input::AddTab(second));
    let third = sim.update().tab;
    sim.office
        .handle(Input::RenameTeam(sim.second, "Shop".into()));
    let bot = Bot::new(BotId(0), Role::Designer);
    sim.office
        .handle(Input::AddBot(sim.second, bot, Vec::new()));
    let teams = [second, third].map(|tab| sim.office.tab(tab).unwrap().team().clone());
    assert_eq!(teams[0], teams[1]);
    assert_eq!((teams[0].name.as_str(), teams[0].bots.len()), ("Shop", 5));
    assert_eq!(sim.office.tab(first).unwrap().team().bots.len(), 4);

    // Not while somebody works in any of them.
    sim.send(second);
    let gone = teams[0].bots[1].id;
    sim.office.handle(Input::RemoveBot(sim.second, gone));
    assert!(sim.office.tab(third).unwrap().team().bot(gone).is_some());
}

#[test]
fn a_new_bot_gets_a_number_of_its_own() {
    let mut sim = sim();
    let mut bot = Bot::new(BotId(2), Role::Designer);
    bot.name = "Ola".into();
    sim.office
        .handle(Input::AddBot(sim.second, bot, Vec::new()));
    let values = &sim.seen.borrow().values;
    assert_eq!(values.teams[0].bots.len(), 4);
    let ola = values.teams[1].bots.last().unwrap();
    assert_eq!(ola.name, "Ola");
    let mut ids: Vec<u32> = values
        .teams
        .iter()
        .flat_map(|team| team.bots.iter().map(|bot| bot.id.0))
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 9);
}

impl Sim {
    fn set_access(&mut self, folder: &Path, access: Access) -> bool {
        let (sender, answer) = std::sync::mpsc::channel();
        let input = Input::SetAccess(folder.to_owned(), access, sender);
        self.office.handle(input);
        answer.recv().unwrap()
    }
}

#[test]
fn closing_a_folder_only_stops_the_teams_there() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    sim.send(first);
    sim.send(second);
    let is_busy = |sim: &Sim| [first, second].map(|tab| sim.office.tab(tab).unwrap().is_busy());
    assert_eq!(is_busy(&sim), [true, true]);
    let folder = sim.dirs[1].0.clone();
    assert!(sim.set_access(&folder, Access::Unasked));
    assert_eq!(is_busy(&sim), [true, true]);
    assert!(sim.set_access(&folder, Access::Closed));
    assert_eq!(is_busy(&sim), [true, false]);
    let nowhere = folder.join("nowhere");
    assert!(!sim.set_access(&nowhere, Access::Normal), "not in the list");
    // The user has decided, so a new start changes nothing.
    sim.restart();
    let access = sim.office.trust.rule(&folder).access;
    assert_eq!(access, Access::Closed);
}

#[test]
fn a_folder_leaves_the_list_only_when_nobody_works_there() {
    let mut sim = sim();
    let folder = sim.dirs[1].0.clone();
    let forget = |sim: &mut Sim| {
        let (sender, answer) = std::sync::mpsc::channel();
        let input = Input::ForgetFolder(folder.clone(), sender);
        sim.office.handle(input);
        answer.recv().unwrap()
    };
    let second = sim.tabs[1];
    sim.send(second);
    assert!(!forget(&mut sim));
    assert_eq!(sim.office.trust.folders().len(), 2);
    sim.stop(second);
    assert!(forget(&mut sim));
    assert_eq!(sim.office.trust.folders().len(), 1);
    assert!(!sim.office.trust.trusts(&folder));
    assert!(folder.join(".git").exists(), "its files stay");
}

impl Sim {
    /// The bots of a team in the dock.
    fn docked(&mut self, team: TeamId) -> Vec<DockBot> {
        self.office.handle(Input::LoadDock);
        let view = self.office.update_dock().unwrap();
        let mut teams = view.teams.into_iter();
        teams.find(|known| known.id == team).unwrap().bots
    }
}

#[test]
fn the_dock_has_all_bots_of_the_profile() {
    let mut sim = sim();
    let view = sim.office.update_dock().unwrap();
    assert_eq!(view.team, sim.second);
    assert_eq!(view.teams.len(), 2);
    assert!(view.teams.iter().all(|team| team.bots.len() == 4));
    assert!(sim.office.update_dock().is_none(), "nothing is new");

    sim.send(sim.tabs[0]);
    let bots = sim.docked(FIRST);
    assert_eq!(
        (bots[0].page.mood, bots[1].page.mood),
        (Mood::Working, Mood::Free)
    );
    assert_eq!(bots[0].page.task, "hello");
    // Only one of them works at a time.
    assert_eq!(bots[1].obstacle, Some(DockObstacle::Busy));
    let others = sim.docked(sim.second);
    assert!(others.iter().all(|bot| bot.obstacle.is_none()));
}

#[test]
fn the_dock_shows_the_tab_where_a_bot_works() {
    let mut sim = sim();
    let [_, second] = sim.tabs;
    assert_eq!(sim.docked(sim.second)[0].tab_name, None);
    sim.office.handle(Input::AddTab(second));
    let empty = sim.update().tab;
    assert_eq!(sim.docked(sim.second)[0].tab, empty, "the open one");
    sim.send(second);
    let bots = sim.docked(sim.second);
    assert_eq!((bots[0].tab, bots[0].page.mood), (second, Mood::Working));
    assert_eq!(bots[0].tab_name.as_deref(), Some("hello"));
    // The others could work in the tab that the user has open, if there was not
    // somebody in the same folder.
    let tester = (bots[2].tab, bots[2].obstacle);
    assert_eq!(tester, (empty, Some(DockObstacle::Blocked)));
}

#[test]
fn the_dock_does_not_offer_a_folder_that_nobody_trusts() {
    let mut sim = sim();
    let folder = sim.dirs[0].0.clone();
    sim.office.trust.forget(&folder);
    let bots = sim.docked(FIRST);
    assert_eq!(bots[0].obstacle, Some(DockObstacle::Folder));
}

/// A message from the dock.
fn give(sim: &mut Sim, tab: TabId, room: Room, text: &str) -> Given {
    let (answer, given) = std::sync::mpsc::channel();
    let text = text.to_owned();
    sim.office.handle(Input::Give {
        tab,
        room,
        text,
        answer,
    });
    given.recv().unwrap()
}

#[test]
fn a_message_from_the_dock_goes_to_the_boss_or_to_the_bot_itself() {
    let mut sim = sim();
    let [first, _] = sim.tabs;
    let builder = sim.docked(FIRST)[1].id;
    for (room, index) in [(None, 0), (Some(builder), 1)] {
        assert_eq!(give(&mut sim, first, room, "Fix it"), Ok(()));
        let page = &sim.docked(FIRST)[index].page;
        assert_eq!(
            (page.mood, page.talk, page.task.as_str()),
            (Mood::Working, room, "Fix it")
        );
        sim.stop(first);
    }
}

#[test]
fn the_dock_gets_to_know_why_nobody_has_got_a_message() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    assert_eq!(give(&mut sim, TabId(999), None, "Hi"), Err(None));
    assert_eq!(give(&mut sim, first, Some(BotId(999)), "Hi"), Err(None));
    assert_eq!(give(&mut sim, first, None, " "), Err(None));

    sim.send(first);
    let busy = Err(Some(DockObstacle::Busy));
    assert_eq!(give(&mut sim, first, None, "Hi"), busy);
    sim.stop(first);

    sim.office.handle(Input::AddTab(second));
    let neighbor = sim.update().tab;
    sim.send(second);
    let blocked = Err(Some(DockObstacle::Blocked));
    assert_eq!(give(&mut sim, neighbor, None, "Hi"), blocked);

    let folder = sim.dirs[0].0.clone();
    sim.office.trust.forget(&folder);
    let untrusted = Err(Some(DockObstacle::Folder));
    assert_eq!(give(&mut sim, first, None, "Hi"), untrusted);
    let bots = sim.docked(FIRST);
    assert_eq!(bots[0].page.task, "hello", "nothing has begun");
}

#[test]
fn what_the_user_sees_in_the_panel_is_no_news_in_the_dock() {
    let mut sim = sim();
    let [first, second] = sim.tabs;
    let fail = |sim: &mut Sim, tab| {
        sim.send(tab);
        let run = 1;
        let error = crate::agent::engine::LaunchError::NotInstalled;
        let launched = ChatInput::Launched(run, Err(error));
        sim.office.handle(Input::Tab(tab, launched));
    };
    fail(&mut sim, first);
    fail(&mut sim, second);
    let notice = Some((crate::panel::view::Notice::NotInstalled, Engine::OpenCode));
    for team in [FIRST, sim.second] {
        let boss = &sim.docked(team)[0];
        assert_eq!((boss.page.mood, boss.page.notice), (Mood::Failed, notice));
    }
    // They have the second one in front of them.
    sim.seen.borrow_mut().is_watched = true;
    assert_eq!(sim.docked(sim.second)[0].page.mood, Mood::Free);
    assert_eq!(sim.docked(FIRST)[0].page.mood, Mood::Failed);
    sim.office.handle(Input::Seen(first));
    assert_eq!(sim.docked(FIRST)[0].page.mood, Mood::Free);
}
