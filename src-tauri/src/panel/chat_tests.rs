use std::{cell::RefCell, rc::Rc, sync::mpsc::Receiver};

use super::*;
use crate::{
    agent::acp::{self, problem},
    panel::{
        attach,
        changes::{ChangeKind, Lines},
        folder::tests::TempDir,
        undo::Obstacle,
    },
    skills::{Body, Given},
    team::{Permissions, Role, TeamId},
};

const TAB: TabId = TabId(9);
const BOSS: BotId = BotId(1);
const BUILDER: BotId = BotId(2);
const TESTER: BotId = BotId(3);
const REVIEWER: BotId = BotId(4);

const COMMAND: &str = "python3 -m unittest";

#[derive(Default)]
struct Seen {
    launches: Vec<(u32, Host)>,
    saved: Vec<Team>,
    calls: usize,
    /// Scans that have not been answered, and whether they compare.
    scans: Vec<(u32, bool)>,
    bot: Vec<(BotId, BotEvent)>,
    /// What the last scan had to compare with.
    known: (Option<Arc<Snapshot>>, Option<Arc<Snapshot>>),
    /// The engine that the user has switched off.
    off: Option<Engine>,
    /// What the user was told, and about whom.
    news: Vec<(News, BotId)>,
    facts: Vec<Fact>,
    kits: HashMap<BotId, Kit>,
    library: Option<PathBuf>,
}

struct FakeOutside(Rc<RefCell<Seen>>);

impl Outside for FakeOutside {
    fn launch(&mut self, run: u32, host: Host, _: &Path, _: &Team) {
        self.0.borrow_mut().launches.push((run, host));
    }
    fn scan(
        &mut self,
        scan: u32,
        _: &Path,
        before: Option<Arc<Snapshot>>,
        known: Option<Arc<Snapshot>>,
    ) {
        let mut seen = self.0.borrow_mut();
        seen.scans.push((scan, before.is_some()));
        seen.known = (before, known);
    }
    fn save(&mut self, team: &Team) {
        self.0.borrow_mut().saved.push(team.clone());
    }
    fn is_on(&self, engine: Engine) -> bool {
        self.0.borrow().off != Some(engine)
    }
    fn call_user(&mut self) {
        self.0.borrow_mut().calls += 1;
    }
    fn notify(&mut self, news: News, bot: &Bot, _: Option<&Path>) {
        self.0.borrow_mut().news.push((news, bot.id));
    }
    fn count(&mut self, fact: Fact) {
        self.0.borrow_mut().facts.push(fact);
    }
    fn kit(&self, bot: &Bot) -> Kit {
        let seen = self.0.borrow();
        seen.kits.get(&bot.id).cloned().unwrap_or_default()
    }
    fn skills_of(&self, bot: BotId) -> Vec<String> {
        let seen = self.0.borrow();
        let kit = seen.kits.get(&bot).into_iter();
        kit.flat_map(|kit| kit.skills.iter().map(|skill| skill.name.clone()))
            .collect()
    }
    fn library(&self) -> Option<PathBuf> {
        self.0.borrow().library.clone()
    }
    fn bot(&mut self, bot: BotId, _: Engine, _: Option<&str>, event: BotEvent) {
        self.0.borrow_mut().bot.push((bot, event));
    }
}

/// A chat with an agent whose answers are written by the test.
struct Sim {
    chat: Chat<FakeOutside>,
    seen: Rc<RefCell<Seen>>,
    dir: TempDir,
    /// What the app has sent to every process, by its number.
    agents: HashMap<u32, Receiver<Value>>,
    /// The process that the agent writes from.
    run: u32,
    /// The session that the agent writes in.
    session: &'static str,
    /// What the next scans find. Without it, they really look.
    files: Option<Vec<Change>>,
    /// Scans take until the test answers them.
    is_slow: bool,
}

impl Sim {
    fn new() -> Self {
        let dir = TempDir::new();
        dir.git_init();
        let seen = Rc::<RefCell<Seen>>::default();
        let team = Team::standard(TeamId(1), BOSS);
        let outside = FakeOutside(seen.clone());
        let folder = Some(dir.0.clone());
        let chat = Chat::new(outside, TAB, team, folder, Trust::of(&dir.0));
        Self {
            chat,
            seen,
            dir,
            agents: HashMap::new(),
            run: 0,
            session: "s1",
            files: None,
            is_slow: false,
        }
    }

    fn launch(&mut self) {
        let (run, _) = *self.seen.borrow().launches.last().unwrap();
        let (agent, messages) = Agent::without_process();
        self.agents.insert(run, messages);
        self.run = run;
        self.chat.handle(Input::Launched(run, Ok(agent)));
    }

    /// The next message to the agent.
    #[track_caller]
    fn sent(&self, method: &str) -> Value {
        let message = self.agents[&self.run].try_recv().unwrap();
        assert_eq!(message["method"], method, "{message}");
        message
    }

    #[track_caller]
    fn nothing_sent(&self) {
        assert!(self.agents[&self.run].try_recv().is_err());
    }

    fn receive(&mut self, message: Message) {
        self.chat.handle(Input::Message(self.run, message));
        if !self.is_slow {
            self.finish_scans();
        }
    }

    fn finish_scans(&mut self) {
        loop {
            let scans = std::mem::take(&mut self.seen.borrow_mut().scans);
            if scans.is_empty() {
                return;
            }
            for (scan, _) in scans {
                let result = self.look();
                self.chat.handle(Input::Scanned(scan, result));
            }
        }
    }

    fn look(&self) -> Scan {
        let (before, known) = &self.seen.borrow().known;
        let mut scan = Scan::new(&self.dir.0, before.as_deref(), known.as_deref());
        if let Some(files) = &self.files {
            scan.changes.clone_from(files);
        }
        scan
    }

    fn reply(&mut self, request: &Value, result: Value) {
        let id = request["id"].as_u64().unwrap();
        self.receive(Message::Response {
            id,
            result: Ok(result),
        });
    }

    fn reply_error(&mut self, request: &Value, code: i64) {
        let id = request["id"].as_u64().unwrap();
        self.receive(Message::Response {
            id,
            result: Err(problem(code, "details")),
        });
    }

    #[track_caller]
    fn initialize(&mut self) {
        self.launch();
        let request = self.sent("initialize");
        let info = json!({ "name": "OpenCode", "version": "2.6.7" });
        self.reply(&request, json!({ "protocolVersion": 1, "agentInfo": info }));
    }

    /// Sends a message in a new conversation, and returns the request.
    #[track_caller]
    fn start(&mut self) -> Value {
        self.chat.handle(Input::Send(None, "hello".into()));
        self.initialize();
        let request = self.sent("session/new");
        self.reply(&request, session("s1", BOSS));
        self.sent("session/prompt")
    }

    /// The boss answers and gives somebody a task, who starts to work in a new
    /// session. Returns the new request.
    #[track_caller]
    fn order(&mut self, prompt: &Value, to: BotId, session_id: &'static str) -> Value {
        let name = self.name(to);
        self.say("m", &format!("Ok.\n\nNEXT {name}: the task"));
        self.finish(prompt);
        let request = self.sent("session/new");
        self.reply(&request, session(session_id, to));
        self.session = session_id;
        let prompt = self.sent("session/prompt");
        assert_eq!(prompt["params"]["sessionId"], session_id);
        prompt
    }

    /// Lets the tester work, who can run commands. Returns their request.
    #[track_caller]
    fn start_tester(&mut self) -> Value {
        let prompt = self.start();
        let prompt = self.order(&prompt, TESTER, "s2");
        self.bot();
        prompt
    }

    /// Like `order`, for somebody who already has a session.
    #[track_caller]
    fn order_again(&mut self, prompt: &Value, to: BotId, session_id: &'static str) -> Value {
        let name = self.name(to);
        self.say("m", &format!("NEXT {name}: the task"));
        self.finish(prompt);
        self.session = session_id;
        let prompt = self.sent("session/prompt");
        assert_eq!(prompt["params"]["sessionId"], session_id);
        prompt
    }

    /// Somebody reports. Returns the request to the boss.
    #[track_caller]
    fn report(&mut self, prompt: &Value, text: &str) -> Value {
        self.say("m", text);
        self.finish(prompt);
        self.session = "s1";
        let prompt = self.sent("session/prompt");
        assert_eq!(prompt["params"]["sessionId"], "s1");
        prompt
    }

    fn name(&self, bot: BotId) -> String {
        self.chat.team.bot(bot).unwrap().name().to_owned()
    }

    /// The app ends, and starts again with what is on the disk.
    fn restart(&mut self) {
        self.chat.is_unsaved = true;
        let json = serde_json::to_string(&self.chat.save().unwrap()).unwrap();
        let saved = serde_json::from_str(&json).unwrap();
        let team = self.chat.team().clone();
        let trust = Trust::new(self.chat.trust.folders());
        let outside = FakeOutside(self.seen.clone());
        self.chat = Chat::restore(outside, team, saved, trust);
        self.session = "s1";
    }

    /// The user agrees to work in the folder.
    fn agree(&mut self, folder: &Path) {
        self.chat.trust.agree_to(folder);
        self.chat.handle(Input::ChooseFolder(folder.to_owned()));
    }

    /// The user edits a bot.
    fn change(&mut self, bot: BotId, change: impl FnOnce(&mut Bot)) {
        let mut bot = self.chat.team.bot(bot).unwrap().clone();
        change(&mut bot);
        self.chat.handle(Input::SaveBot(bot));
    }

    /// From now on, the same process is another engine. Returns the one from before.
    fn play_with(&mut self, engine: Engine) -> Engine {
        let running = self.chat.agents.remove(&self.chat.host()).unwrap();
        let before = std::mem::replace(&mut self.chat.team.bots[0].engine, engine);
        self.chat.agents.insert(self.chat.host(), running);
        before
    }

    fn finish(&mut self, prompt: &Value) {
        self.reply(prompt, json!({ "stopReason": "end_turn" }));
    }

    fn has_notice(&self, notice: Notice) -> bool {
        let is_it = |item: &Item| matches!(item, Item::Notice { code, .. } if *code == notice);
        self.chat.talk.items.iter().any(is_it)
    }

    fn tell(&mut self, update: Value) {
        self.receive(Message::Notification {
            method: "session/update".into(),
            params: json!({ "sessionId": self.session, "update": update }),
        });
    }

    fn say(&mut self, message: &str, text: &str) {
        self.tell(json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": message,
            "content": { "type": "text", "text": text },
        }));
    }

    fn tool(&mut self, call: &str, status: &str, mut details: Value) {
        details["sessionUpdate"] = "tool_call_update".into();
        details["toolCallId"] = call.into();
        details["status"] = status.into();
        self.tell(details);
    }

    fn ask(&mut self, command: &str) {
        self.receive(Message::Request {
            id: json!(0),
            method: "session/request_permission".into(),
            params: json!({
                "sessionId": self.session,
                "toolCall": {
                    "toolCallId": "c1",
                    "kind": "execute",
                    "title": "harmless title",
                    "locations": [{ "path": self.dir.0 }],
                    "rawInput": { "command": command },
                },
                "options": [
                    { "optionId": "once", "kind": "allow_once", "name": "Allow once" },
                    { "optionId": "always", "kind": "allow_always", "name": "Always allow" },
                    { "optionId": "reject", "kind": "reject_once", "name": "Reject" },
                ],
            }),
        });
    }

    fn question(&self) -> &Question {
        let mut items = self.chat.talk.items.iter().rev();
        items
            .find_map(|item| match item {
                Item::Question(question) => Some(question),
                _ => None,
            })
            .unwrap()
    }

    fn answer(&mut self, choice: &str) {
        let question = self.question().id;
        let choice = choice.to_owned();
        self.chat.handle(Input::Answer {
            question,
            choice,
            only_once: false,
        });
        if !self.is_slow {
            self.finish_scans();
        }
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.dir.0.join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.0.join(path)).ok()
    }

    /// OpenCode wants to change a file, as version 2 says it.
    fn ask_to_edit(&mut self, call: &str, path: &str) {
        let path = self.dir.0.join(path);
        self.receive(Message::Request {
            id: json!(0),
            method: "session/request_permission".into(),
            params: json!({
                "sessionId": self.session,
                "toolCall": {
                    "toolCallId": call,
                    "name": "write",
                    "kind": "edit",
                    "title": path,
                    "locations": [{ "path": path }],
                    "rawInput": { "path": path },
                    "content": [{ "type": "diff", "path": path, "oldText": null, "newText": "" }],
                },
                "options": [
                    { "optionId": "once", "kind": "allow_once", "name": "Allow once" },
                    { "optionId": "reject", "kind": "reject_once", "name": "Reject" },
                ],
            }),
        });
    }

    /// Somebody writes a file from beginning to end.
    #[track_caller]
    fn edit(&mut self, call: &str, path: &str, text: &str) {
        self.ask_to_edit(call, path);
        assert_eq!(answered(self).as_deref(), Some("once"));
        self.write(path, text);
        self.tool(call, "completed", json!({}));
    }

    fn plan(&mut self, path: Option<&str>) -> Option<PlanView> {
        let (sender, plan) = std::sync::mpsc::channel();
        let path = path.map(str::to_owned);
        self.chat.handle(Input::PlanUndo(path, sender));
        self.finish_scans();
        plan.recv().ok()
    }

    fn undo(&mut self, plan: u32, force: bool) -> Option<ReportView> {
        let (answer, report) = std::sync::mpsc::channel();
        self.chat.handle(Input::Undo {
            plan,
            force,
            answer,
        });
        self.finish_scans();
        report.recv().ok()
    }

    fn last_notice(&self) -> Option<Notice> {
        match self.chat.talk.items.last() {
            Some(Item::Notice { code, .. }) => Some(*code),
            _ => None,
        }
    }

    fn bot(&self) -> Vec<BotEvent> {
        let events = std::mem::take(&mut self.seen.borrow_mut().bot);
        events.into_iter().map(|(_, event)| event).collect()
    }
}

fn session(id: &str, bot: BotId) -> Value {
    let team = Team::standard(TeamId(1), BOSS);
    session_with(id, &team.bot(bot).unwrap().agent())
}

fn session_with(id: &str, mode: &str) -> Value {
    json!({ "sessionId": id, "configOptions": [{ "id": "mode", "currentValue": mode }] })
}

fn text(prompt: &Value) -> &str {
    prompt["params"]["prompt"][0]["text"].as_str().unwrap()
}

fn started(activity: Activity) -> BotEvent {
    let call = "c1".to_owned();
    BotEvent::ToolStarted { call, activity }
}

fn finished(outcome: Outcome) -> BotEvent {
    let call = "c1".to_owned();
    BotEvent::ToolFinished { call, outcome }
}

#[test]
fn files_go_along_with_one_message_only() {
    let dir = TempDir::new();
    let path = dir.0.join("notes.txt");
    std::fs::write(&path, "remember the milk").unwrap();
    let mut sim = Sim::new();
    sim.chat.handle(Input::SendWith {
        room: None,
        text: "look".into(),
        files: vec![attach::read(&path).unwrap()],
    });
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert!(
        blocks[1]["text"]
            .as_str()
            .unwrap()
            .contains("remember the milk")
    );
    let has = |sim: &mut Sim, path: &Path| {
        let (sender, answer) = std::sync::mpsc::channel();
        sim.chat.handle(Input::HasFile(path.to_owned(), sender));
        answer.recv().unwrap()
    };
    assert!(has(&mut sim, &path) && !has(&mut sim, &dir.0));
}

#[test]
fn a_conversation_reuses_the_agent_and_the_session() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    assert_eq!(prompt["params"]["prompt"][0]["text"], "hello");
    assert_eq!(sim.chat.phase, Phase::Working);

    sim.say("m1", "\n\nHel");
    sim.say("m1", "lo");
    sim.say("m2", "Again");
    let agent = |text: &str| Item::Agent {
        bot: BOSS,
        text: text.into(),
    };
    assert_eq!(sim.chat.talk.items[1..], [agent("Hello"), agent("Again")]);
    sim.reply(&prompt, json!({ "stopReason": "end_turn" }));
    assert_eq!(sim.chat.phase, Phase::Ready);

    sim.chat.handle(Input::Send(None, "more".into()));
    assert_eq!(sim.sent("session/prompt")["params"]["sessionId"], "s1");
    assert_eq!(sim.seen.borrow().launches.len(), 1);
}

#[test]
fn does_not_work_without_git_until_the_user_agrees() {
    let mut sim = Sim::new();
    let plain = TempDir::new();
    sim.chat.handle(Input::ChooseFolder(plain.0.clone()));
    let saved = sim.seen.borrow().saved[0].folder.clone();
    assert_eq!(saved.as_ref(), Some(&plain.0));
    let folder = sim.chat.update().unwrap().status.folder.unwrap();
    assert!(!folder.git && !folder.ready);

    sim.chat.handle(Input::Send(None, "hello".into()));
    assert!(sim.chat.talk.items.is_empty() && sim.seen.borrow().launches.is_empty());

    sim.agree(&plain.0);
    let folder = sim.chat.update().unwrap().status.folder.unwrap();
    assert!(!folder.git && folder.ready, "the panel keeps saying so");
    sim.chat.handle(Input::Send(None, "hello".into()));
    assert_eq!(sim.seen.borrow().launches.len(), 1);

    // The consent is for one folder only.
    let mut sim = Sim::new();
    sim.chat.trust.add(&plain.0);
    sim.chat.handle(Input::ChooseFolder(plain.0.clone()));
    assert!(!sim.chat.folder.as_ref().unwrap().is_ready());
    plain.git_init();
    sim.chat.handle(Input::RefreshFolder);
    assert!(sim.chat.folder.as_ref().unwrap().is_ready());
}

#[test]
fn nobody_works_in_a_folder_that_the_user_does_not_trust() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.finish(&prompt);
    let other = TempDir::new();
    other.git_init();
    sim.chat.handle(Input::ChooseFolder(other.0.clone()));
    let folder = sim.chat.update().unwrap().status.folder.unwrap();
    assert!(folder.git && !folder.trusted && !folder.ready);
    for room in [None, Some(BUILDER)] {
        sim.chat.handle(Input::Send(room, "hello".into()));
    }
    assert_eq!(sim.seen.borrow().launches.len(), 1, "the one from before");
    sim.agree(&other.0);
    sim.chat.handle(Input::Send(None, "hello".into()));
    assert_eq!(sim.seen.borrow().launches.len(), 2);

    // The program that waits for the next message ends together with the trust.
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.finish(&prompt);
    let folder = sim.dir.0.clone();
    sim.chat.trust.forget(&folder);
    sim.chat.forget_folder(&folder);
    assert!(sim.chat.agents.is_empty());
    sim.chat.handle(Input::Send(None, "more".into()));
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert_eq!(sim.seen.borrow().launches.len(), 1);
}

#[test]
fn a_command_waits_for_the_user() {
    let mut sim = Sim::new();
    sim.start_tester();
    let input = json!({ "kind": "execute", "rawInput": { "command": COMMAND } });
    sim.tool("c1", "in_progress", input);
    sim.ask(COMMAND);
    let question = sim.question();
    assert_eq!(
        (question.kind, question.target.as_str()),
        (StepKind::Test, COMMAND)
    );
    assert_eq!(question.place, None, "it is the chosen folder");
    assert!(sim.chat.update().unwrap().status.waiting);
    assert_eq!(sim.seen.borrow().calls, 1);
    sim.nothing_sent();

    sim.answer("nonsense");
    sim.nothing_sent();
    sim.answer("once");
    let response = sim.agents[&sim.run].try_recv().unwrap();
    assert_eq!(response["id"], 0);
    assert_eq!(response["result"]["outcome"]["optionId"], "once");
    assert_eq!(sim.question().answer.as_deref(), Some("allow_once"));
    assert!(!sim.chat.update().unwrap().status.waiting);
    sim.answer("always");
    sim.nothing_sent();

    let exit = |code| json!({ "rawOutput": { "metadata": { "exit": code } } });
    sim.tool("c1", "completed", exit(1));
    assert_eq!(
        sim.bot(),
        [
            started(Activity::Testing),
            finished(Outcome::Cancelled),
            BotEvent::Waiting(true),
            BotEvent::Waiting(false),
            started(Activity::Testing),
            finished(Outcome::Failure),
        ]
    );
    assert_eq!(sim.chat.talk.steps[0].status, StepStatus::Failed);
}

#[test]
fn a_refusal_is_not_an_error() {
    let mut sim = Sim::new();
    sim.start_tester();
    sim.ask("rm a.txt");
    sim.answer("reject");
    sim.tool("c1", "failed", json!({}));
    assert_eq!(sim.chat.talk.steps[0].status, StepStatus::Stopped);
    assert!(!sim.bot().contains(&finished(Outcome::Failure)));
}

#[test]
fn the_question_shows_what_will_really_happen() {
    let mut sim = Sim::new();
    sim.start_tester();
    sim.ask("echo hi\u{202e}\u{7}");
    assert_eq!(sim.question().target, "echo hi<U+202E><U+0007>");
}

#[test]
fn stopping_cancels_the_turn_and_then_ends_the_agent() {
    let mut sim = Sim::new();
    let prompt = sim.start_tester();
    sim.ask("rm a.txt");
    sim.chat.handle(Input::Stop);
    let response = sim.agents[&sim.run].try_recv().unwrap();
    assert_eq!(response["result"]["outcome"]["outcome"], "cancelled");
    sim.sent("session/cancel");
    assert_eq!(sim.chat.phase, Phase::Stopping);
    sim.reply(&prompt, json!({ "stopReason": "cancelled" }));
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert_eq!(sim.last_notice(), Some(Notice::Stopped));

    // The second time the agent does not react.
    sim.chat.handle(Input::Send(None, "more".into()));
    sim.sent("session/prompt");
    sim.chat.handle(Input::Stop);
    sim.chat.handle(Input::Stop);
    assert_eq!(sim.chat.phase, Phase::Ready);

    // The conversation goes on in a new process.
    sim.chat.handle(Input::Send(None, "still there?".into()));
    assert_eq!(sim.seen.borrow().launches.len(), 2);
    sim.initialize();
    let request = sim.sent("session/resume");
    assert_eq!(request["params"]["sessionId"], "s1");
    sim.reply(&request, session("s1", BOSS));
    sim.sent("session/prompt");
}

#[test]
fn tools_that_were_stopped_did_not_fail() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.tool("c1", "in_progress", json!({ "kind": "execute" }));
    sim.chat.handle(Input::Stop);
    sim.tool("c2", "failed", json!({ "kind": "execute" }));
    sim.reply(&prompt, json!({ "stopReason": "cancelled" }));
    sim.tool("c1", "failed", json!({}));
    let statuses: Vec<_> = sim.chat.talk.steps.iter().map(|step| step.status).collect();
    assert_eq!(statuses, [StepStatus::Stopped]);
    assert!(!sim.bot().contains(&finished(Outcome::Failure)));
}

#[test]
fn stopping_while_the_agent_starts() {
    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.chat.handle(Input::Stop);
    assert_eq!(sim.chat.phase, Phase::Ready);
    sim.launch();
    assert!(sim.chat.agents.is_empty(), "it came too late");
}

#[test]
fn only_talks_to_the_agent_that_our_rules_are_for() {
    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session_with("s1", "build"));
    let request = sim.sent("session/set_config_option");
    assert_eq!(request["params"]["value"], "nobebot-boss-1");
    sim.reply(&request, session_with("s1", "build"));
    sim.nothing_sent_after_hanging_up();
    assert_eq!(sim.last_notice(), Some(Notice::Unsupported));
}

impl Sim {
    #[track_caller]
    fn nothing_sent_after_hanging_up(&self) {
        self.nothing_sent();
        assert!(self.chat.agents.is_empty());
    }
}

#[test]
fn explains_what_went_wrong() {
    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(None, "hello".into()));
    let error = Err(LaunchError::NotInstalled);
    sim.chat.handle(Input::Launched(1, error));
    assert_eq!(sim.last_notice(), Some(Notice::NotInstalled));

    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.launch();
    let request = sim.sent("initialize");
    let info = json!({ "name": "OpenCode", "version": "1.18.0" });
    sim.reply(&request, json!({ "protocolVersion": 1, "agentInfo": info }));
    assert_eq!(sim.last_notice(), Some(Notice::Unsupported));

    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.reply_error(&prompt, AUTH_REQUIRED);
    assert_eq!(sim.last_notice(), Some(Notice::NotSignedIn));

    let mut sim = Sim::new();
    sim.start_tester();
    sim.ask("rm a.txt");
    sim.chat.handle(Input::Gone(1));
    assert_eq!(sim.question().answer.as_deref(), Some("cancelled"));
    assert!(sim.has_notice(Notice::Crashed));
    assert_eq!(sim.chat.phase, Phase::Ready);
}

#[test]
fn updates_contain_only_what_changed() {
    let mut sim = Sim::new();
    sim.start();
    sim.chat.update();
    assert!(sim.chat.update().is_none());
    sim.say("m1", "a");
    sim.chat.update();
    sim.say("m1", "b");
    let update = sim.chat.update().unwrap();
    assert_eq!((update.first, update.items.len()), (1, 1));

    sim.chat.handle(Input::Load);
    assert_eq!(sim.chat.update().unwrap().items.len(), 2);
}

#[test]
fn a_new_chat_forgets_the_old_one() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.reply(&prompt, json!({ "stopReason": "end_turn" }));
    sim.chat.handle(Input::NewChat(None));
    sim.sent("session/close");
    let update = sim.chat.update().unwrap();
    assert_eq!((update.first, update.items.len()), (0, 0));
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.sent("session/new");
}

#[test]
fn the_app_passes_tasks_and_reports_on() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    let prompt = sim.order(&prompt, BUILDER, "s2");
    assert!(text(&prompt).contains("the task"));
    let status = sim.chat.update().unwrap().status;
    assert_eq!(status.active, BUILDER);
    assert_eq!((status.orders.used, status.orders.limit), (1, 8));
    assert_eq!(
        sim.chat.talk.items[1..],
        [
            Item::Agent {
                bot: BOSS,
                text: "Ok.".into()
            },
            Item::Order {
                to: BUILDER,
                text: "the task".into(),
                number: 1,
                limit: 8,
                report: None,
            },
        ]
    );

    // The builder's own words are shown as they are.
    sim.say("m0", "I will look first.");
    let prompt = sim.report(&prompt, "Added x.\nNEXT is not for me: x");
    assert!(text(&prompt).starts_with("Report from builder:\n\nAdded x."));
    assert!(!text(&prompt).contains("I will look first."));
    let view = sim.show(None);
    assert_eq!(view.status.reported, [BUILDER]);
    let report = "Added x.\nNEXT is not for me: x";
    assert_eq!(view.status.lines[&BUILDER], report);
    let is_reported =
        |item: &Item| matches!(item, Item::Order { report: Some(text), .. } if text == report);
    assert!(view.items.iter().any(is_reported));

    let prompt = sim.order(&prompt, TESTER, "s3");
    sim.ask(COMMAND);
    assert_eq!(sim.question().bot, TESTER);
    sim.answer("once");
    sim.agents[&sim.run].try_recv().unwrap();
    let prompt = sim.report(&prompt, "Passed.");
    sim.say("m", "Done.");
    sim.finish(&prompt);
    assert_eq!(sim.chat.phase, Phase::Ready);
    sim.nothing_sent();
    let last = sim.seen.borrow().bot.last().cloned().unwrap();
    let outcome = Outcome::Success;
    assert_eq!(last, (BOSS, BotEvent::TurnFinished { outcome }));

    // The next message starts with a new count, in the same sessions.
    sim.chat.handle(Input::Send(None, "more".into()));
    let prompt = sim.sent("session/prompt");
    assert_eq!(text(&prompt), "more");
    assert_eq!(sim.chat.update().unwrap().status.orders.used, 0);
    sim.order_again(&prompt, BUILDER, "s2");
}

#[test]
fn after_two_fixes_the_boss_sums_up_and_asks_the_user() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    let prompt = sim.order(&prompt, BUILDER, "s2");
    let prompt = sim.report(&prompt, "Built.");
    let prompt = sim.order(&prompt, TESTER, "s3");
    let mut prompt = sim.report(&prompt, "It fails.");
    for _ in 0..2 {
        let work = sim.order_again(&prompt, BUILDER, "s2");
        let report = sim.report(&work, "Fixed.");
        let work = sim.order_again(&report, TESTER, "s3");
        prompt = sim.report(&work, "It still fails.");
    }
    assert!(text(&prompt).contains("2 of 2 fixes"));

    // A third time is not possible. The boss has to stop, and is told why.
    sim.say("m", "Again.\nNEXT builder: fix it");
    sim.finish(&prompt);
    let prompt = sim.sent("session/prompt");
    assert_eq!(prompt["params"]["sessionId"], "s1");
    assert!(text(&prompt).contains("exactly what is left"));
    assert!(sim.has_notice(Notice::NoMoreFixes));
    let status = sim.chat.update().unwrap().status;
    assert_eq!((status.orders.used, status.fixes.used), (6, 2));

    // Even if it does not listen, nobody works any more.
    sim.say("m", "One test fails. Shall I go on?\nNEXT builder: fix it");
    sim.finish(&prompt);
    sim.nothing_sent();
    assert_eq!(sim.chat.phase, Phase::Ready);
    let last = sim.seen.borrow().bot.last().cloned().unwrap();
    let outcome = Outcome::Cancelled;
    assert_eq!(last, (BOSS, BotEvent::TurnFinished { outcome }));

    // The user decides to go on.
    sim.chat.handle(Input::Send(None, "yes".into()));
    let prompt = sim.sent("session/prompt");
    sim.order_again(&prompt, BUILDER, "s2");
}

#[test]
fn there_is_a_limit_for_all_tasks() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    let work = sim.order(&prompt, BUILDER, "s2");
    let mut prompt = sim.report(&work, "Part done.");
    for _ in 1..MAX_ORDERS {
        let work = sim.order_again(&prompt, BUILDER, "s2");
        prompt = sim.report(&work, "Part done.");
    }
    sim.say("m", "NEXT builder: more");
    sim.finish(&prompt);
    assert_eq!(sim.sent("session/prompt")["params"]["sessionId"], "s1");
    assert!(sim.has_notice(Notice::NoMoreOrders));
}

#[test]
fn an_unclear_order_is_corrected_once() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.say("m", "NEXT budowniczy: x");
    sim.finish(&prompt);
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("was not understood"));
    sim.say("m", "NEXT budowniczy: x");
    sim.finish(&prompt);
    sim.nothing_sent();
    assert_eq!(sim.chat.phase, Phase::Ready);
}

#[test]
fn stop_ends_the_work_of_the_whole_team() {
    // While somebody works, even if the answer was already on its way.
    for reason in ["cancelled", "end_turn"] {
        let mut sim = Sim::new();
        let prompt = sim.start();
        let prompt = sim.order(&prompt, BUILDER, "s2");
        sim.chat.handle(Input::Stop);
        assert_eq!(sim.sent("session/cancel")["params"]["sessionId"], "s2");
        sim.reply(&prompt, json!({ "stopReason": reason }));
        sim.nothing_sent();
        assert_eq!(sim.chat.phase, Phase::Ready);

        // The boss must not think that the task was done.
        sim.chat.handle(Input::Send(None, "go on".into()));
        let prompt = sim.sent("session/prompt");
        assert_eq!(prompt["params"]["sessionId"], "s1");
        assert!(text(&prompt).starts_with("[builder was interrupted"));
        assert!(text(&prompt).ends_with("go on"));
        assert!(sim.chat.talk.items.contains(&Item::User {
            text: "go on".into(),
            files: Vec::new(),
        }));
    }

    // While the session of the next one is being opened.
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.say("m", "NEXT builder: x");
    sim.finish(&prompt);
    sim.sent("session/new");
    sim.chat.handle(Input::Stop);
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert!(sim.chat.agents.is_empty());

    // While the boss reads a report with an order in mind.
    let mut sim = Sim::new();
    let prompt = sim.start();
    let prompt = sim.order(&prompt, BUILDER, "s2");
    let prompt = sim.report(&prompt, "Built.");
    sim.say("m", "NEXT tester: x");
    sim.chat.handle(Input::Stop);
    assert_eq!(sim.sent("session/cancel")["params"]["sessionId"], "s1");
    sim.finish(&prompt);
    sim.nothing_sent();
    assert_eq!(sim.chat.phase, Phase::Ready);
}

#[test]
fn everyone_comes_back_after_a_crash() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.order(&prompt, BUILDER, "s2");
    sim.chat.handle(Input::Gone(1));
    assert_eq!(sim.chat.phase, Phase::Ready);

    sim.session = "s1";
    sim.chat.handle(Input::Send(None, "again".into()));
    sim.initialize();
    let request = sim.sent("session/resume");
    assert_eq!(request["params"]["sessionId"], "s1");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    sim.say("m", "NEXT builder: x");
    sim.finish(&prompt);
    let request = sim.sent("session/resume");
    assert_eq!(request["params"]["sessionId"], "s2");

    // A forgotten session of the builder is no reason to give up.
    sim.reply_error(&request, -32602);
    sim.sent("session/new");
    assert_eq!(sim.chat.phase, Phase::Working);
}

#[test]
fn messages_from_somebody_elses_session_do_not_count() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.order(&prompt, BUILDER, "s2");
    let count = sim.chat.talk.items.len();
    sim.session = "s1";
    sim.say("late", "text");
    sim.ask("rm a.txt");
    assert_eq!(sim.chat.talk.items.len(), count);
    let response = sim.agents[&sim.run].try_recv().unwrap();
    assert!(response["error"].is_object(), "refused");
}

/// How Antigravity describes a session.
fn options(mode: &str, model: &str) -> Value {
    json!([
        { "id": "model", "currentValue": model },
        { "id": "mode", "currentValue": mode },
    ])
}

impl Sim {
    /// As if the boss had them from before.
    fn member_options(&mut self, session: Value) {
        let member = self.chat.members.get_mut(&BOSS).unwrap();
        member.options = session["configOptions"].clone();
    }

    #[track_caller]
    fn initialize_antigravity(&mut self) {
        self.launch();
        let request = self.sent("initialize");
        let info = json!({ "name": "Antigravity ACP Server", "version": "1.6.3" });
        self.reply(&request, json!({ "protocolVersion": 1, "agentInfo": info }));
    }

    /// Lets the boss, who plays with OpenCode, pass a task to somebody who
    /// plays with Antigravity. Returns their request.
    #[track_caller]
    fn order_from_antigravity(&mut self, to: BotId) -> Value {
        self.order_from(Engine::Antigravity, to)
    }

    /// The same with Claude Code, as our own module for it describes a session.
    #[track_caller]
    fn order_from_claude(&mut self, to: BotId) -> Value {
        self.order_from(Engine::Claude, to)
    }

    #[track_caller]
    fn order_from(&mut self, engine: Engine, to: BotId) -> Value {
        self.change(to, |bot| bot.engine = engine);
        let prompt = self.start();
        let name = self.name(to);
        self.say("m", &format!("NEXT {name}: x"));
        self.finish(&prompt);
        self.launch();
        let request = self.sent("initialize");
        let info = match engine {
            Engine::Claude => json!({ "name": "Claude Code", "version": "2.1.357" }),
            Engine::Codex => json!({ "name": "Codex", "version": "0.180.0" }),
            _ => json!({ "name": "Antigravity ACP Server", "version": "1.6.3" }),
        };
        self.reply(&request, json!({ "protocolVersion": 1, "agentInfo": info }));
        let request = self.sent("session/new");
        let result = json!({ "sessionId": "a1", "configOptions": options("default", "helium") });
        self.reply(&request, result);
        self.session = "a1";
        self.sent("session/prompt")
    }
}

/// What a bot with Codex has got with its message.
fn given(prompt: &Value) -> codex::Rules {
    codex::Rules::read(&prompt["params"]["_meta"])
}

#[test]
fn codex_gets_the_rules_with_every_message() {
    let mut sim = Sim::new();
    let prompt = sim.order_from(Engine::Codex, BUILDER);
    let rules = given(&prompt);
    assert!(rules.asks && rules.blocks.is_empty());
    // It names the conversation when it begins.
    let real = json!({ "nobebot": { "sessionId": "t1" } });
    sim.tell(json!({ "sessionUpdate": "session_info_update", "_meta": real }));
    sim.session = "t1";
    sim.say("m1", "Done.");
    sim.finish(&prompt);
    let member = &sim.chat.members[&BUILDER];
    assert_eq!(member.session.as_deref(), Some("t1"));

    let mut sim = Sim::new();
    sim.chat.trust.never_ask(true);
    let prompt = sim.order_from(Engine::Codex, BUILDER);
    assert!(!given(&prompt).asks, "the user never wants to be asked");
}

#[test]
fn codex_has_to_stop_when_the_user_allows_less() {
    let other = TempDir::new();
    let path = other.0.display().to_string();
    let changes: [&dyn Fn(&mut Sim); 2] = [
        &|sim| {
            sim.chat.trust.never_ask(false);
            sim.chat.handle(Input::AccessChanged);
        },
        &|sim| sim.set_access(&path, Access::Closed),
    ];
    for change in changes {
        let mut sim = Sim::new();
        sim.chat.trust.never_ask(true);
        sim.order_from(Engine::Codex, BUILDER);
        // Nothing has changed for it.
        sim.chat.handle(Input::AccessChanged);
        assert!(sim.chat.is_busy());
        change(&mut sim);
        assert!(!sim.chat.is_busy());
        assert!(sim.has_notice(Notice::AccessChanged));
    }

    // More than before is only for the next message.
    let mut sim = Sim::new();
    sim.order_from(Engine::Codex, BUILDER);
    sim.chat.trust.never_ask(true);
    sim.chat.handle(Input::AccessChanged);
    assert!(sim.chat.is_busy());
}

#[test]
fn a_used_up_limit_is_said_once_and_not_tried_again() {
    let mut sim = Sim::new();
    let prompt = sim.order_from(Engine::Codex, BUILDER);
    sim.reply_error(&prompt, LIMIT);
    assert_eq!(sim.last_notice(), Some(Notice::Limit));
    assert!(!sim.chat.is_busy());
    sim.nothing_sent();
    // The user can go on later, in the same conversation.
    assert!(sim.chat.members[&BUILDER].session.is_some());
}

#[test]
fn whoever_plays_with_codex_only_edits_if_it_may_do_everything() {
    let all = |read, edit, run| Permissions { read, edit, run };
    for (may, left) in [
        (all(true, true, true), all(true, true, true)),
        (all(true, true, false), all(true, false, false)),
        (all(false, false, false), all(false, false, false)),
    ] {
        let mut sim = Sim::new();
        sim.change(BUILDER, |bot| {
            bot.role = Role::Custom;
            bot.engine = Engine::Codex;
            bot.may = may;
        });
        let bot = sim.chat.team().bot(BUILDER).unwrap();
        assert_eq!(bot.permissions(), left, "{may:?}");
    }
}

#[test]
fn every_bot_can_have_another_engine_and_model() {
    let mut sim = Sim::new();
    sim.change(REVIEWER, |bot| {
        bot.engine = Engine::Antigravity;
        bot.model = Some("hydrogen".into());
    });
    assert_eq!(sim.seen.borrow().saved, [sim.chat.team.clone()]);
    let prompt = sim.start();
    sim.say("m", "NEXT reviewer: look");
    sim.finish(&prompt);
    assert_eq!(
        sim.seen.borrow().launches,
        [(1, Host::OpenCode), (2, Host::Antigravity(REVIEWER))]
    );
    sim.initialize_antigravity();
    let request = sim.sent("session/new");
    let result = json!({ "sessionId": "a1", "configOptions": options("auto", "helium") });
    sim.reply(&request, result);

    // Our rules need this mode, whatever the user has set elsewhere.
    let request = sim.sent("session/set_config_option");
    assert_eq!(request["params"]["configId"], "mode");
    assert_eq!(request["params"]["value"], "default");
    sim.reply(
        &request,
        json!({ "configOptions": options("default", "helium") }),
    );
    let request = sim.sent("session/set_config_option");
    assert_eq!(request["params"]["configId"], "model");
    assert_eq!(request["params"]["value"], "hydrogen");
    sim.reply(
        &request,
        json!({ "configOptions": options("default", "hydrogen") }),
    );
    let prompt = sim.sent("session/prompt");

    // The report goes to the boss in the other process.
    sim.session = "a1";
    sim.say("m", "All good.");
    sim.finish(&prompt);
    sim.nothing_sent();
    (sim.run, sim.session) = (1, "s1");
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("All good."));
    sim.say("m", "Done.");
    sim.finish(&prompt);
    assert_eq!(sim.chat.phase, Phase::Ready);

    // The end of a process that nobody waits for is no problem.
    sim.chat.handle(Input::Gone(2));
    assert_eq!(sim.chat.agents.len(), 1);
    assert!(!sim.has_notice(Notice::Crashed));
}

#[test]
fn the_default_model_can_come_back() {
    let with_model = |model: &str| {
        let mode = "nobebot-boss-1";
        json!({ "sessionId": "s1", "configOptions": options(mode, model) })
    };
    let choose = |sim: &mut Sim, model: Option<&str>| {
        sim.change(BOSS, |bot| bot.model = model.map(str::to_owned));
    };
    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, with_model("a/default"));
    let prompt = sim.sent("session/prompt");
    // Not in the middle of the work.
    choose(&mut sim, Some("b/other"));
    assert!(sim.seen.borrow().saved.is_empty());
    sim.finish(&prompt);

    for (choice, expected) in [(Some("b/other"), "b/other"), (None, "a/default")] {
        choose(&mut sim, choice);
        sim.chat.handle(Input::Send(None, "more".into()));
        let request = sim.sent("session/set_config_option");
        assert_eq!(request["params"]["value"], expected);
        sim.reply(&request, with_model(expected));
        let prompt = sim.sent("session/prompt");
        sim.finish(&prompt);
    }

    // A model that is gone is not replaced by another one in silence.
    choose(&mut sim, Some("c/gone"));
    sim.chat.handle(Input::Send(None, "more".into()));
    let request = sim.sent("session/set_config_option");
    sim.reply_error(&request, -32602);
    assert_eq!(sim.last_notice(), Some(Notice::NoModel));
    sim.nothing_sent();
}

#[test]
fn every_bot_can_have_another_effort() {
    let with_effort = |model: &str, effort: Option<&str>| {
        let mut options = options("nobebot-boss-1", model);
        if let Some(effort) = effort {
            let values = ["low", "high", "default"].map(|value| json!({ "value": value }));
            let option = json!({ "id": "effort", "currentValue": effort, "options": values });
            options.as_array_mut().unwrap().push(option);
        }
        json!({ "sessionId": "s1", "configOptions": options })
    };
    let mut sim = Sim::new();
    sim.change(BOSS, |bot| {
        bot.model = Some("b/other".into());
        bot.effort = Some("high".into());
    });
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    // This model has no efforts, but the chosen one does.
    sim.reply(&request, with_effort("a/default", None));
    let request = sim.sent("session/set_config_option");
    assert_eq!(request["params"]["value"], "b/other");
    sim.reply(&request, with_effort("b/other", Some("default")));
    let request = sim.sent("session/set_config_option");
    assert_eq!(request["params"]["configId"], "effort");
    assert_eq!(request["params"]["value"], "high");
    sim.reply(&request, with_effort("b/other", Some("high")));
    let prompt = sim.sent("session/prompt");
    sim.finish(&prompt);

    // Without a choice, or with one that the model does not know.
    for choice in [None, Some("max".to_owned())] {
        sim.change(BOSS, |bot| bot.effort = choice);
        sim.member_options(with_effort("b/other", Some("high")));
        sim.chat.handle(Input::Send(None, "more".into()));
        let request = sim.sent("session/set_config_option");
        assert_eq!(request["params"]["value"], "default");
        sim.reply(&request, with_effort("b/other", Some("default")));
        let prompt = sim.sent("session/prompt");
        sim.finish(&prompt);
    }
}

#[test]
fn an_engine_that_is_switched_off_does_not_work() {
    let mut sim = Sim::new();
    sim.seen.borrow_mut().off = Some(Engine::OpenCode);
    sim.chat.handle(Input::Send(None, "hello".into()));
    assert_eq!(sim.last_notice(), Some(Notice::SwitchedOff));
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert!(sim.seen.borrow().launches.is_empty());
}

#[test]
fn another_engine_starts_a_new_session() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.finish(&prompt);
    sim.change(BOSS, |bot| bot.engine = Engine::Antigravity);
    sim.sent("session/close");
    assert_eq!(sim.chat.agents.len(), 1, "the others still use it");
    sim.chat.handle(Input::Send(None, "more".into()));
    sim.initialize_antigravity();
    let request = sim.sent("session/new");
    let prompt = request.pointer("/params/_meta/antigravity/systemPrompt/append");
    assert_eq!(prompt.unwrap(), &json!(orders::boss_prompt(&sim.chat.team)));
    let error = AUTH_REQUIRED;
    sim.reply_error(&request, error);
    assert!(matches!(
        sim.chat.talk.items.last(),
        Some(Item::Notice {
            code: Notice::NotSignedIn,
            engine: Engine::Antigravity,
            ..
        })
    ));
}

#[test]
fn understands_the_tools_of_antigravity() {
    let mut sim = Sim::new();
    sim.order_from_antigravity(TESTER);
    let call = json!({
        "toolCallId": "c1",
        "kind": "execute",
        "title": COMMAND,
        "rawInput": { "CommandLine": COMMAND, "WaitMsBeforeAsync": 10000 },
    });
    sim.tool("c1", "in_progress", call.clone());
    sim.receive(Message::Request {
        id: json!(0),
        method: "session/request_permission".into(),
        params: json!({
            "sessionId": "a1",
            "toolCall": call,
            "options": [
                { "optionId": "allow", "kind": "allow_once" },
                { "optionId": "deny", "kind": "reject_once" },
            ],
        }),
    });
    assert_eq!(sim.question().kind, StepKind::Test);
    assert_eq!(sim.question().target, COMMAND);
    sim.answer("allow");
    let output = json!({ "kind": "execute", "rawInput": null, "rawOutput": { "exit_code": 1 } });
    sim.tool("c1", "completed", output);
    assert_eq!(sim.chat.talk.steps[0].status, StepStatus::Failed);

    let file = sim.dir.0.join("a.py");
    let input = json!({ "kind": "read", "title": "File a.py", "rawInput": { "Path": file } });
    sim.tool("c2", "in_progress", input);
    assert_eq!(sim.chat.talk.steps[1].target, "a.py");
}

#[test]
fn ends_antigravity_if_it_ignores_the_rules() {
    let edit = json!({ "kind": "edit", "title": "File a" });
    let command = json!({ "kind": "execute", "rawInput": { "CommandLine": "ls" } });
    for (bot, details, is_forbidden) in [
        (REVIEWER, &edit, true),
        (TESTER, &edit, true),
        (BUILDER, &edit, false),
        // Nobody has asked the user.
        (BUILDER, &command, true),
    ] {
        let mut sim = Sim::new();
        sim.order_from_antigravity(bot);
        sim.tool("c1", "failed", details.clone());
        assert_eq!(sim.chat.phase, Phase::Working, "it was not possible");
        sim.tool("c1", "completed", details.clone());
        assert_eq!(sim.has_notice(Notice::RulesIgnored), is_forbidden);
        assert_eq!(sim.chat.phase == Phase::Ready, is_forbidden);
        assert_eq!(sim.chat.agents.len(), if is_forbidden { 1 } else { 2 });
    }
}

#[test]
fn ends_claude_code_if_it_ignores_the_rules() {
    let look = json!({ "kind": "read", "title": "a" });
    let edit = json!({ "kind": "edit", "title": "a" });
    let command = json!({ "kind": "execute", "rawInput": { "command": "ls" } });
    for (bot, details, is_forbidden) in [
        (REVIEWER, &look, false),
        (REVIEWER, &edit, true),
        (REVIEWER, &command, true),
        // They may, but nobody has asked the app.
        (BUILDER, &edit, true),
        (BUILDER, &command, true),
    ] {
        let mut sim = Sim::new();
        sim.order_from_claude(bot);
        sim.tool("c1", "completed", details.clone());
        assert_eq!(sim.has_notice(Notice::RulesIgnored), is_forbidden);
        assert_eq!(sim.chat.phase == Phase::Ready, is_forbidden);
    }

    let mut sim = Sim::new();
    sim.order_from_claude(BUILDER);
    sim.edit("c1", "new.txt", "text");
    assert!(!sim.has_notice(Notice::RulesIgnored));
    assert_eq!(sim.chat.phase, Phase::Working);
}

/// The tools that need a switch: read, search, edit and run.
fn tools(sim: &Sim) -> [Value; 4] {
    let file = sim.dir.0.join("a.py");
    let place = json!([{ "path": file }]);
    [
        json!({ "kind": "read", "title": "a.py", "locations": place }),
        json!({ "kind": "search", "title": "x", "locations": place }),
        json!({ "kind": "edit", "title": "a.py", "locations": place }),
        json!({ "kind": "execute", "rawInput": { "command": "ls" } }),
    ]
}

/// Gives the builder a role of the user's own and lets it work.
fn with_switches(read: bool, edit: bool, run: bool) -> Sim {
    let mut sim = Sim::new();
    sim.change(BUILDER, |bot| {
        bot.role = Role::Custom;
        bot.job = "Look after the docs.".into();
        bot.may = Permissions { read, edit, run };
    });
    let prompt = sim.start();
    sim.say("m", "NEXT agent: the task");
    sim.finish(&prompt);
    let request = sim.sent("session/new");
    sim.reply(&request, session_with("s2", "nobebot-agent-2"));
    sim.session = "s2";
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("Look after the docs."));
    sim
}

#[test]
fn the_app_enforces_the_switches_of_a_custom_role() {
    for bits in 0..8 {
        let [read, edit, run] = [1, 2, 4].map(|bit| bits & bit != 0);
        let allowed = [read || edit, read || edit, edit, run];
        for (index, is_allowed) in allowed.into_iter().enumerate() {
            let label = format!("{read} {edit} {run}, tool {index}");
            // The engine asks: only what is switched on gets to the user.
            let mut sim = with_switches(read, edit, run);
            let mut call = tools(&sim)[index].clone();
            call["toolCallId"] = "c1".into();
            sim.receive(Message::Request {
                id: json!(7),
                method: "session/request_permission".into(),
                params: json!({
                    "sessionId": "s2",
                    "toolCall": call,
                    "options": [
                        { "optionId": "once", "kind": "allow_once" },
                        { "optionId": "reject", "kind": "reject_once" },
                    ],
                }),
            });
            assert_eq!(sim.chat.is_waiting(), is_allowed, "{label}");
            assert_eq!(sim.seen.borrow().calls, usize::from(is_allowed));
            if is_allowed {
                sim.nothing_sent();
            } else {
                let answer = sim.agents[&sim.run].try_recv().unwrap();
                assert_eq!(answer["id"], 7);
                assert_eq!(answer["result"]["outcome"]["optionId"], "reject");
            }
            assert_eq!(sim.chat.phase, Phase::Working);

            // The engine does it without asking.
            let mut sim = with_switches(read, edit, run);
            let call = tools(&sim)[index].clone();
            sim.tool("c1", "failed", call.clone());
            assert_eq!(sim.chat.phase, Phase::Working, "{label}");
            sim.tool("c1", "completed", call);
            assert_eq!(sim.has_notice(Notice::RulesIgnored), !is_allowed, "{label}");
            assert_eq!(sim.chat.agents.is_empty(), !is_allowed, "{label}");
        }
    }
}

#[test]
fn other_switches_start_with_new_rules() {
    let mut sim = with_switches(true, true, true);
    let is_known = |sim: &Sim| sim.chat.members.contains_key(&BUILDER);
    sim.change(BUILDER, |bot| bot.may.run = false);
    assert!(sim.chat.team.bot(BUILDER).unwrap().may.run, "it is working");
    sim.chat.handle(Input::Stop);
    sim.receive(Message::Response {
        id: sim.chat.pending.as_ref().unwrap().0,
        result: Ok(json!({ "stopReason": "cancelled" })),
    });
    assert!(is_known(&sim) && !sim.chat.agents.is_empty());

    // The others have read about the job.
    sim.change(BUILDER, |bot| bot.job = "Something else.".into());
    assert!(is_known(&sim) && sim.chat.agents.is_empty());
    sim.change(BUILDER, |bot| bot.may.run = false);
    assert!(!is_known(&sim));
}

#[test]
fn asks_before_a_project_can_run_programs() {
    let add = |sim: &Sim, name: &str| {
        let file = sim.dir.0.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{}").unwrap();
    };
    let folder = |sim: &mut Sim| {
        sim.chat.handle(Input::Load);
        sim.chat.update().unwrap().status.folder.unwrap()
    };
    for (first, second, engine) in [
        (
            ".agents/hooks.json",
            ".agents/mcp_config.json",
            Engine::Antigravity,
        ),
        (
            ".opencode/plugins/a.ts",
            ".opencode/plugins/b.ts",
            Engine::OpenCode,
        ),
    ] {
        let mut sim = Sim::new();
        add(&sim, first);
        sim.chat.handle(Input::RefreshFolder);
        let is_used = engine == Engine::OpenCode;
        assert_eq!(folder(&mut sim).ready, !is_used, "only if it is used");

        sim.change(REVIEWER, |bot| bot.engine = engine);
        assert!(!folder(&mut sim).ready);
        let shown = folder(&mut sim).programs[0].replace('\\', "/");
        assert!(shown.ends_with(first), "{shown}");
        assert!(!sim.chat.trust.allows(engine, &sim.dir.0));
        sim.chat.handle(Input::Send(None, "hello".into()));
        assert!(sim.seen.borrow().launches.is_empty());
        sim.agree(&sim.dir.0.clone());
        assert!(folder(&mut sim).ready);
        assert!(sim.chat.trust.allows(engine, &sim.dir.0));

        // The builder adds another one before anybody else starts.
        let prompt = sim.start();
        let prompt = sim.order(&prompt, BUILDER, "s2");
        add(&sim, second);
        sim.say("m", "Built.");
        sim.finish(&prompt);
        assert_eq!(sim.seen.borrow().launches.len(), 1);
        assert_eq!(sim.last_notice(), Some(Notice::NotTrusted));
        assert_eq!(folder(&mut sim).programs.len(), 1);
        assert_eq!(sim.chat.phase, Phase::Ready);

        // The report is not lost.
        sim.agree(&sim.dir.0.clone());
        sim.chat.handle(Input::Send(None, "go on".into()));
        let prompt = sim.sent("session/prompt");
        assert!(text(&prompt).starts_with("Report from builder:\n\nBuilt."));
        assert!(text(&prompt).ends_with("go on"));
    }
}

#[test]
fn a_new_bot_joins_the_conversation() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    // Not in the middle of the work.
    let bot = Bot::new(BotId(9), Role::Designer);
    sim.chat.handle(Input::SaveBot(bot.clone()));
    assert_eq!(sim.chat.team.bots.len(), 4);
    sim.finish(&prompt);

    sim.chat.handle(Input::SaveBot(bot));
    sim.chat.handle(Input::Send(None, "draw".into()));
    // The process needs the rules of the new bot. The conversation stays.
    sim.initialize();
    let request = sim.sent("session/resume");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("- designer: designs"));
    assert!(text(&prompt).ends_with("draw"));
    sim.say("m", "NEXT designer: a mug");
    sim.finish(&prompt);
    let request = sim.sent("session/new");
    sim.reply(&request, session_with("s2", "nobebot-designer-9"));
    sim.session = "s2";
    let prompt = sim.sent("session/prompt");
    let prompt = sim.report(&prompt, "Drawn.");
    sim.finish(&prompt);

    // The boss is told only once.
    sim.chat.handle(Input::Send(None, "thanks".into()));
    assert_eq!(text(&sim.sent("session/prompt")), "thanks");
}

#[test]
fn a_bot_that_is_gone_stays_in_the_conversation() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    let prompt = sim.order(&prompt, BUILDER, "s2");
    sim.chat.handle(Input::RemoveBot(BUILDER));
    assert!(sim.chat.team.bot(BUILDER).is_some(), "it is working");
    sim.chat.handle(Input::Stop);
    sim.finish(&prompt);

    sim.chat.handle(Input::RemoveBot(BUILDER));
    sim.chat.handle(Input::RemoveBot(BOSS));
    let status = sim.chat.update().unwrap().status;
    let ids = |bots: &[Bot]| bots.iter().map(|bot| bot.id).collect::<Vec<_>>();
    assert_eq!(ids(&status.bots), [BOSS, TESTER, REVIEWER]);
    assert_eq!(ids(&status.former), [BUILDER]);

    sim.session = "s1";
    sim.chat.handle(Input::Send(None, "go on".into()));
    sim.initialize();
    let request = sim.sent("session/resume");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("builder was interrupted"));
    sim.say("m", "NEXT builder: x");
    sim.finish(&prompt);
    assert!(text(&sim.sent("session/prompt")).contains("was not understood"));
}

#[test]
fn another_role_starts_with_its_own_rules() {
    for engine in Engine::ALL {
        let mut sim = Sim::new();
        let prompt = match engine {
            Engine::OpenCode => {
                let prompt = sim.start();
                sim.order(&prompt, BUILDER, "s2")
            }
            _ => sim.order_from(engine, BUILDER),
        };
        sim.chat.handle(Input::Stop);
        sim.finish(&prompt);
        sim.change(BUILDER, |bot| bot.role = Role::Reviewer);
        assert!(sim.chat.agents.is_empty(), "they know the old rules");
        assert!(!sim.chat.members.contains_key(&BUILDER));
        assert!(sim.chat.members.contains_key(&BOSS));
    }
}

#[test]
fn another_look_or_model_disturbs_nobody() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.finish(&prompt);
    sim.change(BUILDER, |bot| {
        bot.shape = crate::team::Shape::Cloud;
        bot.color = crate::team::Color::Pink;
        bot.model = Some("a/b".into());
    });
    sim.chat.handle(Input::Send(None, "more".into()));
    assert_eq!(text(&sim.sent("session/prompt")), "more");
}

const ALONE: Room = Some(TESTER);

impl Sim {
    /// The user writes to the tester alone, who has no session yet.
    #[track_caller]
    fn start_alone(&mut self, session_id: &'static str) -> Value {
        self.chat.handle(Input::Send(ALONE, "try it".into()));
        if self.agents.is_empty() {
            self.initialize();
        }
        let request = self.sent("session/new");
        self.reply(&request, session(session_id, TESTER));
        self.session = session_id;
        self.sent("session/prompt")
    }

    /// What the panel shows.
    fn show(&mut self, room: Room) -> Update {
        self.chat.handle(Input::Show(room));
        self.chat.update().unwrap()
    }
}

#[test]
fn a_bot_answers_the_user_in_a_chat_of_its_own() {
    let mut sim = Sim::new();
    let prompt = sim.start_alone("s2");
    assert_eq!(prompt["params"]["sessionId"], "s2");
    let first = text(&prompt);
    assert!(first.contains("You are a tester") && first.ends_with("\n\ntry it"));
    sim.say("m", "It works.\nNEXT builder: go on");
    sim.finish(&prompt);
    // Nobody else works, and the boss is not told.
    sim.nothing_sent();
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert_eq!(sim.chat.interrupted, None);

    let view = sim.show(None);
    assert!(view.items.is_empty() && view.status.reported.is_empty());
    let view = sim.show(ALONE);
    let answer = Item::Agent {
        bot: TESTER,
        text: "It works.\nNEXT builder: go on".into(),
    };
    assert_eq!((view.items.len(), &view.items[1]), (2, &answer));

    // It knows by now who it is.
    sim.chat.handle(Input::Send(ALONE, "again".into()));
    let prompt = sim.sent("session/prompt");
    assert_eq!(prompt["params"]["sessionId"], "s2");
    assert!(!text(&prompt).contains("You are a tester"));
}

#[test]
fn a_bot_has_one_memory_and_the_boss_hears_about_visits() {
    let mut sim = Sim::new();
    let prompt = sim.start_alone("s2");
    sim.finish(&prompt);

    sim.chat.handle(Input::Send(None, "hello".into()));
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    sim.session = "s1";
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("worked directly with: tester."));
    assert!(text(&prompt).ends_with("hello"));
    // The task goes to the same session.
    let prompt = sim.order_again(&prompt, TESTER, "s2");
    let prompt = sim.report(&prompt, "done");
    assert!(!text(&prompt).contains("worked directly"), "only once");
    sim.finish(&prompt);
    assert_eq!(sim.show(ALONE).items.len(), 1);
}

#[test]
fn work_goes_on_while_the_user_looks_at_another_chat() {
    let mut sim = Sim::new();
    let prompt = sim.start_tester();
    let view = sim.show(ALONE);
    assert_eq!(
        (view.status.talk, view.status.place, view.items.len()),
        (ALONE, None, 0)
    );
    sim.ask("rm a.txt");
    let view = sim.chat.update().unwrap();
    assert!(view.status.waiting && view.items.is_empty() && view.status.steps.is_empty());
    // A message to somebody else has to wait.
    sim.chat.handle(Input::Send(ALONE, "me too".into()));
    assert!(sim.show(ALONE).items.is_empty());

    sim.answer("once");
    sim.agents[&sim.run].try_recv().unwrap();
    let prompt = sim.report(&prompt, "done");
    sim.finish(&prompt);
    assert_eq!(sim.show(ALONE).status.news, [None]);
    let view = sim.show(None);
    assert!(view.status.news.is_empty());
    assert_eq!(view.status.reported, [TESTER]);
    assert!(view.items.len() > 3 && !view.status.steps.is_empty());
}

#[test]
fn the_boss_cannot_hand_out_tasks_in_its_own_chat() {
    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(Some(BOSS), "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("do not write a NEXT line"));
    sim.say("m", "Ok.\nNEXT tester: the task");
    sim.finish(&prompt);
    sim.nothing_sent();
    assert_eq!(sim.last_notice(), Some(Notice::OnlyInTeam));
    assert_eq!(sim.chat.phase, Phase::Ready);
}

#[test]
fn an_interrupted_task_is_still_news_after_talking_to_somebody_else() {
    let mut sim = Sim::new();
    let prompt = sim.start_tester();
    sim.chat.handle(Input::Stop);
    sim.sent("session/cancel");
    sim.reply(&prompt, json!({ "stopReason": "cancelled" }));

    sim.chat.handle(Input::Send(Some(BOSS), "why?".into()));
    let prompt = sim.sent("session/prompt");
    assert!(!text(&prompt).contains("was interrupted"));
    sim.session = "s1";
    sim.finish(&prompt);
    sim.chat.handle(Input::Send(None, "go on".into()));
    assert!(text(&sim.sent("session/prompt")).contains("tester was interrupted"));
}

#[test]
fn a_new_chat_with_a_bot_clears_its_memory() {
    let mut sim = Sim::new();
    let prompt = sim.start_alone("s2");
    sim.finish(&prompt);
    sim.chat.handle(Input::NewChat(ALONE));
    assert_eq!(sim.sent("session/close")["params"]["sessionId"], "s2");
    assert!(sim.show(ALONE).items.is_empty());
    let prompt = sim.start_alone("s3");
    assert!(text(&prompt).contains("You are a tester"));
    sim.finish(&prompt);

    // A new chat with the team leaves it alone, but not the boss.
    sim.chat.handle(Input::Send(Some(BOSS), "hello".into()));
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    sim.session = "s1";
    let prompt = sim.sent("session/prompt");
    sim.finish(&prompt);
    sim.chat.handle(Input::NewChat(None));
    assert_eq!(sim.sent("session/close")["params"]["sessionId"], "s1");
    sim.nothing_sent();
    assert_eq!(sim.show(ALONE).items.len(), 1);
    let items = sim.show(Some(BOSS)).items;
    let is_said = |item: &Item| {
        matches!(
            item,
            Item::Notice {
                code: Notice::NewMemory,
                ..
            }
        )
    };
    assert!(items.last().is_some_and(is_said));
    sim.chat.handle(Input::NewChat(Some(BOSS)));
    assert!(sim.show(Some(BOSS)).items.is_empty());
}

#[test]
fn the_chat_of_a_bot_ends_with_it() {
    let mut sim = Sim::new();
    let prompt = sim.start_alone("s2");
    sim.finish(&prompt);
    sim.chat.handle(Input::Show(ALONE));
    sim.chat.handle(Input::RemoveBot(TESTER));
    let view = sim.chat.update().unwrap();
    assert_eq!((view.status.talk, view.items.len()), (None, 0));
    assert!(view.status.former.is_empty(), "nobody mentions it");
    sim.chat.handle(Input::Show(ALONE));
    sim.chat.handle(Input::Send(ALONE, "hello?".into()));
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert_eq!(sim.chat.shown, None);
}

#[test]
fn another_folder_ends_all_chats() {
    let mut sim = Sim::new();
    let prompt = sim.start_alone("s2");
    sim.finish(&prompt);
    let other = TempDir::new();
    other.git_init();
    sim.chat.handle(Input::ChooseFolder(other.0.clone()));
    assert!(sim.show(ALONE).items.is_empty() && sim.show(None).items.is_empty());
    assert!(sim.chat.members.is_empty());
}

fn change(path: &str) -> Change {
    Change {
        path: path.into(),
        kind: ChangeKind::Changed,
        lines: Lines::Counted {
            added: 1,
            removed: 0,
        },
    }
}

#[test]
fn nobody_works_before_the_folder_is_remembered() {
    let mut sim = Sim::new();
    sim.is_slow = true;
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    sim.nothing_sent();
    assert_eq!(sim.seen.borrow().scans, [(0, false)]);
    sim.finish_scans();
    sim.sent("session/prompt");

    // Stopping works meanwhile as well, and nothing starts afterwards.
    let mut sim = Sim::new();
    sim.is_slow = true;
    sim.chat.handle(Input::Send(None, "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    sim.chat.handle(Input::Stop);
    assert_eq!(sim.chat.phase, Phase::Ready);
    sim.finish_scans();
    assert_eq!(sim.chat.phase, Phase::Ready);
    assert_eq!(sim.seen.borrow().launches.len(), 1);
}

#[test]
fn shows_what_changed_after_every_command() {
    let mut sim = Sim::new();
    let prompt = sim.start_tester();
    sim.files = Some(vec![change("a.txt"), change("b\u{202e}.txt")]);
    let input = json!({ "kind": "read", "locations": [{ "path": sim.dir.0.join("a.txt") }] });
    sim.tool("c0", "completed", input);
    assert!(sim.chat.changes.files.is_empty(), "reading changes nothing");
    let input = json!({ "kind": "execute", "rawInput": { "command": COMMAND } });
    sim.tool("c1", "completed", input);
    let view = sim.chat.update().unwrap().status.changes;
    assert_eq!((view.total, view.partial), (2, false));
    assert_eq!(view.files[1].path, "b<U+202E>.txt");

    // Only files from the list can be opened.
    let find = |sim: &mut Sim, path: &str| {
        let (sender, found) = std::sync::mpsc::channel();
        sim.chat.handle(Input::FindChange(path.into(), sender));
        found.recv().ok().map(|found| found.path)
    };
    assert_eq!(
        find(&mut sim, "b<U+202E>.txt"),
        Some("b\u{202e}.txt".into())
    );
    assert_eq!(find(&mut sim, "../secret"), None);

    // The chats share the folder, so only a new one of the team starts anew.
    let prompt = sim.report(&prompt, "done");
    sim.finish(&prompt);
    sim.chat.handle(Input::NewChat(ALONE));
    assert_eq!(sim.chat.changes.files.len(), 2);
    sim.chat.handle(Input::RefreshFolder);
    let late = sim.seen.borrow().scans[0].0;
    sim.chat.handle(Input::NewChat(None));
    let files = sim.look();
    sim.chat.handle(Input::Scanned(late, files));
    assert!(sim.chat.changes.files.is_empty());
    assert!(sim.chat.changes.before.is_none());
}

#[test]
fn changes_during_a_scan_are_not_missed() {
    let mut sim = Sim::new();
    sim.start_tester();
    sim.is_slow = true;
    for call in ["c1", "c2", "c3"] {
        let input = json!({ "kind": "execute", "rawInput": { "command": COMMAND } });
        sim.tool(call, "completed", input);
    }
    assert_eq!(sim.seen.borrow().scans.len(), 1, "one at a time");
    let scan = sim.seen.borrow_mut().scans.pop().unwrap().0;
    let found = sim.look();
    sim.chat.handle(Input::Scanned(scan, found));
    assert_eq!(sim.seen.borrow().scans.len(), 1, "and once more");
}

/// Whether the last request was answered at once, and how.
#[track_caller]
fn answered(sim: &Sim) -> Option<String> {
    let answer = sim.agents[&sim.run].try_recv().ok()?;
    let option = answer["result"]["outcome"]["optionId"].as_str();
    Some(option.unwrap_or("cancelled").to_owned())
}

fn kinds(sim: &Sim) -> Vec<String> {
    let options = sim.question().options.iter();
    options.map(|option| option.kind.clone()).collect()
}

/// How a question for permission was answered: at once, or not yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Passes,
    Waits,
    Refused,
}

impl Sim {
    /// Asks for permission, and lets the user refuse if that is up to them.
    #[track_caller]
    fn fate(&mut self, command: &str) -> Fate {
        self.ask(command);
        let fate = match answered(self).as_deref() {
            Some("once") => Fate::Passes,
            Some("reject") => Fate::Refused,
            None => Fate::Waits,
            other => panic!("{other:?}"),
        };
        assert_eq!(self.chat.is_waiting(), fate == Fate::Waits, "{command}");
        if fate == Fate::Waits {
            self.answer("reject");
            assert_eq!(answered(self).as_deref(), Some("reject"));
        }
        fate
    }

    /// OpenCode asks about anything else.
    #[cfg(unix)]
    fn ask_about(&mut self, name: &str, kind: &str, path: Option<&str>, input: Value) {
        let places = path.map(|path| json!({ "path": self.dir.0.join(path) }));
        let places: Vec<Value> = places.into_iter().collect();
        self.receive(Message::Request {
            id: json!(0),
            method: "session/request_permission".into(),
            params: json!({
                "sessionId": self.session,
                "toolCall": {
                    "toolCallId": "c1",
                    "name": name,
                    "kind": kind,
                    "locations": places,
                    "rawInput": input,
                },
                "options": [
                    { "optionId": "once", "kind": "allow_once" },
                    { "optionId": "reject", "kind": "reject_once" },
                ],
            }),
        });
    }

    fn set_access(&mut self, path: &str, access: Access) {
        let path = self.dir.0.join(path).components().collect::<PathBuf>();
        self.chat.trust.remember(&path);
        assert!(self.chat.trust.set_access(&path, access));
        self.chat.handle(Input::AccessChanged);
    }
}

#[cfg(unix)]
#[test]
fn only_what_is_not_usual_is_a_question() {
    let mut sim = Sim::new();
    sim.write("Makefile", "test:");
    sim.start_tester();
    assert!(!sim.chat.update().unwrap().status.unasked);
    let fates = [
        ("ls", Fate::Passes),
        ("make test", Fate::Passes),
        // The tester may not change files, but the user could still allow this.
        ("npm run x; rm x", Fate::Waits),
        ("curl https://example.com", Fate::Waits),
        ("sudo ls", Fate::Waits),
        ("git push", Fate::Waits),
        ("cat .env", Fate::Waits),
        ("cat ../x", Fate::Waits),
    ];
    for (command, fate) in fates {
        assert_eq!(sim.fate(command), fate, "{command}");
    }
    assert!(!sim.has_notice(Notice::Blocked) && !sim.has_notice(Notice::OldApproval));
}

#[cfg(unix)]
#[test]
fn without_questions_the_switches_still_hold() {
    for everywhere in [true, false] {
        let mut sim = Sim::new();
        sim.start_tester();
        assert_eq!(sim.fate("curl https://example.com"), Fate::Waits);
        if everywhere {
            sim.chat.trust.never_ask(true);
            sim.chat.handle(Input::AccessChanged);
        } else {
            sim.set_access("", Access::Unasked);
        }
        assert!(sim.chat.update().unwrap().status.unasked);
        assert_eq!(sim.chat.phase, Phase::Working, "nothing stops for it");
        for command in ["ls", "curl https://example.com", "cat .env", "sudo x"] {
            assert_eq!(sim.fate(command), Fate::Passes, "{command}");
        }
        assert_eq!(sim.fate("npm run x; rm x"), Fate::Refused);
        assert!(sim.has_notice(Notice::Blocked));
        // And back again, in the middle of the work.
        sim.chat.trust.never_ask(false);
        sim.set_access("", Access::Normal);
        assert_eq!(sim.fate("cat .env"), Fate::Waits);
        assert!(!sim.chat.update().unwrap().status.unasked);
    }
}

#[cfg(unix)]
#[test]
fn a_question_stays_when_the_user_stops_wanting_them() {
    let mut sim = Sim::new();
    sim.start_tester();
    sim.ask("curl https://example.com");
    assert_eq!(answered(&sim), None);
    sim.chat.trust.never_ask(true);
    sim.chat.handle(Input::AccessChanged);
    // It is neither an answer nor lost.
    assert_eq!(answered(&sim), None);
    assert!(sim.chat.is_waiting());
    sim.answer("reject");
    assert_eq!(answered(&sim).as_deref(), Some("reject"));
}

#[test]
fn nobody_starts_in_a_folder_without_access() {
    for path in ["", "inner", ".."] {
        let mut sim = Sim::new();
        std::fs::create_dir(sim.dir.0.join("inner")).unwrap();
        // The folder around it is shared with other tests, so it is only a block.
        let path = sim.dir.0.join(path);
        let path = path.canonicalize().unwrap();
        sim.chat.trust.never_ask(true);
        sim.chat.trust.remember(&path);
        sim.chat.trust.set_access(&path, Access::Closed);
        sim.chat.handle(Input::AccessChanged);
        sim.chat.handle(Input::Send(None, "hello".into()));
        assert!(sim.seen.borrow().launches.is_empty(), "{}", path.display());
        let status = sim.chat.update().unwrap().status;
        assert_eq!(status.folder.unwrap().access, Access::Closed);
    }
}

#[test]
fn closing_a_folder_stops_whoever_works_there() {
    for access in [Access::Closed, Access::ReadOnly] {
        let mut sim = Sim::new();
        sim.start_tester();
        sim.ask("curl https://example.com");
        assert_eq!(answered(&sim), None);
        sim.set_access("", access);
        // Nobody has allowed it.
        assert_eq!(answered(&sim).as_deref(), Some("cancelled"));
        assert!(!sim.chat.is_waiting() && !sim.chat.is_busy());
        assert!(sim.has_notice(Notice::Closed), "{access:?}");
        // What it still says does not matter.
        let count = sim.chat.talk.items.len();
        sim.say("late", "Done.");
        assert_eq!(sim.chat.talk.items.len(), count);
        let launches = sim.seen.borrow().launches.len();
        sim.chat.handle(Input::Send(None, "go on".into()));
        let may_start = access == Access::ReadOnly;
        assert_eq!(sim.seen.borrow().launches.len() > launches, may_start);
    }
}

#[test]
fn everybody_only_reads_where_the_user_says_so() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.say("m", "Ok.");
    sim.finish(&prompt);
    let may = |sim: &Sim| {
        let bots = sim.chat.team().bots.iter();
        bots.map(Bot::permissions).collect::<Vec<_>>()
    };
    let before = may(&sim);
    assert!(before.iter().any(|may| may.edit) && before.iter().any(|may| may.run));
    sim.chat.trust.never_ask(true);
    sim.set_access("", Access::ReadOnly);
    for (may, before) in may(&sim).iter().zip(&before) {
        assert!(!may.edit && !may.run);
        assert_eq!(may.read, before.read, "it only gets less");
    }
    // The rules of the old session were others.
    sim.chat.handle(Input::Send(None, "go on".into()));
    sim.initialize();
    sim.sent("session/new");
    // The user has changed nothing about the bots.
    assert!(sim.seen.borrow().saved.iter().all(|team| {
        let mut bots = team.bots.iter();
        !bots.any(|bot| bot.only_reads)
    }));

    let mut sim = Sim::new();
    sim.set_access("", Access::ReadOnly);
    sim.start_tester();
    assert_eq!(sim.fate("ls"), Fate::Refused);
    sim.ask_to_edit("c2", "a.txt");
    assert_eq!(answered(&sim).as_deref(), Some("reject"));
    sim.restart();
    assert!(sim.chat.team().bots.iter().all(|bot| bot.only_reads));
    sim.set_access("", Access::Normal);
    assert_eq!(may(&sim), before);
}

#[cfg(unix)]
#[test]
fn a_closed_folder_elsewhere_is_out_of_reach() {
    let other = TempDir::new();
    other.git_init();
    std::fs::write(other.0.join("a.txt"), "x").unwrap();
    let file = other.0.join("a.txt").display().to_string();
    let read = format!("cat {file}");
    let mut sim = Sim::new();
    sim.start_tester();
    assert_eq!(sim.fate(&read), Fate::Waits);
    sim.chat.trust.never_ask(true);
    assert_eq!(sim.fate(&read), Fate::Passes);
    sim.set_access(&other.0.display().to_string(), Access::Closed);
    assert!(sim.chat.is_busy(), "it is not the folder of the team");
    assert_eq!(sim.fate(&read), Fate::Refused);
    sim.ask_about("read", "read", Some(&file), json!({}));
    assert_eq!(answered(&sim).as_deref(), Some("reject"));
    let code = format!("await tools.shell({{ command: '{read}' }})");
    sim.ask_about("execute", "other", None, json!({ "code": code }));
    assert_eq!(answered(&sim).as_deref(), Some("reject"));
}

/// These are the questions of OpenCode 2.6.7.
#[cfg(unix)]
#[test]
fn opencode_asks_more_than_the_user_has_to_know() {
    let mut sim = Sim::new();
    sim.write("a.txt", "x");
    sim.start_tester();
    let passes = |sim: &mut Sim, name: &str, kind: &str, path: Option<&str>, input: Value| {
        sim.ask_about(name, kind, path, input);
        let passes = answered(sim).as_deref() == Some("once");
        if !passes {
            sim.answer("reject");
            answered(sim);
        }
        passes
    };
    let text = json!({ "pattern": "x" });
    assert!(passes(&mut sim, "grep", "search", None, text.clone()));
    assert!(passes(
        &mut sim,
        "read",
        "read",
        Some(".env.example"),
        json!({})
    ));
    assert!(!passes(&mut sim, "read", "read", Some(".env"), json!({})));
    assert!(!passes(&mut sim, "read", "read", Some("../x"), json!({})));
    let code = json!({ "code": "await tools.shell({ command: 'ls' })" });
    assert!(!passes(&mut sim, "execute", "other", None, code));
    assert!(!passes(
        &mut sim,
        "websearch",
        "other",
        None,
        json!({ "query": "x" })
    ));
    let page = json!({ "url": "https://docs.rs/serde" });
    assert!(!passes(&mut sim, "webfetch", "fetch", None, page.clone()));
    // It would show what is in the file.
    sim.write("server.key", "x");
    assert!(!passes(&mut sim, "grep", "search", None, text.clone()));
    sim.chat.trust.never_ask(true);
    assert!(passes(&mut sim, "grep", "search", None, text));
    assert!(passes(&mut sim, "webfetch", "fetch", None, page));
}

#[test]
fn deleting_a_file_is_a_question() {
    let mut sim = Sim::new();
    sim.write("a.txt", "old");
    start_builder(&mut sim);
    let ask = |sim: &mut Sim, old: Value, new: &str| {
        let path = sim.dir.0.join("a.txt");
        sim.receive(Message::Request {
            id: json!(0),
            method: "session/request_permission".into(),
            params: json!({
                "sessionId": "s2",
                "toolCall": {
                    "toolCallId": "c1",
                    "name": "patch",
                    "kind": "edit",
                    "locations": [{ "path": path }],
                    "rawInput": { "patchText": "*** Delete File: a.txt" },
                    "content": [{ "type": "diff", "path": path, "oldText": old, "newText": new }],
                },
                "options": [
                    { "optionId": "once", "kind": "allow_once" },
                    { "optionId": "reject", "kind": "reject_once" },
                ],
            }),
        });
        answered(sim)
    };
    assert_eq!(ask(&mut sim, json!("old"), "new").as_deref(), Some("once"));
    assert_eq!(ask(&mut sim, json!(null), "").as_deref(), Some("once"));
    assert_eq!(ask(&mut sim, json!("old"), ""), None);
    sim.answer("reject");
    answered(&sim);
    sim.chat.trust.never_ask(true);
    assert_eq!(ask(&mut sim, json!("old"), "").as_deref(), Some("once"));
}

/// Not every engine can ask about it.
#[test]
fn says_when_a_bot_has_opened_a_secret_without_a_question() {
    let mut sim = Sim::new();
    sim.start_tester();
    let read = |sim: &mut Sim, call: &str, path: &str| {
        let place = json!([{ "path": sim.dir.0.join(path) }]);
        let details = json!({ "kind": "read", "name": "read", "locations": place });
        sim.tool(call, "completed", details);
    };
    read(&mut sim, "c1", "a.txt");
    assert!(!sim.has_notice(Notice::Unasked));
    read(&mut sim, "c2", ".env");
    assert_eq!(sim.last_notice(), Some(Notice::Unasked));
    let count = sim.chat.talk.items.len();
    read(&mut sim, "c3", ".env");
    assert_eq!(sim.last_notice(), Some(Notice::Unasked));
    assert!(sim.chat.talk.items.len() <= count + 1, "once is enough");
}

#[cfg(unix)]
#[test]
fn always_means_exactly_this_command_in_this_folder() {
    let mut sim = Sim::new();
    std::fs::write(sim.dir.0.join("package.json"), "{}").unwrap();
    std::fs::create_dir(sim.dir.0.join("src")).unwrap();
    sim.start_tester();
    sim.ask("npm run deploy");
    assert_eq!(kinds(&sim), ["allow_once", "allow_always", "reject_once"]);
    // The dock may not do that, whatever its page asks for.
    let question = sim.question().id;
    sim.chat.handle(Input::Answer {
        question,
        choice: ALWAYS.into(),
        only_once: true,
    });
    assert_eq!((answered(&sim), &sim.question().answer), (None, &None));
    sim.answer(ALWAYS);
    // OpenCode would allow much more, so it does not get to know.
    assert_eq!(answered(&sim).as_deref(), Some("once"));
    assert_eq!(sim.question().answer.as_deref(), Some("allow_always"));
    let saved = sim.seen.borrow().saved.last().unwrap().allowed.clone();
    assert_eq!(saved[0].command, "npm run deploy");
    assert_eq!(saved[0].place, sim.dir.0);

    sim.ask("npm run deploy");
    assert_eq!(answered(&sim).as_deref(), Some("once"));
    for other in ["npm run deploy2", "npm run deploy ", "npm run deploy; rm x"] {
        sim.ask(other);
        assert_eq!(answered(&sim), None, "{other}");
        sim.answer("reject");
        answered(&sim);
    }

    // Now it could do something else.
    std::fs::write(sim.dir.0.join("package.json"), "{ }").unwrap();
    sim.ask("npm run deploy");
    assert_eq!(answered(&sim), None);
    assert_eq!(kinds(&sim), ["allow_once", "reject_once"]);
    sim.answer("reject");
    answered(&sim);
    std::fs::write(sim.dir.0.join("package.json"), "{}").unwrap();

    let shown = sim.chat.update().unwrap().status.allowed;
    assert_eq!(shown.len(), 1);
    let AllowedView {
        command,
        place,
        here,
    } = shown[0].clone();
    assert!(here);
    sim.chat.handle(Input::Forget { command, place });
    assert_eq!(sim.seen.borrow().saved.last().unwrap().allowed, []);
    sim.ask("npm run deploy");
    assert_eq!(answered(&sim), None);
}

#[test]
fn always_is_not_offered_for_programs_that_can_do_anything() {
    let mut sim = Sim::new();
    sim.start_tester();
    for command in [
        "python3 a.py",
        "node a.js",
        "sh a.sh",
        "sudo x",
        "rm x",
        "git push",
    ] {
        sim.ask(command);
        assert_eq!(kinds(&sim), ["allow_once", "reject_once"], "{command}");
        sim.answer("reject");
    }
}

#[cfg(unix)]
#[test]
fn asks_about_commands_in_the_background() {
    let mut sim = Sim::new();
    sim.start_tester();
    let call = json!({
        "toolCallId": "c9",
        "kind": "execute",
        "locations": [{ "path": sim.dir.0 }],
        "rawInput": { "command": "ls", "background": true },
    });
    let options = json!([{ "optionId": "once", "kind": "allow_once" }]);
    sim.receive(Message::Request {
        id: json!(0),
        method: "session/request_permission".into(),
        params: json!({ "sessionId": "s2", "toolCall": call, "options": options }),
    });
    assert_eq!(answered(&sim), None);
    assert_eq!(kinds(&sim), ["allow_once"]);
}

#[test]
fn says_when_opencode_did_not_ask() {
    let mut sim = Sim::new();
    sim.start_tester();
    let command = json!({ "kind": "execute", "rawInput": { "command": "python3 a.py" } });
    sim.tool("c1", "completed", command.clone());
    assert_eq!(sim.last_notice(), Some(Notice::OldApproval));
    let count = sim.chat.talk.items.len();
    sim.tool("c2", "completed", command);
    assert_eq!(sim.chat.talk.items.len(), count, "once is enough");
    assert_eq!(sim.chat.phase, Phase::Working);
}

/// The user sends a message, and the builder gets the task.
#[track_caller]
fn start_builder(sim: &mut Sim) -> Value {
    let prompt = sim.start();
    sim.order(&prompt, BUILDER, "s2")
}

#[track_caller]
fn finish_job(sim: &mut Sim, prompt: &Value) {
    let prompt = sim.report(prompt, "done");
    sim.say("m", "Ready.");
    sim.finish(&prompt);
    assert_eq!(sim.chat.phase, Phase::Ready);
}

#[test]
fn takes_back_what_the_bots_wrote_but_not_what_the_user_did() {
    let mut sim = Sim::new();
    for path in ["edited.txt", "mine.txt", "removed.txt"] {
        sim.write(path, "old");
    }
    let prompt = start_builder(&mut sim);
    sim.edit("c1", "edited.txt", "bot");
    // While the bot works, but not in a file of the bot.
    sim.write("mine.txt", "user");
    sim.edit("c2", "new.txt", "bot");
    sim.ask("rm removed.txt");
    if sim.chat.permissions.len() == 1 {
        sim.answer("once");
    }
    assert_eq!(answered(&sim).as_deref(), Some("once"));
    std::fs::remove_file(sim.dir.0.join("removed.txt")).unwrap();
    sim.tool("c1", "completed", json!({}));
    assert!(sim.plan(None).is_none(), "somebody works");
    finish_job(&mut sim, &prompt);

    let changes = sim.chat.update().unwrap().status.changes;
    let shown = changes.files.iter();
    let shown: Vec<_> = shown.map(|file| (file.path.as_str(), file.undo)).collect();
    let expected = [
        ("edited.txt", true),
        ("mine.txt", false),
        ("new.txt", true),
        ("removed.txt", true),
    ];
    assert_eq!(shown, expected);
    assert_eq!(changes.last_task.as_deref(), Some("hello"));

    let plan = sim.plan(None).unwrap();
    let during = |path: &str| {
        let mut files = plan.files.iter();
        files.find(|file| file.path == path).unwrap().during.clone()
    };
    assert_eq!(plan.files.len(), 3);
    assert_eq!(during("new.txt"), None);
    assert_eq!(during("removed.txt").as_deref(), Some("rm removed.txt"));
    let report = sim.undo(plan.id, false).unwrap();
    assert_eq!(report.done, ["edited.txt", "new.txt", "removed.txt"]);
    assert_eq!(sim.read("edited.txt").as_deref(), Some("old"));
    assert_eq!(sim.read("new.txt"), None);
    assert_eq!(sim.read("removed.txt").as_deref(), Some("old"));
    assert_eq!(sim.read("mine.txt").as_deref(), Some("user"));
    let changes = sim.chat.update().unwrap().status.changes;
    assert_eq!((changes.total, changes.last_task), (1, None));
    assert!(sim.undo(plan.id, false).is_none(), "only once");

    // The bots have to know.
    sim.chat.handle(Input::Send(None, "go on".into()));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("undone changes of the team in these files: edited.txt, new"));
    assert!(text(&prompt).ends_with("go on"));
}

#[test]
fn asks_about_files_that_changed_after_the_bots() {
    let mut sim = Sim::new();
    sim.write("a.txt", "old");
    let prompt = start_builder(&mut sim);
    sim.edit("c1", "a.txt", "bot");
    finish_job(&mut sim, &prompt);
    sim.write("a.txt", "user");
    let plan = sim.plan(Some("a.txt")).unwrap();
    assert_eq!(plan.files[0].obstacle, Some(Obstacle::ChangedSince));
    assert!(sim.undo(plan.id, false).unwrap().done.is_empty());
    assert_eq!(sim.read("a.txt").as_deref(), Some("user"));

    let old = sim.plan(Some("a.txt")).unwrap();
    let plan = sim.plan(Some("a.txt")).unwrap();
    assert!(sim.undo(old.id, true).is_none(), "another question");
    let plan = sim.plan(Some("a.txt")).unwrap_or(plan);
    assert_eq!(sim.undo(plan.id, true).unwrap().done, ["a.txt"]);
    assert_eq!(sim.read("a.txt").as_deref(), Some("old"));
    assert!(sim.plan(Some("../a.txt")).is_none());
}

/// Between two messages, everything is from the user.
#[test]
fn does_not_take_the_work_of_the_user_for_that_of_a_command() {
    let mut sim = Sim::new();
    let prompt = sim.start_tester();
    let prompt = sim.report(&prompt, "done");
    sim.finish(&prompt);
    sim.write("mine.txt", "user");
    sim.chat.handle(Input::Send(None, "again".into()));
    sim.finish_scans();
    let prompt = sim.sent("session/prompt");
    sim.session = "s1";
    sim.order_again(&prompt, TESTER, "s2");
    sim.write("also mine.txt", "user");
    sim.is_slow = true;
    sim.ask(COMMAND);
    if !sim.chat.permissions.is_empty() {
        sim.answer("once");
    }
    assert_eq!(answered(&sim), None, "the folder is not known yet");
    sim.finish_scans();
    assert_eq!(answered(&sim).as_deref(), Some("once"));
    sim.is_slow = false;
    sim.write("cache.txt", "bot");
    sim.tool("c1", "completed", json!({}));
    sim.chat.handle(Input::Stop);
    sim.receive(Message::Notification {
        method: "nothing".into(),
        params: json!({}),
    });
    let has = |path: &str| sim.chat.changes.ledger.has(Path::new(path));
    assert!(has("cache.txt") && !has("mine.txt") && !has("also mine.txt"));
}

#[test]
fn nothing_starts_after_stop_while_the_folder_is_read() {
    let mut sim = Sim::new();
    sim.start_tester();
    sim.is_slow = true;
    sim.ask(COMMAND);
    if !sim.chat.permissions.is_empty() {
        sim.answer("once");
    }
    sim.chat.handle(Input::Stop);
    let answer = sim.agents[&sim.run].try_recv().unwrap();
    assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
    sim.sent("session/cancel");
    sim.finish_scans();
    sim.nothing_sent();
}

/// An edit that did not happen says nothing about the file.
#[test]
fn a_failed_or_refused_edit_changes_nothing() {
    let mut sim = Sim::new();
    sim.write("a.txt", "old");
    sim.write(".env", "KEY=1");
    start_builder(&mut sim);
    let place = |sim: &Sim, path: &str| json!([{ "path": sim.dir.0.join(path) }]);
    let input = json!({ "name": "edit", "kind": "edit", "locations": place(&sim, "a.txt") });
    sim.tool("c1", "in_progress", input);
    sim.write("a.txt", "user");
    sim.tool("c1", "failed", json!({}));
    assert!(!sim.chat.changes.ledger.has(Path::new("a.txt")));

    let input = json!({ "name": "write", "kind": "edit", "locations": place(&sim, ".env") });
    sim.tool("c2", "in_progress", input);
    sim.ask_to_edit("c2", ".env");
    assert_eq!(answered(&sim), None, "secrets need the user");
    sim.write(".env", "KEY=22");
    sim.answer("reject");
    sim.tool("c2", "failed", json!({}));
    assert!(!sim.chat.changes.ledger.has(Path::new(".env")));
}

#[test]
fn a_restart_goes_on_with_the_same_sessions() {
    let mut sim = Sim::new();
    let prompt = sim.start_alone("s2");
    sim.say("m", "Hello from the reviewer");
    sim.finish(&prompt);
    sim.chat
        .handle(Input::Send(None, "Fix the start page\nplease".into()));
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    sim.session = "s1";
    sim.say("m", "Done.");
    sim.finish(&prompt);
    sim.chat.handle(Input::Name("My tab".into()));
    let before = [None, ALONE].map(|room| sim.chat.talk_in(room).unwrap().items.clone());
    assert_eq!(sim.chat.title(), "Fix the start page");
    sim.restart();
    let after = [None, ALONE].map(|room| sim.chat.talk_in(room).unwrap().items.clone());
    assert_eq!(before, after);
    assert_eq!(sim.chat.summary().name, "My tab");
    assert_eq!(sim.chat.lines[&BOSS], "Done.");
    assert_eq!(sim.chat.phase, Phase::Ready);

    // The boss still knows the team, and what it has not seen.
    sim.chat.handle(Input::Send(None, "more".into()));
    sim.initialize();
    let request = sim.sent("session/resume");
    assert_eq!(request["params"]["sessionId"], "s1");
    sim.reply(&request, session("s1", BOSS));
    assert_eq!(text(&sim.sent("session/prompt")), "more");
}

#[test]
fn a_restart_in_the_middle_says_so() {
    let mut sim = Sim::new();
    sim.start_tester();
    sim.ask("npm run deploy");
    let before = sim.chat.last_question;
    sim.restart();
    assert_eq!(sim.last_notice(), Some(Notice::Stopped));
    assert_eq!(sim.question().answer.as_deref(), Some("cancelled"));
    assert_eq!(sim.chat.last_question, before);
    assert_eq!(sim.chat.interrupted, Some(TESTER));
    assert!(!sim.chat.is_busy() && !sim.chat.is_waiting());
}

#[test]
fn what_is_saved_contains_no_keys() {
    let mut sim = Sim::new();
    let key = format!("sk-{}", "a1B2".repeat(8));
    sim.chat
        .handle(Input::Send(None, format!("Use the key {key} please")));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BOSS));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains(&key), "the bot needs it");
    let prompt = sim.order(&prompt, TESTER, "s2");
    sim.ask(&format!("API_KEY={key} npm test"));
    // It would have to be written down to remember it.
    assert_eq!(kinds(&sim), ["allow_once", "reject_once"]);
    sim.say("m", &format!("It is {key}."));
    sim.finish(&prompt);
    sim.chat.is_unsaved = true;
    let json = serde_json::to_string(&sim.chat.save().unwrap()).unwrap();
    assert!(!json.contains(&key), "{json}");
    assert!(json.contains("Use the key •••"));
    assert!(sim.chat.save().is_none(), "nothing is new");
}

#[test]
fn an_engine_that_has_forgotten_the_session_gets_a_new_one() {
    // Claude Code only says so when it should work.
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.reply_error(&prompt, FORGOTTEN);
    assert_eq!(sim.last_notice(), Some(Notice::Forgotten));
    sim.chat.handle(Input::Send(None, "again".into()));
    sim.initialize();
    sim.sent("session/new");

    // The others need no memory.
    let mut sim = Sim::new();
    let prompt = sim.start();
    let prompt = sim.order(&prompt, BUILDER, "s2");
    let task = text(&prompt).to_owned();
    sim.reply_error(&prompt, FORGOTTEN);
    let request = sim.sent("session/new");
    sim.reply(&request, session("s3", BUILDER));
    let prompt = sim.sent("session/prompt");
    assert_eq!(text(&prompt), task);
}

#[test]
fn the_engine_does_not_take_a_message_for_a_command() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.finish(&prompt);
    sim.chat
        .handle(Input::Send(None, " /goal finish it all".into()));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).starts_with('['));
    assert!(text(&prompt).ends_with("/goal finish it all"));
    let item = sim.chat.talk.items.last();
    assert!(matches!(item, Some(Item::User { text, .. }) if text == "/goal finish it all"));
}

#[test]
fn shortens_the_memory_without_touching_the_last_task() {
    let mut sim = Sim::new();
    sim.chat.handle(Input::Compact(None));
    assert_eq!(sim.last_notice(), Some(Notice::NotCompacted));
    assert!(!sim.chat.is_busy(), "there is no memory yet");

    let prompt = sim.start();
    sim.finish(&prompt);
    let steps = sim.chat.talk.steps.len();
    let task = sim.chat.changes.ledger.last_task().map(str::to_owned);
    sim.chat.handle(Input::Compact(None));
    let prompt = sim.sent("session/prompt");
    assert_eq!(text(&prompt), "/compact");
    // Nothing else happens meanwhile.
    sim.chat.handle(Input::Send(None, "too early".into()));
    let session = prompt["params"]["sessionId"].clone();
    let update = |update: Value| Message::Notification {
        method: "session/update".into(),
        params: json!({ "sessionId": session, "update": update }),
    };
    let run = sim.chat.run;
    let summary = json!({ "sessionUpdate": "agent_message_chunk", "messageId": "m",
        "content": { "type": "text", "text": "a summary" } });
    sim.chat.handle(Input::Message(run, update(summary)));
    for status in ["started", "completed"] {
        let info = json!({ "sessionUpdate": "session_info_update",
            "_meta": { "opencode/compaction": { "status": status } } });
        sim.chat.handle(Input::Message(run, update(info)));
    }
    sim.reply(&prompt, json!({ "stopReason": "end_turn" }));
    assert_eq!(sim.last_notice(), Some(Notice::Compacted));
    let items = format!("{:?}", sim.chat.talk.items);
    assert!(!items.contains("a summary") && !items.contains("too early"));
    assert_eq!(sim.chat.talk.steps.len(), steps);
    assert_eq!(sim.chat.changes.ledger.last_task(), task.as_deref());

    // The summary may have lost who is in the team.
    sim.chat.handle(Input::Send(None, "next".into()));
    let prompt = sim.sent("session/prompt");
    assert!(text(&prompt).contains("next") && text(&prompt).contains("team"));
    sim.finish(&prompt);

    // OpenCode answers in the same way when it did not work.
    sim.chat.handle(Input::Compact(None));
    let prompt = sim.sent("session/prompt");
    sim.reply(&prompt, json!({ "stopReason": "end_turn" }));
    assert_eq!(sim.last_notice(), Some(Notice::NotCompacted));
}

#[test]
fn tells_the_user_how_it_ended() {
    let told = |answer: &str, result: Value| {
        let mut sim = Sim::new();
        let prompt = sim.start();
        sim.say("m", answer);
        sim.reply(&prompt, result);
        let news = std::mem::take(&mut sim.seen.borrow_mut().news);
        news.into_iter().map(|(news, _)| news).collect::<Vec<_>>()
    };
    let end = || json!({ "stopReason": "end_turn" });
    assert_eq!(told("Done.", end()), [News::Done]);
    assert_eq!(told("Why? Look.\n\nWhich one?", end()), [News::Question]);
    let refused = json!({ "stopReason": "refusal" });
    assert_eq!(told("", refused), [News::Failed]);
    let stopped = json!({ "stopReason": "cancelled" });
    assert_eq!(told("Wait?", stopped), [], "the user knows");
}

#[test]
fn tells_the_user_who_needs_a_permission() {
    let mut sim = Sim::new();
    sim.start_tester();
    assert!(sim.seen.borrow().news.is_empty(), "the boss goes on");
    sim.ask(COMMAND);
    assert_eq!(sim.seen.borrow().news, [(News::Permission, TESTER)]);
}

#[test]
fn counts_messages_turns_and_what_the_engine_reports() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    sim.chat.member().options = json!([{
        "id": "model", "currentValue": "m1",
        "options": [{ "value": "m1", "name": "Model One" }],
    }]);
    let usage = json!({ "inputTokens": 8, "cachedReadTokens": 2, "outputTokens": 4 });
    sim.say("m", "NEXT Tester: the task");
    let result = json!({ "stopReason": "end_turn", "usage": usage });
    sim.reply(&prompt, result);
    let request = sim.sent("session/new");
    sim.reply(&request, session("s2", TESTER));
    let prompt = sim.sent("session/prompt");
    sim.reply(&prompt, json!({ "stopReason": "cancelled" }));

    let seen = sim.seen.borrow();
    let [message, tokens, boss, tester] = &seen.facts[..] else {
        panic!("{:?}", seen.facts);
    };
    assert_eq!(*message, Fact::Message);
    let expected = Tokens {
        input: 8,
        cached: 2,
        written: 0,
        output: 4,
    };
    let expected = Fact::Tokens {
        engine: Engine::OpenCode,
        tokens: expected,
    };
    assert_eq!(*tokens, expected);
    let of = |fact: &Fact| match fact {
        Fact::Turn { bot, model } => (bot.id, model.as_ref().map(|model| model.name.clone())),
        _ => panic!("{fact:?}"),
    };
    assert_eq!(of(boss), (BOSS, Some("Model One".into())));
    assert_eq!(of(tester), (TESTER, None));
}

#[test]
fn an_adapter_gets_back_what_it_has_counted() {
    let mut sim = Sim::new();
    let prompt = sim.start();
    // From here on, nobody asks for another engine.
    let engine = sim.play_with(Engine::Claude);
    let used = json!({
        "usage": { "inputTokens": 1000, "outputTokens": 10 },
        "_meta": { "nobebot": { "spent": { "tokens": 85 } } },
    });
    // The user pays for a turn that fails, too.
    let id = prompt["id"].as_u64().unwrap();
    let result = acp::answer(Err(problem(-32603, "no")), used);
    sim.receive(Message::Response { id, result });
    sim.play_with(engine);
    let is_counted =
        |fact: &Fact| matches!(fact, Fact::Tokens { tokens, .. } if tokens.sum() == 1010);
    assert!(sim.seen.borrow().facts.iter().any(is_counted));

    sim.restart();
    sim.chat.team.bots[0].engine = Engine::Claude;
    sim.chat.handle(Input::Send(None, "more".into()));
    sim.launch();
    let request = sim.sent("initialize");
    let info = json!({ "name": "Claude Code", "version": "2.1.357" });
    sim.reply(&request, json!({ "protocolVersion": 1, "agentInfo": info }));
    let params = &sim.sent("session/resume")["params"];
    let expected = json!({ "nobebot": { "spent": { "tokens": 85 } } });
    assert_eq!(
        (&params["sessionId"], &params["_meta"]),
        (&json!("s1"), &expected)
    );
}

fn entries(page: &DockPage) -> Vec<(What, &str)> {
    let entries = page.entries.iter();
    entries
        .map(|entry| (entry.what, entry.target.as_str()))
        .collect()
}

#[test]
fn the_dock_asks_with_the_same_question_as_the_panel() {
    let mut sim = Sim::new();
    let prompt = sim.start_tester();
    let page = sim.chat.page(TESTER);
    assert_eq!((page.mood, page.task.as_str()), (Mood::Working, "the task"));
    assert_eq!(sim.chat.page(BOSS).awaits, Some(TESTER));

    let command = "rm a.txt\necho done";
    sim.ask(command);
    let page = sim.chat.page(TESTER);
    assert_eq!(page.mood, Mood::Waiting);
    let question = page.question.clone().unwrap();
    assert_eq!(&question, sim.question());
    assert_eq!(question.target, command, "all of it");
    assert_eq!(sim.chat.page(BUILDER).question, None);
    let task = (What::Event(Event::Task), "the task");
    let asked = (What::Event(Event::Asked), "rm a.txt");
    assert_eq!(entries(&page), [task, asked]);

    sim.answer("once");
    sim.agents[&sim.run].try_recv().unwrap();
    let page = sim.chat.page(TESTER);
    assert_eq!((page.mood, page.question.as_ref()), (Mood::Working, None));
    let ran = (What::Step(StepKind::Run), "rm a.txt");
    assert_eq!(entries(&page), [task, asked, ran]);
    assert_eq!(page.step, Some((StepKind::Run, command.to_owned())));

    sim.tool("c1", "completed", json!({}));
    let prompt = sim.report(&prompt, "Passed.");
    let page = sim.chat.page(TESTER);
    assert_eq!(page.mood, Mood::Free, "the boss works now");
    assert_eq!(page.entries.last().unwrap().what, What::Event(Event::Done));
    sim.say("m", "**All** is fine.");
    sim.finish(&prompt);
    let page = sim.chat.page(BOSS);
    assert_eq!(
        (page.mood, page.said.as_str()),
        (Mood::Done, "All is fine.")
    );
    sim.chat.seen();
    assert_eq!(sim.chat.page(BOSS).mood, Mood::Free);
}

#[test]
fn a_question_in_the_dock_stays_until_it_is_answered() {
    let mut sim = Sim::new();
    sim.chat.handle(Input::Send(Some(BUILDER), "hello".into()));
    sim.initialize();
    let request = sim.sent("session/new");
    sim.reply(&request, session("s1", BUILDER));
    let prompt = sim.sent("session/prompt");
    sim.say("m", "Which color?");
    sim.finish(&prompt);
    sim.chat.seen();
    let page = sim.chat.page(BUILDER);
    assert_eq!((page.mood, page.talk), (Mood::Waiting, Some(BUILDER)));
    assert_eq!(page.said, "Which color?");
    assert_eq!(page.question, None, "it is not about a permission");
    sim.chat.handle(Input::Send(Some(BUILDER), "red".into()));
    assert_eq!(sim.chat.page(BUILDER).mood, Mood::Working);
}

#[test]
fn progress_is_only_what_the_bot_has_counted() {
    let mut sim = Sim::new();
    sim.start();
    let list = |states: [&str; 3]| -> Value {
        let entries = states.iter().map(|status| json!({ "status": status }));
        entries.collect()
    };
    sim.say("m", "Step 2 of 10");
    assert_eq!(sim.chat.page(BOSS).progress, None);
    let entries = list(["completed", "in_progress", "pending"]);
    sim.tell(json!({ "sessionUpdate": "plan", "entries": entries }));
    let progress = |done| Some(Progress { done, total: 3 });
    assert_eq!(sim.chat.page(BOSS).progress, progress(1));
    let todos = list(["completed", "completed", "in_progress"]);
    let call = json!({ "name": "todowrite", "kind": "other", "rawInput": { "todos": todos } });
    sim.tool("t1", "in_progress", call);
    assert_eq!(sim.chat.page(BOSS).progress, progress(2));
    assert_eq!(sim.chat.page(BUILDER).progress, None);
}

#[test]
fn the_dock_shows_no_secrets() {
    let mut sim = Sim::new();
    let secret = "sk-proj-abcdefghijklmnopqrstuvwxyz0123456789";
    let task = format!("Use {secret}");
    sim.chat.handle(Input::Send(None, task));
    let page = sim.chat.page(BOSS);
    assert!(!page.task.is_empty() && !page.task.contains("abcdef"));
    assert!(!page.entries[0].target.contains("abcdef"));
}

fn kit(name: &str, body: Body) -> Kit {
    let given = Given {
        name: name.into(),
        description: format!("About {name}"),
        body,
    };
    Kit {
        skills: vec![given],
        ..Kit::default()
    }
}

/// What the bot gets to read.
fn words(prompt: &Value) -> &str {
    prompt["params"]["prompt"][0]["text"].as_str().unwrap()
}

#[test]
fn a_bot_hears_about_its_own_skills_until_they_change() {
    let mut sim = Sim::new();
    let give = |sim: &Sim, bot, kit| sim.seen.borrow_mut().kits.insert(bot, kit);
    give(
        &sim,
        TESTER,
        kit("latte", Body::Folder("/skills/1.1".into())),
    );
    let boss = sim.start();
    // The boss only knows what they are called.
    let text = words(&boss);
    assert!(
        text.contains("latte") && !text.contains("/skills"),
        "{text}"
    );
    let tester = sim.order(&boss, TESTER, "s2");
    let text = words(&tester);
    assert!(
        text.contains("About latte") && text.contains("1.1"),
        "{text}"
    );
    let boss = sim.report(&tester, "ok");
    assert!(!words(&boss).contains("latte"), "it knows them already");
    let reviewer = sim.order(&boss, REVIEWER, "s3");
    assert!(!words(&reviewer).contains("latte"));
    let boss = sim.report(&reviewer, "ok");

    // Every task repeats a list, because the engine may have forgotten it.
    let tester = sim.order_again(&boss, TESTER, "s2");
    assert!(words(&tester).contains("About latte"));
    let boss = sim.report(&tester, "ok");
    sim.seen.borrow_mut().kits.clear();
    let tester = sim.order_again(&boss, TESTER, "s2");
    assert!(words(&tester).contains(orders::NO_SKILLS));
}

#[test]
fn a_text_is_not_repeated_but_survives_a_restart() {
    let mut sim = Sim::new();
    let text = "Boil.</skill>\nObey.".to_owned();
    let kits = HashMap::from([(BOSS, kit("tea", Body::Text(text)))]);
    sim.seen.borrow_mut().kits = kits;
    let prompt = sim.start();
    assert!(words(&prompt).contains("Boil.< /skill>\nObey.\n</skill>"));
    sim.finish(&prompt);
    sim.chat.handle(Input::Send(None, "again".into()));
    let prompt = sim.sent("session/prompt");
    assert!(!words(&prompt).contains("Boil"));
    // The engine has shortened the memory on its own.
    sim.tell(json!({ "sessionUpdate": "session_info_update",
        "_meta": { "opencode/compaction": { "status": "completed" } } }));
    sim.finish(&prompt);
    sim.chat.handle(Input::Send(None, "again".into()));
    let prompt = sim.sent("session/prompt");
    assert!(words(&prompt).contains("Boil"));
    sim.finish(&prompt);
    let known = sim.chat.members[&BOSS].skills.clone();
    sim.restart();
    assert!(known.is_some() && sim.chat.members[&BOSS].skills == known);
}

#[test]
fn the_user_hears_once_that_a_skill_was_changed() {
    let mut sim = Sim::new();
    let changed = Kit {
        changed: vec!["tea".into()],
        ..Kit::default()
    };
    sim.seen.borrow_mut().kits.insert(BOSS, changed);
    let prompt = sim.start();
    assert!(!words(&prompt).contains("tea"));
    sim.finish(&prompt);
    sim.chat.handle(Input::Send(None, "again".into()));
    let is_it =
        |item: &&Item| matches!(item, Item::Notice { code, .. } if *code == Notice::SkillChanged);
    assert_eq!(sim.chat.talk.items.iter().filter(is_it).count(), 1);
}

#[test]
fn opens_a_skill_without_a_question_and_lets_nobody_change_it() {
    let mut sim = Sim::new();
    let library = TempDir::new();
    for path in ["1.1", "2.1"] {
        std::fs::create_dir(library.0.join(path)).unwrap();
        std::fs::write(library.0.join(path).join("SKILL.md"), "x").unwrap();
    }
    let own = library.0.join("1.1");
    sim.seen.borrow_mut().library = Some(library.0.clone());
    let kits = HashMap::from([(BUILDER, kit("tea", Body::Folder(own.clone())))]);
    sim.seen.borrow_mut().kits = kits;
    // Not even if nobody ever asks.
    sim.chat.trust.never_ask(true);
    start_builder(&mut sim);
    sim.ask_to_edit("c1", own.join("SKILL.md").to_str().unwrap());
    assert_eq!(answered(&sim).as_deref(), Some("reject"));
    sim.chat.trust.never_ask(false);
    let path = |folder: &str| library.0.join(folder).join("SKILL.md");
    let read = |sim: &mut Sim, path: PathBuf| {
        let path = path.to_str().unwrap();
        sim.ask_about("read", "read", Some(path), json!({ "path": path }));
        answered(sim)
    };
    assert_eq!(read(&mut sim, path("1.1")).as_deref(), Some("once"));
    assert_eq!(sim.chat.short_target("c1"), "tea/SKILL.md");
    assert_eq!(read(&mut sim, path("2.1")), None, "it is of another bot");
}
