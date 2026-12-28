//! Between the messages of the panel, which are those of the Agent Client Protocol, and
//! the lines of `codex exec --json`.
//!
//! Every turn is a run of its own, which goes on with the conversation of the last one. So
//! the rules are given anew every time, and a bot that waits for work needs no process.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Launch, NAME, NOT_KEPT,
    sandbox::{self, Placeholders, Rules},
};
use crate::{
    agent::{
        acp::{
            AUTH_REQUIRED, Agent, COMPACT, FAILED, FORGOTTEN, LIMIT, Message, NOT_FOUND, RpcError,
            answer, problem,
        },
        engine::Catalog,
        options::Chosen,
        process::Process,
        solo::EmptyFolder,
    },
    stats::Tokens,
    uuid::uuid,
};

const PROTOCOL_VERSION: u64 = 1;
/// Codex names a conversation when it begins. Until then, it has a name of ours.
const NEW: &str = "new-";
/// What Codex says when there is nothing to go on with.
const NO_CONVERSATION: &str = "no rollout found";
/// What Codex says when the account may not do any more for now. The words are all that it
/// tells.
const LIMITS: [&str; 6] = [
    "hit your usage limit",
    "out of credits",
    "hit your spend cap",
    "quota exceeded",
    "usage limit has been reached",
    "upgrade to plus",
];
/// And when the user has to sign in again, although it still has an account.
const SIGNED_OUT: [&str; 4] = [
    "sign in again",
    "log in again",
    "not logged in",
    "401 unauthorized",
];

/// Whether it is a conversation that Codex has written down.
pub fn is_real(session: &str) -> bool {
    !session.is_empty() && !session.starts_with(NEW)
}

enum Event {
    /// From the panel.
    Panel(Value),
    HungUp,
    /// From the run with this number, and `None` when it is over.
    Codex(u32, Option<Value>),
}

pub fn start(launch: Launch, receive: impl FnMut(Option<Message>) + Send + 'static) -> Agent {
    let (agent, messages) = Agent::without_process();
    let (sender, events) = mpsc::channel();
    let from_panel = sender.clone();
    thread::spawn(move || {
        for message in messages {
            if from_panel.send(Event::Panel(message)).is_err() {
                return;
            }
        }
        let _ = from_panel.send(Event::HungUp);
    });
    let talk = Talk {
        launch,
        receive,
        sender,
        catalog: Catalog {
            models: Vec::new(),
            default: None,
        },
        session: Session::default(),
        turn: None,
        runs: 0,
    };
    thread::spawn(move || talk.listen(&events));
    agent
}

struct Talk<R> {
    launch: Launch,
    receive: R,
    sender: Sender<Event>,
    catalog: Catalog,
    session: Session,
    turn: Option<Turn>,
    /// How many there were.
    runs: u32,
}

#[derive(Default)]
struct Session {
    id: String,
    chosen: Chosen,
    /// What the whole conversation has used, because Codex only tells that. Unknown if older
    /// versions of the app have begun it.
    spent: Option<Spent>,
}

struct Turn {
    process: Process,
    run: u32,
    /// The ID of the request that this answers.
    request: Value,
    reader: Reader,
    /// Both are gone after the turn.
    temp: EmptyFolder,
    placeholders: Placeholders,
}

impl<R: FnMut(Option<Message>)> Talk<R> {
    fn listen(mut self, events: &Receiver<Event>) {
        for event in events {
            match event {
                Event::Panel(message) => self.panel(&message),
                // Dropping the turn ends it.
                Event::HungUp => return,
                Event::Codex(run, line) => self.codex(run, line.as_ref()),
            }
        }
    }

    fn respond(&mut self, id: &Value, result: Result<Value, RpcError>) {
        if let Some(id) = id.as_u64() {
            (self.receive)(Some(Message::Response { id, result }));
        }
    }

    // The panel's side.

    fn panel(&mut self, message: &Value) {
        let (id, params) = (&message["id"], &message["params"]);
        let result = match message["method"].as_str() {
            // Nobody has asked anything.
            None => return,
            Some("initialize") => self.initialize(),
            Some("session/new") => match uuid() {
                Ok(id) => {
                    self.session = Session {
                        id: format!("{NEW}{id}"),
                        spent: Some(Spent::default()),
                        ..Session::default()
                    };
                    Ok(self.describe_session())
                }
                Err(error) => Err(problem(FAILED, error.to_string())),
            },
            Some("session/resume") => {
                let id = params["sessionId"].as_str().unwrap_or_default().to_owned();
                let known = &params["_meta"]["nobebot"]["spent"];
                self.session = Session {
                    // Nothing was said in the others yet.
                    spent: if is_real(&id) {
                        Spent::deserialize(&known["spent"]).ok()
                    } else {
                        Some(Spent::default())
                    },
                    id,
                    ..Session::default()
                };
                Ok(self.describe_session())
            }
            Some("session/set_config_option") => {
                let result = self.session.chosen.set(&self.catalog, params);
                result.map(|()| json!({ "configOptions": self.options() }))
            }
            Some("session/prompt") => {
                let request = id.clone();
                return self.start_turn(request, params);
            }
            Some("session/cancel") => {
                if let Some(turn) = &mut self.turn {
                    turn.reader.is_stopped = true;
                    turn.process.interrupt();
                }
                return;
            }
            // There is nothing to forget.
            Some("session/close") => Ok(json!({})),
            Some(_) => Err(problem(NOT_FOUND, "Method not found")),
        };
        self.respond(id, result);
    }

    fn initialize(&mut self) -> Result<Value, RpcError> {
        let about = self.launch.introduce();
        let about = about.ok_or_else(|| problem(FAILED, "Codex does not start"))?;
        let info = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "agentInfo": { "name": NAME, "version": about.version },
        });
        // An old version may only have other words for it.
        if super::is_supported(&info) && !about.is_signed_in {
            return Err(problem(AUTH_REQUIRED, "Not logged in"));
        }
        self.catalog = about.catalog;
        Ok(info)
    }

    fn options(&self) -> Value {
        self.session.chosen.options(&self.catalog)
    }

    fn describe_session(&self) -> Value {
        json!({ "sessionId": self.session.id, "configOptions": self.options() })
    }

    fn start_turn(&mut self, request: Value, params: &Value) {
        let blocks = params["prompt"].as_array().into_iter().flatten();
        let texts = blocks.clone().filter_map(|block| block["text"].as_str());
        let text = texts.collect::<Vec<_>>().join("\n");
        if text == COMPACT {
            // Codex does it by itself when it is necessary, and not when somebody asks.
            return self.respond(&request, Ok(json!({ "stopReason": "end_turn" })));
        }
        let rules = Rules::read(&params["_meta"]);
        self.runs += 1;
        match self.run(self.runs, request.clone(), text, blocks, &rules) {
            Ok(turn) => self.turn = Some(turn),
            Err(error) => self.respond(&request, Err(problem(FAILED, error.to_string()))),
        }
    }

    /// Also without a choice, so that the panel shows the model that really answers.
    fn model(&self) -> Option<&String> {
        let chosen = self.session.chosen.model.as_ref();
        chosen.or(self.catalog.default.as_ref())
    }

    fn run<'a>(
        &self,
        run: u32,
        request: Value,
        text: String,
        blocks: impl Iterator<Item = &'a Value>,
        rules: &Rules,
    ) -> std::io::Result<Turn> {
        let launch = &self.launch;
        let temp = EmptyFolder::new()?;
        let mut arguments = Vec::new();
        if launch.is_brief {
            arguments.push(NOT_KEPT.to_owned());
        }
        let is_new = !is_real(&self.session.id);
        if is_new {
            // Codex remembers it for the rest of the conversation.
            arguments.push("--no-subagents".into());
        }
        let chosen = &self.session.chosen;
        for (name, value) in [
            ("--model", self.model()),
            ("--effort", chosen.effort.as_ref()),
        ] {
            if let Some(value) = value {
                arguments.extend([name.to_owned(), value.clone()]);
            }
        }
        if !is_new {
            arguments.extend(["resume".to_owned(), self.session.id.clone()]);
        }
        // The message comes through the standard input, where other programs cannot see it.
        arguments.push("-".into());
        for path in pictures(blocks, temp.path())? {
            arguments.extend(["--image".to_owned(), path.display().to_string()]);
        }
        let settings =
            sandbox::settings(&launch.folder, launch.may, rules, &launch.program.program);
        let own_temp = sandbox::has_own_temp(launch.may, rules).then(|| temp.path());
        let placeholders = Placeholders::before(&launch.folder);
        let sender = self.sender.clone();
        let process = launch.run(settings, &arguments, own_temp, move |line| {
            let _ = sender.send(Event::Codex(run, line));
        })?;
        process.tell(text);
        Ok(Turn {
            process,
            run,
            request,
            reader: Reader::new(&launch.folder, run, launch.may.run),
            temp,
            placeholders,
        })
    }

    // Codex's side.

    fn codex(&mut self, run: u32, line: Option<&Value>) {
        let Some(turn) = self.turn.as_mut().filter(|turn| turn.run == run) else {
            return;
        };
        let news = match line {
            Some(line) => turn.reader.read(line),
            None => {
                let errors = turn.process.errors();
                Some(News::Finished(turn.reader.gone(&errors)))
            }
        };
        match news {
            Some(News::Began(id)) => self.began(id),
            Some(News::Update(update)) => self.update(update),
            Some(News::Finished(result)) => self.finish_turn(result),
            None => {}
        }
    }

    /// From now on, the conversation has a name that Codex knows.
    fn began(&mut self, id: String) {
        if self.session.id != id {
            // Still with the old name, because the panel does not know the new one.
            self.update(json!({
                "sessionUpdate": "session_info_update",
                "_meta": { "nobebot": { "sessionId": id } },
            }));
            self.session.id = id;
        }
    }

    fn update(&mut self, update: Value) {
        let params = json!({ "sessionId": self.session.id, "update": update });
        let method = "session/update".to_owned();
        (self.receive)(Some(Message::Notification { method, params }));
    }

    fn finish_turn(&mut self, result: Result<&'static str, RpcError>) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        turn.process.finish();
        // Before the app looks at what the bot has changed.
        drop((turn.temp, turn.placeholders));
        let session = &mut self.session;
        let usage = turn.reader.spent.and_then(|now| {
            let before = session.spent.replace(now)?;
            now.since(before)
        });
        let used = json!({
            "usage": usage.map(|tokens| tokens.report()),
            "_meta": { "nobebot": { "spent": { "spent": session.spent } } },
        });
        let result = match result {
            // It may have lost its account in the meantime.
            Err(error) if error.code == FAILED && !self.launch.is_signed_in() => {
                Err(problem(AUTH_REQUIRED, error.message))
            }
            result => result,
        };
        self.respond(&turn.request, answer(result, used));
    }
}

/// Codex only takes pictures from files.
fn pictures<'a>(
    blocks: impl Iterator<Item = &'a Value>,
    folder: &Path,
) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for block in blocks.filter(|block| block["type"] == "image") {
        let data = block["data"].as_str().unwrap_or_default();
        let data = BASE64_STANDARD
            .decode(data)
            .map_err(std::io::Error::other)?;
        let mime = block["mimeType"].as_str().unwrap_or_default();
        let ending = mime.strip_prefix("image/").filter(|ending| {
            let is_plain = |c: char| c.is_ascii_alphanumeric();
            !ending.is_empty() && ending.chars().all(is_plain)
        });
        let name = format!("picture-{}.{}", paths.len() + 1, ending.unwrap_or("png"));
        let path = folder.join(name);
        fs::write(&path, data)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Tokens of a whole conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Spent {
    /// With those from the cache, and those that went there.
    input: u64,
    cached: u64,
    written: u64,
    output: u64,
}

impl Spent {
    fn read(usage: &Value) -> Self {
        let count = |name: &str| usage[name].as_u64().unwrap_or_default();
        Self {
            input: count("input_tokens"),
            cached: count("cached_input_tokens"),
            written: count("cache_write_input_tokens"),
            output: count("output_tokens"),
        }
    }

    /// `None` if that cannot be.
    fn since(self, before: Self) -> Option<Tokens> {
        self.tokens()?.since(before.tokens()?)
    }

    /// Here, nothing counts twice.
    fn tokens(self) -> Option<Tokens> {
        let input = self.input.checked_sub(self.cached)?;
        Some(Tokens {
            input: input.checked_sub(self.written)?,
            cached: self.cached,
            written: self.written,
            output: self.output,
        })
    }
}

/// What a line of Codex means for the panel.
#[derive(Debug)]
enum News {
    /// With the name of the conversation.
    Began(String),
    Update(Value),
    Finished(Result<&'static str, RpcError>),
}

/// Follows one turn.
struct Reader {
    folder: PathBuf,
    /// Codex counts anew in every run.
    run: u32,
    /// Codex can only read with commands. The sandbox takes care that somebody who may not
    /// run any only reads.
    runs_commands: bool,
    has_begun: bool,
    is_stopped: bool,
    spent: Option<Spent>,
    /// What it has complained about last. It may still go on.
    error: Option<String>,
}

impl Reader {
    fn new(folder: &Path, run: u32, runs_commands: bool) -> Self {
        Self {
            folder: folder.to_owned(),
            run,
            runs_commands,
            has_begun: false,
            is_stopped: false,
            spent: None,
            error: None,
        }
    }

    fn read(&mut self, line: &Value) -> Option<News> {
        match line["type"].as_str()? {
            "thread.started" => {
                self.has_begun = true;
                Some(News::Began(line["thread_id"].as_str()?.to_owned()))
            }
            "item.started" | "item.updated" => self.item(&line["item"], false),
            "item.completed" => self.item(&line["item"], true),
            "turn.completed" => {
                self.spent = Some(Spent::read(&line["usage"]));
                let reason = if self.is_stopped {
                    "cancelled"
                } else {
                    "end_turn"
                };
                Some(News::Finished(Ok(reason)))
            }
            "turn.failed" => {
                let message = line["error"]["message"].as_str().unwrap_or_default();
                Some(News::Finished(self.failed(message)))
            }
            // Also when it only tries again.
            "error" => {
                self.error = line["message"].as_str().map(str::to_owned);
                None
            }
            _ => None,
        }
    }

    fn item(&mut self, item: &Value, is_done: bool) -> Option<News> {
        let id = format!("{}-{}", self.run, item["id"].as_str()?);
        let status = match item["status"].as_str() {
            _ if !is_done => "in_progress",
            // Codex also says that of commands that have run, and exited with something
            // other than 0.
            Some("failed") if item["exit_code"].is_i64() => "completed",
            Some("failed" | "declined") => "failed",
            _ => "completed",
        };
        let update = match item["type"].as_str()? {
            "agent_message" if is_done => json!({
                "sessionUpdate": "agent_message_chunk",
                "messageId": id,
                "content": { "type": "text", "text": item["text"] },
            }),
            "todo_list" => {
                let entries = item["items"].as_array().into_iter().flatten();
                let entries = entries.map(|entry| {
                    let is_done = entry["completed"] == true;
                    let status = if is_done { "completed" } else { "pending" };
                    json!({ "content": entry["text"], "status": status })
                });
                json!({ "sessionUpdate": "plan", "entries": entries.collect::<Vec<_>>() })
            }
            "command_execution" => {
                let command = inner_command(item["command"].as_str()?);
                let mut call = if self.runs_commands {
                    json!({
                        "kind": "execute",
                        "locations": [{ "path": self.folder }],
                        "rawInput": { "command": command },
                    })
                } else {
                    json!({ "kind": "read" })
                };
                call["title"] = command.into();
                call["rawOutput"] = json!({ "exit_code": item["exit_code"] });
                tool(call, &id, status)
            }
            "file_change" => {
                let changes = || item["changes"].as_array().into_iter().flatten();
                let paths: Vec<PathBuf> = changes()
                    .filter_map(|change| change["path"].as_str())
                    .map(|path| self.folder.join(path))
                    .collect();
                let deletes = changes().all(|change| change["kind"] == "delete");
                let locations = paths.iter().map(|path| json!({ "path": path }));
                let call = json!({
                    "kind": if deletes { "delete" } else { "edit" },
                    "title": paths.first(),
                    "locations": locations.collect::<Vec<_>>(),
                });
                tool(call, &id, status)
            }
            // Both are switched off, but the panel should know if they work anyway.
            "web_search" => tool(
                json!({ "kind": "fetch", "title": item["query"] }),
                &id,
                status,
            ),
            "mcp_tool_call" => tool(
                json!({ "kind": "other", "title": item["tool"] }),
                &id,
                status,
            ),
            // The others are thoughts, or what Codex calls its own tools with. The commands
            // and changes in there come as well.
            _ => return None,
        };
        Some(News::Update(update))
    }

    /// It has ended without a word about the turn.
    fn gone(&self, errors: &str) -> Result<&'static str, RpcError> {
        // The other lines are warnings.
        let error = errors
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("Error: "));
        self.failed(error.or(self.error.as_deref()).unwrap_or(errors))
    }

    fn failed(&self, message: &str) -> Result<&'static str, RpcError> {
        if self.is_stopped {
            return Ok("cancelled");
        }
        let words = message.to_lowercase();
        let says = |known: &[&str]| known.iter().any(|known| words.contains(known));
        let code = if !self.has_begun && says(&[NO_CONVERSATION]) {
            FORGOTTEN
        } else if says(&LIMITS) {
            LIMIT
        } else if says(&SIGNED_OUT) {
            AUTH_REQUIRED
        } else {
            FAILED
        };
        Err(problem(code, message))
    }
}

fn tool(mut call: Value, id: &str, status: &str) -> Value {
    call["sessionUpdate"] = "tool_call_update".into();
    call["toolCallId"] = id.into();
    call["status"] = status.into();
    call
}

/// Codex runs everything in a shell: `/bin/bash -lc 'npm test'`. The user, and whoever looks
/// for tests, only wants to know the command in it.
fn inner_command(command: &str) -> String {
    let words = shell_words(command);
    match words.as_deref() {
        Some([shell, option, inner]) if is_shell(shell) && option.starts_with('-') => inner.clone(),
        _ => command.to_owned(),
    }
}

fn is_shell(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.strip_suffix(".exe").unwrap_or(name);
    matches!(
        name,
        "sh" | "bash" | "zsh" | "fish" | "dash" | "pwsh" | "powershell"
    )
}

/// The words of a command that has only quotation marks. `None` if one is left open.
fn shell_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars();
    while let Some(char) = chars.next() {
        if char.is_whitespace() {
            words.extend(word.take());
            continue;
        }
        let word = word.get_or_insert_default();
        match char {
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    char => word.push(char),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => match chars.next()? {
                        char @ ('"' | '\\' | '$' | '`') => word.push(char),
                        char => word.extend(['\\', char]),
                    },
                    char => word.push(char),
                }
            },
            '\\' => word.push(chars.next()?),
            char => word.push(char),
        }
    }
    words.extend(word);
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader() -> Reader {
        Reader::new(Path::new("/project"), 1, true)
    }

    fn end(reader: &mut Reader, line: &Value) -> Result<&'static str, i64> {
        match reader.read(line) {
            Some(News::Finished(result)) => result.map_err(|error| error.code),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn shows_the_command_without_its_shell() {
        for (command, inner) in [
            ("/bin/bash -lc 'npm test'", "npm test"),
            (r#"/bin/zsh -lc "echo \"a b\" 'c'""#, r#"echo "a b" 'c'"#),
            ("/bin/bash -lc ls", "ls"),
            (r"/bin/sh -c 'it'\''s'", "it's"),
            ("npm run 'my test'", "npm run 'my test'"),
            ("/bin/bash -lc 'open", "/bin/bash -lc 'open"),
        ] {
            assert_eq!(inner_command(command), inner);
        }
    }

    #[test]
    fn a_limit_is_no_ordinary_failure() {
        // From Codex 0.180.0, with its own apostrophe.
        for (message, code) in [
            (
                "You’ve hit your usage limit. Upgrade to Plus to continue using Codex \
                 (https://chatgpt.com/explore/plus), or try again at 3:05 PM.",
                LIMIT,
            ),
            (
                "Your workspace is out of credits. Add credits to continue.",
                LIMIT,
            ),
            (
                "Quota exceeded. Check your plan and billing details.",
                LIMIT,
            ),
            (
                "Your access token could not be refreshed. Please sign in again.",
                AUTH_REQUIRED,
            ),
            ("Connection failed: error sending request", FAILED),
        ] {
            let line = json!({ "type": "turn.failed", "error": { "message": message } });
            assert_eq!(end(&mut reader(), &line), Err(code), "{message}");
        }
    }

    #[test]
    fn an_error_is_not_the_end_as_long_as_it_tries_again() {
        let mut reader = reader();
        let line = json!({ "type": "error", "message": "Reconnecting... 1/5" });
        assert!(reader.read(&line).is_none());
        let done = json!({ "type": "turn.completed", "usage": {} });
        assert_eq!(end(&mut reader, &done), Ok("end_turn"));
    }

    #[test]
    fn says_why_it_did_not_start() {
        let reader = reader();
        let errors = "WARNING: something\nError: thread/resume: no rollout found for thread id x";
        let error = reader.gone(errors).unwrap_err();
        assert_eq!(error.code, FORGOTTEN);
        assert!(error.message.starts_with("thread/resume"), "{error:?}");
        let stopped = Reader {
            is_stopped: true,
            ..reader
        };
        assert_eq!(stopped.gone("").unwrap(), "cancelled");
    }

    #[test]
    fn counts_every_turn_once() {
        let usage = |input: u64, cached: u64, written: u64, output: u64| {
            Spent::read(
                &json!({ "input_tokens": input, "cached_input_tokens": cached,
                "cache_write_input_tokens": written,
                "output_tokens": output, "reasoning_output_tokens": 1 }),
            )
        };
        let (first, second) = (usage(100, 40, 5, 10), usage(250, 140, 25, 30));
        let tokens = second.since(first).unwrap();
        assert_eq!((tokens.input, tokens.cached), (30, 100));
        assert_eq!((tokens.written, tokens.output), (20, 20));
        assert_eq!(first.since(second), None);
    }

    #[test]
    fn a_command_that_says_no_has_run() {
        let item = |status: &str, exit: Value| {
            json!({ "type": "item.completed", "item": { "id": "item_1",
                "type": "command_execution", "command": "/bin/bash -lc 'npm test'",
                "exit_code": exit, "status": status } })
        };
        for (status, exit, shown) in [
            ("completed", json!(0), "completed"),
            ("failed", json!(3), "completed"),
            ("declined", Value::Null, "failed"),
        ] {
            let Some(News::Update(update)) = reader().read(&item(status, exit.clone())) else {
                panic!("nothing for {status}");
            };
            assert_eq!(update["status"], shown);
            assert_eq!(update["rawOutput"]["exit_code"], exit);
            assert_eq!(update["rawInput"]["command"], "npm test");
            assert_eq!(update["toolCallId"], "1-item_1");
        }
    }
}
