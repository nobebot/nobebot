//! With real repositories, but bots that only do what the test says.

use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    rc::Rc,
    sync::mpsc::{self, Receiver},
};

use serde_json::{Value, json};

use super::*;
use crate::{
    agent::acp::{Agent, LIMIT, Message, problem},
    panel::{
        board::{Draft, repo::Size},
        chat::Scan,
        folder::{git, tests::TempDir},
        office::tests::{Fake, Seen, office},
    },
};

/// What a bot does with a task.
enum Play {
    Say(&'static str),
    /// The engine answers with an error, for example because of a limit.
    Fail(&'static str),
    /// The limit of the account is used up.
    Limit,
    /// It wants to run a command, and waits.
    Ask(&'static str),
    /// It goes on for ever.
    Think,
}

type Script = Box<dyn FnMut(&Path, &str) -> Play>;

struct Session {
    tab: TabId,
    run: u32,
    folder: PathBuf,
    messages: Receiver<Value>,
    options: HashMap<String, String>,
    prompt: u64,
}

struct Sim {
    office: Office<Fake>,
    seen: Rc<RefCell<Seen>>,
    root: TempDir,
    home: TempDir,
    tab: TabId,
    sessions: Vec<Session>,
    script: Script,
}

fn write(folder: &Path, path: &str, content: &str) {
    let file = folder.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn run(folder: &Path, args: &[&str]) -> String {
    let output = git(folder, args).unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A trusted repository without tests.
fn sim() -> Sim {
    let sim = without_git();
    let root = &sim.root.0;
    sim.root.git_init();
    run(root, &["config", "user.name", "Tester"]);
    run(root, &["config", "user.email", "tester@example.com"]);
    run(root, &["config", "core.autocrlf", "false"]);
    run(root, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    write(root, "a.txt", "one\ntwo\nthree\n");
    sim.commit();
    sim
}

fn without_git() -> Sim {
    let seen = Rc::<RefCell<Seen>>::default();
    let (root, home) = (TempDir::new(), TempDir::new());
    seen.borrow_mut().home = Some(home.0.join("copies"));
    seen.borrow_mut().is_watched = true;
    let mut office = office(&seen, Trust::of(&root.0));
    let tab = office.current;
    office.handle(Input::ChooseFolder(tab, root.0.clone()));
    Sim {
        office,
        seen,
        root,
        home,
        tab,
        sessions: Vec::new(),
        script: Box::new(|_, _| Play::Say("Done.")),
    }
}

impl Sim {
    fn commit(&self) {
        run(&self.root.0, &["add", "-A"]);
        run(&self.root.0, &["commit", "-q", "-m", "mine"]);
    }

    /// Adds tests that look for a file.
    fn with_tests(self) -> Self {
        write(&self.root.0, "Makefile", "test:\n\ttest -f b.txt\n");
        self.commit();
        self
    }

    fn play(&mut self, script: impl FnMut(&Path, &str) -> Play + 'static) {
        self.script = Box::new(script);
    }

    /// Every task leads to a file with the name of the card.
    fn play_well(&mut self) {
        self.play(|folder, task| {
            let title = task.lines().find(|line| line.ends_with(".txt")).unwrap();
            write(folder, title, "from the bot\n");
            Play::Say("Done.")
        });
    }

    /// The same, but the bot also changes what the tests are.
    fn play_with_the_tests(&mut self) {
        self.play(|folder, task| {
            let title = task.lines().find(|line| line.ends_with(".txt")).unwrap();
            write(folder, title, "from the bot\n");
            write(folder, "Makefile", "# Changed.\ntest:\n\ttest -f b.txt\n");
            Play::Say("Done.")
        });
    }

    /// The user does something on the board, and then everybody works until nobody has
    /// anything to do.
    fn act(&mut self, input: BoardInput) {
        self.office.handle(Input::Board(self.tab, input));
        self.settle();
    }

    fn add(&mut self, titles: &[&str]) {
        let drafts = titles.iter().map(|title| Draft {
            title: title.to_string(),
            ..Draft::default()
        });
        self.act(BoardInput::Add(drafts.collect()));
    }

    fn settle(&mut self) {
        loop {
            let jobs = std::mem::take(&mut self.seen.borrow_mut().jobs);
            let runs = std::mem::take(&mut self.seen.borrow_mut().runs);
            let scans = std::mem::take(&mut self.seen.borrow_mut().scans);
            let mut is_over = jobs.is_empty() && runs.is_empty() && scans.is_empty();
            for job in jobs {
                let (root, number) = (job.root.clone(), job.number);
                self.office.handle(Input::Worked(root, number, job.run()));
            }
            for (tab, scan, folder, before, known) in scans {
                let result = Scan::new(&folder, before.as_deref(), known.as_deref());
                let input = chat::Input::Scanned(scan, result);
                self.office.handle(Input::Tab(tab, input));
            }
            for (tab, run, folder) in runs {
                let (agent, messages) = Agent::without_process();
                self.sessions.push(Session {
                    tab,
                    run,
                    folder,
                    messages,
                    options: HashMap::from([("mode".into(), String::new())]),
                    prompt: 0,
                });
                let input = chat::Input::Launched(run, Ok(agent));
                self.office.handle(Input::Tab(tab, input));
            }
            for index in 0..self.sessions.len() {
                while let Ok(message) = self.sessions[index].messages.try_recv() {
                    is_over = false;
                    self.answer(index, &message);
                }
            }
            if is_over {
                return;
            }
        }
    }

    fn receive(&mut self, index: usize, message: Message) {
        let Session { tab, run, .. } = self.sessions[index];
        let input = chat::Input::Message(run, message);
        self.office.handle(Input::Tab(tab, input));
    }

    fn reply(&mut self, index: usize, id: u64, result: Value) {
        let result = Ok(result);
        self.receive(index, Message::Response { id, result });
    }

    /// Like an engine.
    fn answer(&mut self, index: usize, message: &Value) {
        let Some(id) = message["id"].as_u64() else {
            if message["method"] == "session/cancel" {
                let prompt = self.sessions[index].prompt;
                self.reply(index, prompt, json!({ "stopReason": "cancelled" }));
            }
            return;
        };
        let name = format!("s{}", self.sessions[index].run);
        match message["method"].as_str() {
            Some("initialize") => {
                let info = json!({ "name": "OpenCode", "version": "2.6.7" });
                let result = json!({ "protocolVersion": 1, "agentInfo": info });
                self.reply(index, id, result);
            }
            Some("session/new" | "session/load" | "session/resume") => {
                let options = self.options(index);
                let result = json!({ "sessionId": name, "configOptions": options });
                self.reply(index, id, result);
            }
            Some("session/set_config_option") => {
                let text = |name: &str| message["params"][name].as_str().unwrap().to_owned();
                let (option, value) = (text("configId"), text("value"));
                self.sessions[index].options.insert(option, value);
                let options = self.options(index);
                self.reply(index, id, json!({ "configOptions": options }));
            }
            Some("session/prompt") => {
                self.sessions[index].prompt = id;
                let session = message["params"]["sessionId"].clone();
                let text = message["params"]["prompt"][0]["text"].as_str().unwrap();
                let folder = self.sessions[index].folder.clone();
                match (self.script)(&folder, text) {
                    Play::Say(text) => {
                        let update = json!({
                            "sessionUpdate": "agent_message_chunk",
                            "messageId": "m",
                            "content": { "type": "text", "text": text },
                        });
                        let params = json!({ "sessionId": session, "update": update });
                        let method = "session/update".into();
                        self.receive(index, Message::Notification { method, params });
                        self.reply(index, id, json!({ "stopReason": "end_turn" }));
                    }
                    play @ (Play::Fail(_) | Play::Limit) => {
                        let (code, message) = match play {
                            Play::Fail(message) => (-32603, message),
                            _ => (LIMIT, "try again at 3:05 PM"),
                        };
                        let result = Err(problem(code, message));
                        self.receive(index, Message::Response { id, result });
                    }
                    Play::Ask(command) => {
                        let params = json!({
                            "sessionId": session,
                            "toolCall": {
                                "toolCallId": "c1",
                                "kind": "execute",
                                "title": "title",
                                "locations": [{ "path": folder }],
                                "rawInput": { "command": command },
                            },
                            "options": [
                                { "optionId": "once", "kind": "allow_once", "name": "Allow" },
                                { "optionId": "reject", "kind": "reject_once", "name": "No" },
                            ],
                        });
                        let method = "session/request_permission".into();
                        let id = json!(77);
                        self.receive(index, Message::Request { id, method, params });
                    }
                    Play::Think => {}
                }
            }
            _ => {}
        }
    }

    fn options(&self, index: usize) -> Value {
        let options = self.sessions[index].options.iter();
        let options = options.map(|(id, value)| json!({ "id": id, "currentValue": value }));
        options.collect()
    }

    fn view(&mut self) -> BoardView {
        self.office.board_view(self.tab).unwrap()
    }

    #[track_caller]
    fn card(&mut self, id: u32) -> CardView {
        let mut cards = self.view().cards.into_iter();
        cards.find(|card| card.id == CardId(id)).unwrap()
    }

    /// What the tab of a card says about its changes, after the user has opened it.
    #[track_caller]
    fn work(&mut self, id: u32) -> WorkView {
        let tab = self.card(id).tab.unwrap();
        self.office.handle(Input::Select(tab));
        self.settle();
        let view = self.office.update().unwrap();
        assert_eq!((view.tab, view.card), (tab, Some(CardId(id))));
        let work = view.work.unwrap();
        assert_eq!(work.size, self.card(id).size, "the same as on the board");
        work
    }

    /// The worktree of a card.
    fn place(&self, id: u32) -> PathBuf {
        let card = self.office.boards[0].card(CardId(id)).unwrap();
        card.work.as_ref().unwrap().place.clone()
    }

    fn main(&self) -> String {
        run(&self.root.0, &["rev-parse", "main"])
    }

    fn branches(&self) -> String {
        run(&self.root.0, &["branch", "--format=%(refname:short)"])
    }

    fn set_access(&mut self, access: Access) {
        let (sender, answer) = std::sync::mpsc::channel();
        let input = Input::SetAccess(self.root.0.clone(), access, sender);
        self.office.handle(input);
        assert!(answer.recv().unwrap());
        self.settle();
    }

    fn restart(&mut self) {
        self.office.save();
        let trust = Trust::new(self.office.trust.folders());
        self.sessions.clear();
        self.office = office(&self.seen, trust);
        self.office.handle(Input::Load);
        self.settle();
    }
}

const FIRST: CardId = CardId(1);

#[test]
fn a_card_goes_from_the_queue_to_the_branch_of_the_user() {
    let mut sim = sim();
    sim.play_well();
    write(&sim.root.0, "a.txt", "mine, not committed\n");
    sim.add(&["b.txt", "c.txt"]);
    let main = sim.main();
    assert_eq!(sim.card(1).column, Column::Queue);
    assert!(sim.sessions.is_empty(), "nobody works before Start");
    sim.act(BoardInput::Start);
    let card = sim.card(1);
    assert_eq!(card.column, Column::Review);
    assert_eq!(card.tests, Tests::Missing, "the project has none");
    let size = Size {
        files: 1,
        added: 1,
        removed: 0,
    };
    assert_eq!(card.size, size);
    assert_eq!(card.branch.as_deref(), Some("task/1-b-txt"));
    assert_eq!(sim.card(2).column, Column::Queue, "only one with Start");
    // The bot has worked somewhere else.
    assert!(sim.sessions[0].folder.starts_with(&sim.home.0));
    assert!(!sim.root.0.join("b.txt").exists());
    assert_eq!(sim.main(), main);
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.card(1);
    assert_eq!((card.column, card.stop), (Column::Done, None));
    assert_ne!(sim.main(), main);
    assert!(sim.root.0.join("b.txt").exists());
    let mine = fs::read_to_string(sim.root.0.join("a.txt")).unwrap();
    assert_eq!(mine, "mine, not committed\n");
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn done_needs_tests_that_have_passed() {
    let mut sim = sim().with_tests();
    sim.play_with_the_tests();
    sim.add(&["c.txt"]);
    let main = sim.main();
    sim.act(BoardInput::Start);
    let card = sim.card(1);
    // A bot has written what would run, so somebody should look at it.
    assert_eq!(card.tests, Tests::Waiting);
    assert_eq!(card.commands, ["make test"]);
    assert!(!card.acceptable);
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Review);
    sim.act(BoardInput::Test(FIRST));
    assert_eq!(sim.card(1).tests, Tests::Failed);
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Review);
    assert_eq!(sim.main(), main);
    // The user says what is missing.
    sim.play(|folder, task| {
        assert!(task.contains("sent it back") && task.ends_with("c.txt\n\nb is missing"));
        assert!(folder.join("c.txt").exists(), "goes on from there");
        write(folder, "b.txt", "b\n");
        Play::Say("Done.")
    });
    sim.act(BoardInput::Reject(FIRST, "b is missing".into()));
    let card = sim.card(1);
    assert_eq!(card.column, Column::Queue);
    assert!(sim.branches().contains("task/1-c-txt"), "the branch stays");
    sim.act(BoardInput::Start);
    sim.act(BoardInput::Test(FIRST));
    let card = sim.card(1);
    assert_eq!(card.tests, Tests::Passed);
    assert!(card.acceptable);
    assert_eq!(sim.main(), main, "still a decision of the user");
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Done);
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn tests_run_without_a_question_unless_a_bot_has_changed_them() {
    let mut sim = sim().with_tests();
    sim.play_well();
    sim.add(&["b.txt", "other.txt"]);
    sim.act(BoardInput::Start);
    assert_eq!(sim.card(1).tests, Tests::Passed);
    // Now the bot has written what would run.
    sim.play(|folder, _| {
        write(folder, "Makefile", "test:\n\ttouch ran\n");
        Play::Say("Done.")
    });
    sim.act(BoardInput::Start);
    assert_eq!(sim.card(2).tests, Tests::Waiting);
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn tests_do_not_disappear_with_their_files() {
    let mut sim = sim().with_tests();
    sim.play(|folder, _| {
        fs::remove_file(folder.join("Makefile")).unwrap();
        Play::Say("Done.")
    });
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    assert_eq!(sim.card(1).tests, Tests::Waiting);
    sim.act(BoardInput::Test(FIRST));
    assert_eq!(sim.card(1).tests, Tests::Failed);
}

#[test]
fn auto_takes_one_card_after_the_other() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt", "c.txt", "d.txt"]);
    assert!(!sim.view().auto, "only if the user wants it");
    sim.seen.borrow_mut().is_watched = false;
    sim.act(BoardInput::SetAuto(true));
    let view = sim.view();
    assert!(view.cards.iter().all(|card| card.column == Column::Review));
    assert!(view.auto);
    assert_eq!(view.news, [CardId(1), CardId(2), CardId(3)]);
    // A new card is next as well.
    sim.add(&["e.txt"]);
    assert_eq!(sim.card(4).column, Column::Review);
    sim.act(BoardInput::Dismiss);
    assert!(sim.view().news.is_empty());
    // Nothing of it went to the user.
    assert!(!sim.root.0.join("b.txt").exists());
}

#[test]
fn auto_stops_at_an_error_or_a_limit() {
    let mut sim = sim();
    sim.play(|_, _| Play::Fail("usage limit reached"));
    sim.add(&["b.txt", "c.txt"]);
    sim.act(BoardInput::SetAuto(true));
    let view = sim.view();
    assert!(!view.auto);
    assert_eq!(view.stopped_by, Some(FIRST));
    assert_eq!(view.cards[0].column, Column::Queue);
    let card = sim.card(1);
    assert_eq!(card.column, Column::Progress);
    let Some(Stop::Failed { detail, .. }) = card.stop else {
        panic!("{:?}", card.stop);
    };
    assert_eq!(detail.as_deref(), Some("usage limit reached"));
    // The user goes on later.
    sim.play_well();
    sim.act(BoardInput::Continue(FIRST));
    assert_eq!(sim.card(1).column, Column::Review);
    assert_eq!(sim.card(2).column, Column::Queue);
}

#[test]
fn a_used_up_limit_stops_the_board_after_one_try() {
    let mut sim = sim();
    let tries = Rc::new(RefCell::new(0));
    let count = tries.clone();
    sim.play(move |_, _| {
        *count.borrow_mut() += 1;
        Play::Limit
    });
    sim.add(&["b.txt", "c.txt"]);
    sim.act(BoardInput::SetAuto(true));
    assert!(!sim.view().auto);
    let stop = sim.card(1).stop;
    assert!(
        matches!(
            &stop,
            Some(Stop::Failed {
                notice: Notice::Limit,
                ..
            })
        ),
        "{stop:?}"
    );
    assert_eq!(sim.card(2).column, Column::Queue);
    assert_eq!(*tries.borrow(), 1);

    // The same while a conflict is solved.
    let mut sim = Sim::with_rivals(&["first", "second"]);
    let count = tries.clone();
    sim.play(move |_, _| {
        *count.borrow_mut() += 1;
        Play::Limit
    });
    sim.act(BoardInput::Accept(FIRST));
    let (column, stop) = sim.state(2);
    assert_eq!(column, Column::Progress);
    assert!(
        matches!(
            &stop,
            Some(Stop::Failed {
                notice: Notice::Limit,
                ..
            })
        ),
        "{stop:?}"
    );
    assert_eq!(*tries.borrow(), 2);
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn auto_stops_when_tests_fail() {
    let mut sim = sim().with_tests();
    sim.play_well();
    sim.add(&["c.txt", "d.txt"]);
    sim.act(BoardInput::SetAuto(true));
    assert_eq!(sim.card(1).tests, Tests::Failed);
    assert_eq!(sim.view().stopped_by, Some(FIRST));
    assert_eq!(sim.card(2).column, Column::Queue);
}

#[test]
fn auto_waits_for_the_consent_of_the_user() {
    let mut sim = sim();
    sim.seen.borrow_mut().is_watched = false;
    // The boss cannot run anything, so somebody else has to.
    let tester = sim.office.tabs[0].team().bots[2].id;
    let mut is_first = true;
    sim.play(move |_, _| {
        if std::mem::take(&mut is_first) {
            Play::Ask("rm -rf /")
        } else {
            Play::Say("Done.")
        }
    });
    let draft = |title: &str| Draft {
        title: title.into(),
        bot: Some(tester),
        ..Draft::default()
    };
    sim.act(BoardInput::Add(vec![draft("b.txt"), draft("c.txt")]));
    sim.act(BoardInput::SetAuto(true));
    let view = sim.view();
    assert!(view.auto);
    assert_eq!(view.waits_for, Some(FIRST));
    assert_eq!(view.news, [FIRST]);
    let card = sim.card(1);
    assert!(card.waiting && card.working);
    assert_eq!(card.worker.id, tester);
    assert_eq!(sim.card(2).column, Column::Queue);
    // Nothing of the board can answer for the user.
    sim.act(BoardInput::Continue(FIRST));
    sim.act(BoardInput::Accept(FIRST));
    assert!(sim.card(1).waiting);
    sim.act(BoardInput::Stop(FIRST));
    let card = sim.card(1);
    assert_eq!(card.stop, Some(Stop::Stopped));
    assert!(!sim.view().auto);
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn auto_waits_when_tests_need_the_user_or_a_bot_asks() {
    let mut sim = sim().with_tests();
    sim.play_with_the_tests();
    sim.add(&["b.txt", "c.txt"]);
    sim.act(BoardInput::SetAuto(true));
    assert_eq!(sim.view().waits_for, Some(FIRST));
    assert_eq!(sim.card(2).column, Column::Queue);
    sim.play(|_, _| Play::Say("Which color should it have?"));
    sim.act(BoardInput::Test(FIRST));
    let card = sim.card(2);
    assert_eq!(
        (card.column, card.stop),
        (Column::Progress, Some(Stop::Question))
    );
    // The user answers in the conversation.
    sim.play_well();
    let input = chat::Input::Send(None, "c.txt".into());
    sim.office.handle(Input::Tab(card.tab.unwrap(), input));
    sim.settle();
    let card = sim.card(2);
    assert_eq!((card.column, card.stop), (Column::Review, None));
}

const SECOND: CardId = CardId(2);

/// Every card changes the same line, and a conflict is solved with the lines of both.
fn play_on_one_line(folder: &Path, task: &str) -> Play {
    let text = fs::read_to_string(folder.join("a.txt")).unwrap();
    if text.contains("<<<<<<<") {
        assert!(task.contains("still works") || task.contains("Put them together"));
        write(folder, "a.txt", &together(&text));
    } else {
        let title = task.lines().last().unwrap();
        write(folder, "a.txt", &format!("one\n{title}\nthree\n"));
    }
    Play::Say("Done.")
}

/// Both versions, without what both have started from.
fn together(text: &str) -> String {
    let mut is_old = false;
    let lines = text.lines().filter(|line| {
        is_old = line.starts_with("|||||||") || is_old && !line.starts_with("=======");
        let is_marker = ["<<<<<<<", "=======", ">>>>>>>"]
            .iter()
            .any(|marker| line.starts_with(marker));
        !is_old && !is_marker
    });
    lines.map(|line| format!("{line}\n")).collect()
}

/// As if the bot had not seen any conflict.
fn is_about_conflict(task: &str) -> bool {
    task.contains("Put them together")
}

fn conflict(files: &[&str]) -> Option<Stop> {
    let files = files.iter().map(|file| file.to_string()).collect();
    Some(Stop::Conflict { files })
}

fn unsolved(files: &[&str]) -> Option<Stop> {
    let files = files.iter().map(|file| file.to_string()).collect();
    Some(Stop::Unsolved { files })
}

impl Sim {
    fn mine(&self) -> String {
        fs::read_to_string(self.root.0.join("a.txt")).unwrap()
    }

    /// Cards in review that have all changed the same line.
    fn with_rivals(titles: &[&str]) -> Self {
        let mut sim = sim();
        sim.play(play_on_one_line);
        sim.add(titles);
        for _ in titles {
            sim.act(BoardInput::Start);
        }
        for card in sim.view().cards {
            assert_eq!((card.column, card.stop), (Column::Review, None));
        }
        sim
    }

    fn state(&mut self, id: u32) -> (Column, Option<Stop>) {
        let card = self.card(id);
        (card.column, card.stop)
    }
}

#[test]
fn the_next_card_with_the_same_file_is_solved_when_one_is_accepted() {
    let mut sim = Sim::with_rivals(&["first", "second"]);
    write(&sim.root.0, "mine.txt", "not committed\n");
    sim.seen.borrow_mut().is_watched = false;
    let runs = sim.sessions.len();
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.state(1), (Column::Done, None));
    let main = sim.main();
    // Without a click, and without anything new for the user.
    assert!(sim.sessions.len() > runs, "the bot has worked on it");
    assert_eq!(sim.state(2), (Column::Review, None));
    assert_eq!(sim.main(), main);
    assert_eq!(sim.mine(), "one\nfirst\nthree\n");
    assert_eq!(sim.view().news, [SECOND], "the user has to look again");
    let card = sim.card(2);
    assert!(card.acceptable && !card.solving && !card.behind);
    assert_eq!(card.size, sum(1, 1, 0), "only what the card has added");
    sim.act(BoardInput::Accept(SECOND));
    assert_eq!(sim.state(2), (Column::Done, None));
    assert_eq!(sim.mine(), "one\nsecond\nfirst\nthree\n");
    let own = fs::read_to_string(sim.root.0.join("mine.txt")).unwrap();
    assert_eq!(own, "not committed\n");
    let state = run(&sim.root.0, &["status", "--porcelain"]);
    assert_eq!(state, "?? mine.txt");
}

#[test]
fn cards_are_solved_one_after_the_other() {
    let mut sim = Sim::with_rivals(&["first", "second", "third"]);
    sim.play(|_, _| Play::Think);
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.card(2);
    assert_eq!(card.column, Column::Progress);
    assert!(card.solving && card.working);
    let card = sim.card(3);
    assert_eq!((card.column, card.doing), (Column::Review, None));
    assert!(card.behind && !card.working);
    // The next one begins as soon as nobody is busy with this one.
    sim.play(play_on_one_line);
    sim.act(BoardInput::Stop(SECOND));
    assert_eq!(sim.state(2), (Column::Progress, Some(Stop::Stopped)));
    assert_eq!(sim.state(3), (Column::Review, None));
    sim.act(BoardInput::Accept(CardId(3)));
    assert_eq!(sim.mine(), "one\nthird\nfirst\nthree\n");
    // This one has a conflict with something newer now.
    sim.act(BoardInput::Continue(SECOND));
    assert_eq!(sim.state(2), (Column::Review, None));
    sim.act(BoardInput::Accept(SECOND));
    assert_eq!(sim.mine(), "one\nsecond\nthird\nfirst\nthree\n");
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn cards_without_a_conflict_only_get_new_tests() {
    let mut sim = sim().with_tests();
    sim.play_well();
    sim.add(&["b.txt", "c.txt"]);
    sim.act(BoardInput::Start);
    sim.act(BoardInput::Start);
    assert_eq!(sim.card(2).tests, Tests::Failed, "b is missing");
    let runs = sim.sessions.len();
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.card(2);
    assert_eq!((card.column, card.tests), (Column::Review, Tests::Passed));
    assert_eq!(card.stop, Some(Stop::Updated));
    assert_eq!(sim.sessions.len(), runs, "no bot has to do anything");
    let main = sim.main();
    sim.act(BoardInput::Accept(SECOND));
    assert_eq!(sim.card(2).column, Column::Done, "not tested once more");
    assert_ne!(sim.main(), main);
}

#[test]
fn a_card_fits_to_the_branch_of_the_user_before_the_review() {
    let mut sim = sim();
    sim.play(|_, _| Play::Think);
    sim.add(&["bot"]);
    sim.act(BoardInput::Start);
    write(&sim.root.0, "a.txt", "one\nuser\nthree\n");
    sim.commit();
    let main = sim.main();
    write(&sim.place(1), "a.txt", "one\nbot\nthree\n");
    let mut tasks = 0;
    sim.play(move |folder, task| {
        tasks += 1;
        assert_eq!(is_about_conflict(task), tasks == 2, "{task}");
        if tasks == 1 {
            return Play::Say("Done.");
        }
        assert!(task.contains("in these files: a.txt.") && task.contains("on main: \"mine\""));
        play_on_one_line(folder, task)
    });
    sim.act(BoardInput::Stop(FIRST));
    sim.act(BoardInput::Continue(FIRST));
    assert_eq!(sim.state(1), (Column::Review, None));
    assert_eq!(sim.main(), main);
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.state(1), (Column::Done, None));
    assert_eq!(sim.mine(), "one\nbot\nuser\nthree\n");
}

#[test]
fn a_conflict_after_accept_comes_back_to_the_review() {
    let mut sim = Sim::with_rivals(&["bot"]);
    write(&sim.root.0, "a.txt", "one\nuser\nthree\n");
    sim.commit();
    let main = sim.main();
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.state(1), (Column::Review, None), "not done yet");
    assert_eq!(sim.main(), main);
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.state(1), (Column::Done, None));
    assert_eq!(sim.mine(), "one\nbot\nuser\nthree\n");
}

#[test]
fn a_known_conflict_has_a_button() {
    for is_rejected in [false, true] {
        let mut sim = Sim::with_rivals(&["bot"]);
        write(&sim.root.0, "a.txt", "one\nuser\nthree\n");
        sim.commit();
        let runs = sim.sessions.len();
        sim.act(BoardInput::Look);
        assert_eq!(sim.state(1), (Column::Review, conflict(&["a.txt"])));
        assert_eq!(sim.sessions.len(), runs, "looking is not solving");
        // It is still there the next time, and no bot begins by itself.
        sim.restart();
        sim.tab = sim.office.current;
        assert_eq!(sim.state(1), (Column::Review, conflict(&["a.txt"])));
        assert!(sim.sessions.is_empty());
        sim.play(|folder, task| {
            assert!(is_about_conflict(task), "{task}");
            assert_eq!(task.contains("sent it back"), task.ends_with("shorter"));
            play_on_one_line(folder, task)
        });
        if is_rejected {
            sim.act(BoardInput::Reject(FIRST, "shorter".into()));
            assert_eq!(sim.card(1).column, Column::Queue);
            sim.act(BoardInput::Start);
        } else {
            sim.act(BoardInput::Solve(FIRST));
        }
        assert_eq!(sim.state(1), (Column::Review, None));
        sim.act(BoardInput::Accept(FIRST));
        assert_eq!(sim.mine(), "one\nbot\nuser\nthree\n");
    }
}

#[test]
fn a_conflict_that_is_gone_is_not_shown_any_more() {
    let mut sim = Sim::with_rivals(&["bot"]);
    write(&sim.root.0, "a.txt", "one\nuser\nthree\n");
    sim.commit();
    sim.act(BoardInput::Look);
    assert_eq!(sim.card(1).stop, conflict(&["a.txt"]));
    run(&sim.root.0, &["reset", "-q", "--hard", "HEAD~1"]);
    sim.act(BoardInput::Look);
    assert_eq!(sim.card(1).stop, None);
}

#[test]
fn a_bot_tries_twice_and_then_the_user_decides() {
    let mut sim = Sim::with_rivals(&["first", "second"]);
    let tries = Rc::new(RefCell::new(0));
    let count = tries.clone();
    sim.play(move |_, task| {
        *count.borrow_mut() += 1;
        assert!(is_about_conflict(task));
        assert_eq!(task.contains("tried this already"), *count.borrow() == 2);
        Play::Say("Done.")
    });
    sim.act(BoardInput::Accept(FIRST));
    let main = sim.main();
    assert_eq!(*tries.borrow(), 2);
    assert_eq!(sim.state(2), (Column::Progress, unsolved(&["a.txt"])));
    // Nothing goes on by itself, also after a restart, and nothing of it can be accepted.
    sim.act(BoardInput::Look);
    sim.act(BoardInput::Accept(SECOND));
    sim.restart();
    sim.tab = sim.office.current;
    assert_eq!(*tries.borrow(), 2);
    assert_eq!(sim.state(2), (Column::Progress, unsolved(&["a.txt"])));
    // Once more, with two new tries.
    *tries.borrow_mut() = 0;
    sim.act(BoardInput::Solve(SECOND));
    assert_eq!(*tries.borrow(), 2);
    assert_eq!(sim.state(2), (Column::Progress, unsolved(&["a.txt"])));
    assert_eq!(sim.main(), main);
    sim.play(play_on_one_line);
    sim.act(BoardInput::Solve(SECOND));
    assert_eq!(sim.state(2), (Column::Review, None));
    sim.act(BoardInput::Accept(SECOND));
    assert_eq!(sim.mine(), "one\nsecond\nfirst\nthree\n");
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn a_conflict_is_only_solved_when_the_tests_pass() {
    let mut sim = sim();
    let tests = "test:\n\t@! grep -q lost a.txt || (echo something is lost; false)\n";
    write(&sim.root.0, "Makefile", tests);
    sim.commit();
    sim.play(play_on_one_line);
    sim.add(&["first", "second"]);
    sim.act(BoardInput::Start);
    sim.act(BoardInput::Start);
    assert_eq!(sim.card(2).tests, Tests::Passed);
    let tasks = Rc::new(RefCell::new(Vec::new()));
    let seen = tasks.clone();
    sim.play(move |folder, task| {
        seen.borrow_mut().push(task.to_owned());
        write(folder, "a.txt", "one\nlost\nthree\n");
        Play::Say("Done.")
    });
    sim.act(BoardInput::Accept(FIRST));
    let main = sim.main();
    assert_eq!(sim.state(2), (Column::Review, unsolved(&[])));
    assert_eq!(sim.card(2).tests, Tests::Failed);
    assert!(!sim.card(2).acceptable);
    {
        let tasks = tasks.borrow();
        assert_eq!(tasks.len(), 2);
        assert!(is_about_conflict(&tasks[0]) && tasks[0].contains("if you may: make test."));
        assert!(!is_about_conflict(&tasks[1]) && tasks[1].contains("something is lost"));
    }
    // After a restart, nobody knows whether a bot has changed the tests, so the user has to
    // say that they may run.
    sim.restart();
    sim.tab = sim.office.current;
    sim.play(|folder, task| {
        assert!(task.contains("something is lost"));
        write(folder, "a.txt", "one\nsecond\nfirst\nthree\n");
        Play::Say("Done.")
    });
    sim.act(BoardInput::Solve(SECOND));
    assert_eq!(sim.state(2), (Column::Review, None));
    assert_eq!(sim.card(2).tests, Tests::Waiting);
    sim.act(BoardInput::Test(SECOND));
    assert_eq!(sim.state(2), (Column::Review, None));
    assert_eq!(sim.card(2).tests, Tests::Passed);
    assert_eq!(sim.main(), main);
    sim.act(BoardInput::Accept(SECOND));
    assert_eq!(sim.mine(), "one\nsecond\nfirst\nthree\n");
}

#[test]
fn solving_goes_on_after_a_restart() {
    let mut sim = Sim::with_rivals(&["first", "second", "third"]);
    sim.play(|folder, _| {
        // Only a part of it.
        write(folder, "notes.txt", "half\n");
        Play::Think
    });
    sim.act(BoardInput::Accept(FIRST));
    let main = sim.main();
    let place = sim.place(2);
    let before = fs::read_to_string(place.join("a.txt")).unwrap();
    assert!(before.contains("<<<<<<<") && sim.card(2).solving);
    sim.restart();
    sim.tab = sim.office.current;
    sim.act(BoardInput::Look);
    assert!(sim.sessions.is_empty(), "nobody begins without the user");
    assert_eq!(sim.state(2), (Column::Progress, Some(Stop::Stopped)));
    let now = fs::read_to_string(place.join("a.txt")).unwrap();
    assert_eq!(now, before);
    // Nobody has looked at this one yet, so the user sees it.
    assert_eq!(sim.state(3), (Column::Review, conflict(&["a.txt"])));
    sim.play(|folder, task| {
        assert!(is_about_conflict(task) && task.contains("You were interrupted"));
        assert!(!task.contains("tried this already"), "that was no try");
        play_on_one_line(folder, task)
    });
    sim.act(BoardInput::Continue(SECOND));
    assert_eq!(sim.state(2), (Column::Review, None));
    assert_eq!(sim.main(), main);
    sim.play(play_on_one_line);
    sim.act(BoardInput::Accept(SECOND));
    assert_eq!(sim.mine(), "one\nsecond\nfirst\nthree\n");
    let notes = fs::read_to_string(sim.root.0.join("notes.txt")).unwrap();
    assert_eq!(notes, "half\n");
    assert_eq!(sim.state(3), (Column::Review, None));
}

#[test]
fn a_merge_that_the_app_has_not_finished_is_no_dead_end() {
    let mut sim = Sim::with_rivals(&["bot"]);
    write(&sim.root.0, "a.txt", "one\nuser\nthree\n");
    sim.commit();
    // The app was closed before it could write down what it has begun.
    let work = sim.office.boards[0].card(FIRST).unwrap().work.clone();
    let caught = repo::finish(&work.unwrap(), "bot", &[]).unwrap();
    assert!(matches!(caught, Caught::Conflict(_)));
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.state(1), (Column::Review, None));
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.mine(), "one\nbot\nuser\nthree\n");
}

#[test]
fn a_limit_or_a_question_is_no_try() {
    let mut sim = Sim::with_rivals(&["first", "second"]);
    sim.play(|_, _| Play::Fail("usage limit reached"));
    sim.act(BoardInput::Accept(FIRST));
    for _ in 0..3 {
        let (column, stop) = sim.state(2);
        assert_eq!(column, Column::Progress);
        assert!(matches!(stop, Some(Stop::Failed { .. })), "{stop:?}");
        sim.act(BoardInput::Continue(SECOND));
    }
    sim.play(|_, _| Play::Say("Which of them comes first?"));
    sim.act(BoardInput::Continue(SECOND));
    assert_eq!(sim.state(2), (Column::Progress, Some(Stop::Question)));
    // The user answers in the conversation.
    sim.play(|folder, _| {
        let text = fs::read_to_string(folder.join("a.txt")).unwrap();
        write(folder, "a.txt", &together(&text));
        Play::Say("Done.")
    });
    let input = chat::Input::Send(None, "second".into());
    let tab = sim.card(2).tab.unwrap();
    sim.office.handle(Input::Tab(tab, input));
    sim.settle();
    assert_eq!(sim.state(2), (Column::Review, None));
}

#[test]
fn nobody_solves_anything_in_a_closed_folder() {
    let mut sim = Sim::with_rivals(&["first", "second", "third"]);
    sim.play(|_, _| Play::Think);
    sim.act(BoardInput::Accept(FIRST));
    assert!(sim.card(2).working && sim.card(3).behind);
    let runs = sim.sessions.len();
    let before = run(&sim.place(3), &["rev-parse", "HEAD"]);
    sim.play(play_on_one_line);
    for access in [Access::ReadOnly, Access::Closed] {
        sim.set_access(access);
        assert!(!sim.card(2).working);
        sim.act(BoardInput::Solve(SECOND));
        sim.act(BoardInput::Continue(SECOND));
        assert_eq!(sim.sessions.len(), runs, "{access:?}");
        assert_eq!(sim.state(3), (Column::Review, None));
        assert_eq!(run(&sim.place(3), &["rev-parse", "HEAD"]), before);
    }
    sim.set_access(Access::Normal);
    assert_eq!(sim.state(3), (Column::Review, None));
    assert!(!sim.card(3).behind);
    assert_ne!(run(&sim.place(3), &["rev-parse", "HEAD"]), before);
    sim.act(BoardInput::Continue(SECOND));
    assert_eq!(sim.state(2), (Column::Review, None));
}

#[test]
fn a_command_while_solving_still_needs_the_user() {
    let mut sim = Sim::with_rivals(&["first"]);
    // The boss cannot run anything, so somebody else has to.
    let draft = Draft {
        title: "second".into(),
        bot: Some(sim.office.tabs[0].team().bots[2].id),
        ..Draft::default()
    };
    sim.act(BoardInput::Add(vec![draft]));
    sim.act(BoardInput::Start);
    sim.play(|_, _| Play::Ask("rm -rf /"));
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.card(2);
    assert!(card.solving && card.waiting && card.working);
}

#[test]
fn auto_waits_for_the_user_when_cards_change_the_same_files() {
    let mut sim = sim();
    sim.play(|folder, task| {
        if task.ends_with("third") {
            write(folder, "c.txt", "third\n");
            return Play::Say("Done.");
        }
        play_on_one_line(folder, task)
    });
    let draft = |title: &str, files: &[&str]| Draft {
        title: title.into(),
        files: files.iter().map(|file| file.to_string()).collect(),
        ..Draft::default()
    };
    let drafts = vec![
        draft("first", &["a.txt"]),
        draft("second", &["a.txt"]),
        draft("third", &["c.txt"]),
    ];
    sim.act(BoardInput::Add(drafts));
    assert_eq!(sim.card(2).after, Some(FIRST));
    sim.act(BoardInput::SetAuto(true));
    assert_eq!(sim.card(1).column, Column::Review);
    assert_eq!(sim.card(2).column, Column::Queue);
    let view = sim.view();
    assert!(view.auto);
    // What it has really changed counts as well.
    sim.act(BoardInput::Add(vec![draft("fourth", &["a.txt"])]));
    assert_eq!(sim.card(4).after, Some(SECOND), "that one is before it");
    assert_eq!(sim.view().waits_for, Some(FIRST));
    sim.act(BoardInput::Accept(FIRST));
    // It begins with the work of the first one, so there is no conflict.
    assert_eq!(sim.state(2), (Column::Review, None));
    let text = fs::read_to_string(sim.place(2).join("a.txt")).unwrap();
    assert_eq!(text, "one\nsecond\nthree\n");
    assert_eq!(sim.card(4).after, Some(SECOND));
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn work_on_a_newer_branch_is_tested_again() {
    let mut sim = sim().with_tests();
    sim.play_well();
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    write(&sim.root.0, "mine.txt", "mine\n");
    sim.commit();
    let main = sim.main();
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.card(1);
    assert_eq!((card.column, card.tests), (Column::Review, Tests::Passed));
    assert_eq!(card.stop, Some(Stop::Updated));
    assert_eq!(card.size.files, 1, "without what the user has done");
    assert_eq!(sim.main(), main);
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Done);
}

#[test]
fn nothing_moves_while_somebody_works_in_the_folder_of_the_user() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    sim.play(|_, _| Play::Think);
    let input = chat::Input::Send(None, "hello".into());
    sim.office.handle(Input::Tab(sim.tab, input));
    sim.settle();
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.card(1);
    assert_eq!((card.column, card.stop), (Column::Review, Some(Stop::Busy)));
    assert!(!sim.root.0.join("b.txt").exists());
}

#[test]
fn without_git_nothing_starts_before_the_user_agrees() {
    let mut sim = without_git();
    write(&sim.root.0, "a.txt", "a");
    sim.play_well();
    sim.add(&["b.txt", "c.txt"]);
    for input in [BoardInput::Start, BoardInput::SetAuto(true)] {
        sim.act(input);
        let view = sim.view();
        assert_eq!(view.problem.unwrap().0, Problem::NoGit);
        assert!(!view.auto);
        assert_eq!(view.cards[0].id, FIRST, "it is still the first one");
        assert!(view.cards.iter().all(|card| card.column == Column::Queue));
    }
    assert!(sim.sessions.is_empty());
    assert!(!sim.root.0.join(".git").exists());
}

#[test]
fn a_card_has_its_own_bot_and_model() {
    let mut sim = sim();
    let (boss, builder) = {
        let bots = &sim.office.tabs[0].team().bots;
        (bots[0].clone(), bots[1].clone())
    };
    let player = Player {
        model: Some("test/fast".into()),
        ..Player::default()
    };
    let draft = Draft {
        title: "b.txt".into(),
        bot: Some(builder.id),
        player: Some(player),
        ..Draft::default()
    };
    sim.play_well();
    sim.act(BoardInput::Add(vec![draft]));
    sim.act(BoardInput::Start);
    let card = sim.card(1);
    assert_eq!(card.worker.model.as_deref(), Some("test/fast"));
    let options = &sim.sessions[0].options;
    assert_eq!(options["model"], "test/fast");
    assert_eq!(options["mode"], builder.agent());
    // Everywhere else, the bot stays as it is, also in the settings.
    let team = sim.seen.borrow().values.teams[0].clone();
    assert_eq!(team.bots[1], builder);
    assert_eq!(team.bots[0], boss);
    let update = sim.office.update().unwrap();
    assert_eq!(update.update.status.bots[1], builder);
    // And when the user changes something about it, both are right.
    let changed = Bot {
        name: "Ola".into(),
        ..builder
    };
    let team = team.id;
    sim.office.handle(Input::ChangeBot(team, changed.clone()));
    assert_eq!(sim.seen.borrow().values.teams[0].bots[1], changed);
    let worker = sim.card(1).worker;
    assert_eq!(
        (worker.name(), worker.model.as_deref()),
        ("Ola", Some("test/fast"))
    );
    let chat = sim.office.tab(card.tab.unwrap()).unwrap();
    assert_eq!(chat.own_team().bots[1], changed);
}

#[test]
#[cfg_attr(windows, ignore = "needs make")]
fn without_questions_the_tests_run_whatever_they_are() {
    let mut sim = sim().with_tests();
    sim.play(|folder, _| {
        write(folder, "Makefile", "test:\n\ttouch ran\n");
        Play::Say("Done.")
    });
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    assert_eq!(sim.card(1).tests, Tests::Waiting, "a bot has written them");
    sim.set_access(Access::Unasked);
    assert_eq!(sim.card(1).tests, Tests::Passed);
}

#[test]
fn a_closed_folder_stops_the_board() {
    for access in [Access::ReadOnly, Access::Closed] {
        let mut sim = sim();
        sim.office.trust.never_ask(true);
        sim.play_well();
        sim.add(&["b.txt", "c.txt", "d.txt"]);
        sim.act(BoardInput::Start);
        assert_eq!(sim.card(1).column, Column::Review);
        sim.play(|_, _| Play::Think);
        sim.act(BoardInput::SetAuto(true));
        assert_eq!(sim.card(2).column, Column::Progress);
        let main = sim.main();
        sim.set_access(access);
        let view = sim.view();
        assert!(!view.auto, "{access:?}");
        assert!(!sim.card(2).working && sim.card(2).stop.is_some());
        let tab = sim.card(2).tab.unwrap();
        assert!(!sim.office.tab(tab).unwrap().is_busy());
        // Nothing starts, and nothing gets into the folder.
        sim.play_well();
        sim.act(BoardInput::Start);
        sim.act(BoardInput::SetAuto(true));
        sim.act(BoardInput::Continue(CardId(2)));
        sim.act(BoardInput::Accept(FIRST));
        assert!(!sim.view().auto);
        assert_eq!(sim.card(1).column, Column::Review);
        assert_eq!(sim.card(3).column, Column::Queue);
        assert!(!sim.office.tab(tab).unwrap().is_busy());
        assert_eq!(sim.main(), main);
        // Then everything is as it was.
        sim.set_access(Access::Normal);
        sim.act(BoardInput::Accept(FIRST));
        assert_eq!(sim.card(1).column, Column::Done);
    }
}

#[test]
fn removing_a_card_keeps_its_branch_unless_the_user_says_so() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt", "c.txt", "d.txt"]);
    sim.act(BoardInput::Start);
    sim.act(BoardInput::Start);
    let tab = sim.card(1).tab.unwrap();
    // The user looks at it.
    sim.office.handle(Input::Select(tab));
    sim.act(BoardInput::Remove {
        card: FIRST,
        with_branch: false,
    });
    assert!(sim.branches().contains("task/1-b-txt"));
    assert_eq!(sim.office.current, sim.tab);
    sim.act(BoardInput::Remove {
        card: CardId(2),
        with_branch: true,
    });
    assert!(!sim.branches().contains("task/2-c-txt"));
    sim.act(BoardInput::Remove {
        card: CardId(3),
        with_branch: true,
    });
    assert!(sim.view().cards.is_empty());
    assert!(sim.branches().contains("main"));
    assert_eq!(sim.office.tabs.len(), 1);
    let places = fs::read_dir(sim.home.0.join("copies")).unwrap();
    assert_eq!(places.count(), 0);
}

#[test]
fn everything_is_there_after_a_restart() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt", "c.txt", "d.txt"]);
    sim.act(BoardInput::Start);
    sim.play(|_, _| Play::Think);
    sim.act(BoardInput::SetAuto(true));
    assert!(sim.card(2).working);
    // The conversations of the cards belong to the board, whatever the user wants to
    // see of the others.
    sim.seen.borrow_mut().values.restore_tabs = false;
    sim.restart();
    sim.tab = sim.office.current;
    let view = sim.view();
    assert!(!view.auto, "nobody works before the user is there");
    assert_eq!(view.cards.len(), 3);
    assert_eq!(sim.card(2).stop, Some(Stop::Stopped));
    assert_eq!(sim.card(3).column, Column::Queue);
    sim.play_well();
    sim.act(BoardInput::Continue(CardId(2)));
    assert_eq!(sim.card(2).column, Column::Review);
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Done);
}

#[test]
fn cards_do_not_get_in_the_way_of_the_tabs() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    let tab = sim.card(1).tab.unwrap();
    sim.office.handle(Input::Select(tab));
    // The board of a card is the one that it is on.
    assert_eq!(sim.office.board_view(tab), sim.office.board_view(sim.tab));
    sim.office.handle(Input::RemoveTab(tab));
    assert!(sim.office.tab(tab).is_some(), "it goes with its card");
    // The last own tab of the team is replaced, although there is one of a card.
    sim.office.handle(Input::RemoveTab(sim.tab));
    let own: Vec<_> = sim.office.own_tabs_of(TeamId(1)).collect();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].folder(), Some(&*sim.root.0));
    // A new conversation is about the folder of the user.
    sim.office.handle(Input::AddTab(tab));
    let new = sim.office.current;
    assert_eq!(sim.office.tab(new).unwrap().folder(), Some(&*sim.root.0));
    // And so is another folder.
    let other = TempDir::new();
    sim.office.handle(Input::ChooseFolder(tab, other.0.clone()));
    let work = sim.office.tab(tab).unwrap().folder().unwrap();
    assert!(work.starts_with(&sim.home.0));
    // The conversations go, but the work stays.
    sim.office.handle(Input::Select(tab));
    let (sender, answer) = mpsc::channel();
    sim.office.handle(Input::ClearHistory(sender));
    assert!(answer.recv().unwrap());
    sim.tab = sim.office.current;
    let card = sim.card(1);
    assert_eq!((card.column, card.tab), (Column::Review, None));
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Done);
}

#[test]
fn whoever_does_not_trust_the_folder_has_no_working_cards() {
    let mut sim = sim();
    sim.add(&["b.txt", "c.txt"]);
    let (sender, answer) = mpsc::channel();
    let root = sim.root.0.clone();
    sim.office.handle(Input::ForgetFolder(root, sender));
    assert!(answer.recv().unwrap());
    sim.act(BoardInput::Start);
    assert!(sim.sessions.is_empty());
    let notice = Notice::NotTrusted;
    let stop = sim.card(1).stop;
    assert!(
        matches!(&stop, Some(Stop::Failed { notice: it, .. }) if *it == notice),
        "{stop:?}"
    );
}

fn names(work: &WorkView) -> Vec<&str> {
    let files = work.files.iter();
    files.map(|file| file.change.path.as_str()).collect()
}

fn sum(files: usize, added: usize, removed: usize) -> Size {
    Size {
        files,
        added,
        removed,
    }
}

#[test]
fn a_card_in_progress_shows_all_of_its_changes() {
    let mut sim = sim();
    sim.play(|folder, _| {
        write(folder, "b.txt", "committed\n");
        run(folder, &["add", "-A"]);
        run(folder, &["commit", "-q", "-m", "by the bot"]);
        write(folder, "c.txt", "not\ncommitted\n");
        Play::Think
    });
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    let work = sim.work(1);
    assert_eq!(sim.card(1).column, Column::Progress);
    assert_eq!(work.state, WorkState::Known);
    assert_eq!(names(&work), ["b.txt", "c.txt"]);
    assert_eq!(work.size, sum(2, 3, 0));
    assert_eq!(work.files[0].own.as_deref(), Some("b.txt"));
}

#[test]
fn a_card_in_review_shows_its_changes_after_a_restart() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    let before = sim.work(1);
    assert_eq!(names(&before), ["b.txt"]);
    assert_eq!(before.size, sum(1, 1, 0));
    sim.restart();
    let after = sim.work(1);
    assert_eq!(sim.card(1).column, Column::Review);
    assert_eq!(
        (after.state, names(&after)),
        (WorkState::Known, vec!["b.txt"])
    );
    assert_eq!(after.size, before.size);
    // Somebody goes on in the worktree, and the board knows it as well.
    let place = sim.place(1);
    write(&place, "d.txt", "by hand\n");
    sim.act(BoardInput::Look);
    assert_eq!(sim.card(1).size, sum(2, 2, 0));
    assert_eq!(names(&sim.work(1)), ["b.txt", "d.txt"]);
}

#[test]
fn a_done_card_keeps_its_conversation_and_changes_but_nobody_starts_there() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    let tab = sim.card(1).tab.unwrap();
    let place = sim.place(1);
    write(&sim.root.0, "mine.txt", "mine\n");
    sim.commit();
    sim.act(BoardInput::Accept(FIRST));
    assert_eq!(sim.card(1).column, Column::Done);
    assert!(!place.exists());
    let first_run = sim.sessions.len();
    for is_restarted in [false, true] {
        if is_restarted {
            // As older versions of the app have left it.
            sim.office.save();
            for saved in &mut sim.seen.borrow_mut().tabs {
                if saved.id == tab {
                    saved.folder = Some(place.clone());
                }
            }
            let trust = Trust::new(sim.office.trust.folders());
            sim.office = office(&sim.seen, trust);
            sim.settle();
        }
        let work = sim.work(1);
        assert_eq!(
            (work.state, names(&work)),
            (WorkState::Known, vec!["b.txt"])
        );
        assert_eq!(work.size, sum(1, 1, 0));
        assert_eq!(work.files[0].own, None, "there is no such file any more");
        sim.office.handle(Input::Load);
        let update = sim.office.update().unwrap().update;
        assert!(update.status.folder.is_none());
        assert!(!update.items.is_empty(), "the conversation is there");
        let count = update.items.len();
        // Whatever the user tries, nobody starts.
        let tries = [
            chat::Input::Send(None, "one more thing".into()),
            chat::Input::Compact(None),
            chat::Input::RefreshFolder,
        ];
        for input in tries {
            sim.office.handle(Input::Tab(tab, input));
            sim.settle();
        }
        let (answer, given) = mpsc::channel();
        sim.office.handle(Input::Give {
            tab,
            room: None,
            text: "one more thing".into(),
            answer,
        });
        assert_eq!(given.recv().unwrap(), Err(Some(DockObstacle::Folder)));
        sim.settle();
        let chat = sim.office.tab(tab).unwrap();
        assert!(!chat.is_busy() && chat.folder().is_none());
        sim.office.handle(Input::Load);
        assert_eq!(sim.office.update().unwrap().update.items.len(), count);
        assert_eq!(sim.card(1).column, Column::Done);
        assert!(!place.exists());
        // The dock leads to a conversation where somebody can answer.
        let dock = sim
            .office
            .dock_bot(&sim.office.tabs[0].own_team().bots[0], TeamId(1));
        assert_ne!(dock.tab, tab);
    }
    assert!(sim.sessions.len() == first_run && sim.seen.borrow().runs.is_empty());
}

#[test]
fn says_so_when_the_changes_of_a_done_card_are_gone() {
    let mut sim = sim();
    sim.play_well();
    sim.add(&["b.txt"]);
    sim.act(BoardInput::Start);
    sim.act(BoardInput::Accept(FIRST));
    let card = sim.office.boards[0].card_mut(FIRST).unwrap();
    card.work.as_mut().unwrap().head = "1".repeat(40);
    let work = sim.work(1);
    assert_eq!(work.state, WorkState::Failed);
    assert!(work.files.is_empty());
}

/// What Changes shows for the folder of the user.
fn project(sim: &mut Sim) -> (FolderSource, Vec<String>) {
    sim.office.handle(Input::Load);
    let FolderChanges { source, files, .. } = sim.office.update().unwrap().together;
    let files = files.into_iter().map(|file| file.change.path);
    (source, files.collect())
}

#[test]
fn the_folder_of_the_user_shows_what_is_not_committed_and_the_cards() {
    let mut sim = sim();
    sim.settle();
    assert_eq!(project(&mut sim), (FolderSource::Git, vec![]));
    sim.play_well();
    sim.add(&["b.txt", "c.txt", "d.txt"]);
    sim.act(BoardInput::Start);
    sim.act(BoardInput::Accept(FIRST));
    sim.act(BoardInput::Start);
    sim.play(|folder, _| {
        write(folder, "d.txt", "one\ntwo\n");
        Play::Think
    });
    sim.act(BoardInput::Start);
    // No bot has ever worked in the folder itself.
    write(&sim.root.0, "mine.txt", "mine\n");
    let refresh = |sim: &mut Sim| {
        let input = Input::Tab(sim.tab, chat::Input::RefreshFolder);
        sim.office.handle(input);
        sim.settle();
    };
    refresh(&mut sim);
    let mine = (FolderSource::Git, vec!["mine.txt".to_owned()]);
    assert_eq!(project(&mut sim), mine);
    let expected = [
        (Column::Done, sum(1, 1, 0)),
        (Column::Review, sum(1, 1, 0)),
        (Column::Progress, sum(1, 2, 0)),
    ];
    let mut versions = Vec::new();
    for (id, (column, size)) in (1..).zip(expected) {
        let card = sim.card(id);
        assert_eq!((card.column, card.size), (column, size));
        versions.push(card.version.expect("the app has looked"));
        // The list of files says the same as the board.
        let (answer, details) = mpsc::channel();
        sim.act(BoardInput::Find(CardId(id), answer));
        let files = details.recv().unwrap().files.unwrap();
        assert_eq!(repo::size(&files), size);
    }
    // The bot goes on, with as many lines as before.
    let tab = sim.card(3).tab.unwrap();
    write(&sim.place(3), "d.txt", "one\nzwei\n");
    sim.office
        .handle(Input::Tab(tab, chat::Input::RefreshFolder));
    sim.settle();
    let card = sim.card(3);
    assert_eq!(card.size, sum(1, 2, 0));
    assert_ne!(card.version.as_ref(), Some(&versions[2]));
    // In the conversation about a card, it is still about the folder of the user.
    sim.office.handle(Input::Select(tab));
    sim.settle();
    assert_eq!(project(&mut sim), mine);
    let file = &sim.office.folder_changes().files[0];
    assert_eq!((file.tab, file.own.as_deref()), (sim.tab, Some("mine.txt")));
    sim.office.handle(Input::Select(sim.tab));
    // After a restart, nobody has to open the conversations of the cards first.
    sim.restart();
    sim.settle();
    sim.act(BoardInput::Look);
    assert_eq!(project(&mut sim), mine);
    for (id, (_, size)) in (1..).zip(expected) {
        assert_eq!(sim.card(id).size, size);
        assert!(sim.card(id).version.is_some());
    }
    sim.commit();
    refresh(&mut sim);
    assert_eq!(project(&mut sim), (FolderSource::Git, vec![]));
}

#[test]
fn git_compares_nothing_in_a_folder_that_the_user_does_not_trust() {
    let mut sim = sim();
    sim.settle();
    sim.office.trust.forget(&sim.root.0);
    let input = Input::Tab(sim.tab, chat::Input::RefreshFolder);
    sim.office.handle(input);
    let jobs = &sim.seen.borrow().jobs;
    let is_it = |job: &Job| matches!(job.task, Task::CompareFolder);
    assert!(!jobs.iter().any(is_it));
}

#[test]
fn without_git_the_conversations_know_what_has_changed() {
    let mut sim = without_git();
    sim.settle();
    let tab = sim.tab;
    sim.office
        .tab_mut(tab)
        .unwrap()
        .pretend("a.txt", Some(None));
    let expected = (FolderSource::Chats, vec!["a.txt".to_owned()]);
    assert_eq!(project(&mut sim), expected);
}
