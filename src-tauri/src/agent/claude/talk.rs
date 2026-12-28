//! Between the messages of the panel, which are those of the Agent Client
//! Protocol, and the lines of Claude Code.
//!
//! Every turn is a run of its own, which goes on with the conversation of the
//! last one. So the rules are given anew every time, and a bot that waits for
//! work needs no process.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Catalog, Launch, NAME, NO_COMMANDS, NOT_KEPT, counts_for_all, read_catalog, tools,
    usage::{self, Spent},
};
use crate::{
    agent::{
        acp::{
            AUTH_REQUIRED, Agent, COMPACT, FAILED, FORGOTTEN, Message, NOT_FOUND, RpcError, answer,
            problem,
        },
        options::Chosen,
        process::Process,
    },
    uuid::uuid,
};

const PROTOCOL_VERSION: u64 = 1;

const ALLOW: &str = "allow";
const REJECT: &str = "reject";
/// What Claude Code says when there is nothing to go on with. It deletes old
/// conversations by itself.
const NO_CONVERSATION: &str = "No conversation found";
const REFUSAL: &str = "This is not allowed, by the user or by the permissions of your role. \
    Do not try to do the same in another way.";

enum Event {
    /// From the panel.
    Panel(Value),
    HungUp,
    /// From the run with this number, and `None` when it is over.
    Claude(u32, Option<Value>),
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
        counts_for_all: false,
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
    /// Claude Code counts what the whole conversation has used, not only one run.
    counts_for_all: bool,
}

#[derive(Default)]
struct Session {
    id: String,
    memory: Memory,
    chosen: Chosen,
    /// What Claude Code has counted for it. Unknown if older versions of the app have begun
    /// it.
    spent: Option<Spent>,
}

/// Whether Claude Code has written down the conversation.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Memory {
    #[default]
    None,
    /// It was stopped early.
    Unknown,
    Exists,
}

/// What the user says, and the pictures and documents that come with it.
struct Prompt {
    text: String,
    files: Vec<Value>,
    /// The folders of the skills that the bot may read, outside of the project.
    skills: Vec<String>,
}

impl Prompt {
    fn content(&self) -> Value {
        let text = &self.text;
        // At the beginning, it would be a command for Claude Code.
        let is_like_one = text.starts_with('/') && text != COMPACT;
        let space = if is_like_one { " " } else { "" };
        let text = format!("{space}{text}");
        if self.files.is_empty() {
            return text.into();
        }
        let mut blocks = self.files.clone();
        blocks.push(json!({ "type": "text", "text": text }));
        blocks.into()
    }
}

/// The same file in the words of Claude. Nothing if it is something else.
fn file_block(block: &Value) -> Option<Value> {
    let (kind, mime, data) = match block["type"].as_str()? {
        "image" => ("image", &block["mimeType"], &block["data"]),
        "resource" => {
            let resource = &block["resource"];
            ("document", &resource["mimeType"], &resource["blob"])
        }
        _ => return None,
    };
    let source = json!({ "type": "base64", "media_type": mime, "data": data });
    Some(json!({ "type": kind, "source": source }))
}

struct Turn {
    process: Process,
    run: u32,
    /// The ID of the request that this answers.
    request: Value,
    prompt: Prompt,
    /// Another try would be the same.
    is_last_try: bool,
    reader: Reader,
}

impl<R: FnMut(Option<Message>)> Talk<R> {
    fn listen(mut self, events: &Receiver<Event>) {
        for event in events {
            match event {
                Event::Panel(message) => self.panel(&message),
                // Dropping the turn ends it.
                Event::HungUp => return,
                Event::Claude(run, line) => self.claude(run, line),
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
            None => return self.answered(message),
            Some("initialize") => Ok(self.initialize()),
            // Claude Code takes nothing else.
            Some("session/new") => match uuid() {
                Ok(id) => {
                    self.session = Session {
                        id,
                        spent: Some(Spent::default()),
                        ..Session::default()
                    };
                    Ok(self.describe_session())
                }
                Err(error) => Err(problem(FAILED, error.to_string())),
            },
            Some("session/resume") => {
                self.session = Session {
                    id: params["sessionId"].as_str().unwrap_or_default().to_owned(),
                    memory: Memory::Exists,
                    spent: Spent::deserialize(&params["_meta"]["nobebot"]["spent"]).ok(),
                    ..Session::default()
                };
                Ok(self.describe_session())
            }
            Some("session/set_config_option") => {
                let result = self.session.chosen.set(&self.catalog, params);
                result.map(
                    |()| json!({ "configOptions": self.session.chosen.options(&self.catalog) }),
                )
            }
            Some("session/prompt") => {
                let blocks = params["prompt"].as_array().into_iter().flatten();
                let texts = blocks.clone().filter_map(|block| block["text"].as_str());
                let skills = params["_meta"]["nobebot"]["skills"].as_array();
                let skills = skills.into_iter().flatten().filter_map(Value::as_str);
                let prompt = Prompt {
                    text: texts.collect::<Vec<_>>().join("\n"),
                    files: blocks.filter_map(file_block).collect(),
                    skills: skills.map(str::to_owned).collect(),
                };
                return self.start_turn(id.clone(), prompt, false);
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

    fn initialize(&mut self) -> Value {
        let answer = self.launch.introduce().unwrap_or_default();
        self.catalog = read_catalog(&answer);
        let version = answer["claude_code_version"].as_str();
        self.counts_for_all = counts_for_all(version.unwrap_or_default());
        json!({
            "protocolVersion": PROTOCOL_VERSION,
            "agentInfo": { "name": NAME, "version": answer["claude_code_version"] },
        })
    }

    fn describe_session(&self) -> Value {
        json!({ "sessionId": self.session.id, "configOptions": self.session.chosen.options(&self.catalog) })
    }

    fn start_turn(&mut self, request: Value, prompt: Prompt, is_last_try: bool) {
        self.runs += 1;
        let run = self.runs;
        let sender = self.sender.clone();
        let is_command = prompt.text == COMPACT;
        let mut arguments = self.session.arguments(&self.launch);
        if !is_command {
            arguments.push(NO_COMMANDS.to_owned());
        }
        if self.launch.is_brief {
            arguments.push(NOT_KEPT.to_owned());
        }
        // The rules hold there as well, and changing something needs an answer from us.
        for skill in &prompt.skills {
            arguments.extend(["--add-dir".to_owned(), skill.clone()]);
        }
        let started = self.launch.run(&arguments, move |line| {
            let _ = sender.send(Event::Claude(run, line));
        });
        let process = match started {
            Ok(process) => process,
            Err(error) => {
                return self.respond(&request, Err(problem(FAILED, error.to_string())));
            }
        };
        process.send(&json!({
            "type": "user",
            "message": { "role": "user", "content": prompt.content() },
        }));
        self.turn = Some(Turn {
            process,
            run,
            request,
            prompt,
            is_last_try,
            reader: Reader::new(&self.launch.folder, tools(self.launch.may)),
        });
    }

    /// The panel has answered a question.
    fn answered(&mut self, message: &Value) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        let is_allowed = message["result"]["outcome"]["optionId"] == ALLOW;
        if let Some(update) = turn.reader.answered(&message["id"], is_allowed) {
            self.update(update);
        }
        let answer = if is_allowed {
            json!({ "behavior": "allow" })
        } else {
            json!({ "behavior": "deny", "message": REFUSAL })
        };
        if let Some(turn) = &self.turn {
            turn.process
                .send(&control_response(&message["id"], &answer));
        }
    }

    // Claude Code's side.

    fn claude(&mut self, run: u32, line: Option<Value>) {
        let Some(turn) = self.turn.as_mut().filter(|turn| turn.run == run) else {
            return;
        };
        let news = match line {
            Some(line) => turn.reader.read(&line),
            None => {
                let errors = turn.process.errors();
                vec![News::Finished(Err(problem(FAILED, errors)))]
            }
        };
        for news in news {
            match news {
                News::Update(update) => self.update(update),
                News::Question(id, params) => {
                    let mut params = params;
                    params["sessionId"] = self.session.id.clone().into();
                    let method = "session/request_permission".to_owned();
                    (self.receive)(Some(Message::Request { id, method, params }));
                }
                News::Answer(answer) => {
                    if let Some(turn) = &self.turn {
                        turn.process.send(&answer);
                    }
                }
                News::Finished(result) => return self.finish_turn(result),
            }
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
        let began = turn.reader.has_begun;
        if turn.reader.broke_the_rules {
            drop(turn.process);
        } else {
            turn.process.finish();
        }
        let memory = &mut self.session.memory;
        if result.is_ok() && began && !turn.reader.is_stopped {
            *memory = Memory::Exists;
        } else if began && *memory == Memory::None {
            *memory = Memory::Unknown;
        } else if !began && *memory == Memory::Unknown && !turn.is_last_try {
            // It was stopped before it had written down anything.
            *memory = Memory::None;
            return self.start_turn(turn.request, turn.prompt, true);
        }
        let spent = &mut self.session.spent;
        let used = usage::of_turn(&turn.reader.end, spent, self.counts_for_all);
        let mut result = answer(result, used);
        if let Err(error) = &mut result
            && !began
            && error.message.contains(NO_CONVERSATION)
        {
            error.code = FORGOTTEN;
        }
        self.respond(&turn.request, result);
    }
}

impl Session {
    fn arguments(&self, launch: &Launch) -> Vec<String> {
        let id = match self.memory {
            Memory::None => "--session-id",
            Memory::Unknown | Memory::Exists => "--resume",
        };
        let options = [
            (id, Some(&self.id)),
            ("--model", self.chosen.model.as_ref()),
            ("--effort", self.chosen.effort.as_ref()),
            ("--append-system-prompt", launch.prompt.as_ref()),
        ];
        let options = options
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?)));
        options
            .flat_map(|(name, value)| [name.to_owned(), value.clone()])
            .collect()
    }
}

/// What a line of Claude Code means for the panel.
#[derive(Debug)]
enum News {
    Update(Value),
    /// Has to be answered with the same ID.
    Question(Value, Value),
    /// Goes back to Claude Code at once.
    Answer(Value),
    Finished(Result<&'static str, RpcError>),
}

/// Follows one turn.
struct Reader {
    /// The last line, with what the turn has used.
    end: Value,
    folder: std::path::PathBuf,
    tools: Vec<&'static str>,
    /// It has said with which rules it works.
    has_begun: bool,
    broke_the_rules: bool,
    is_stopped: bool,
    /// How many messages there were, because every text needs a name.
    messages: usize,
    has_text: bool,
    /// The calls that commands and questions belong to.
    commands: HashSet<String>,
    questions: HashMap<String, String>,
    /// Why it cannot go on.
    error: Option<String>,
}

impl Reader {
    fn new(folder: &Path, tools: Vec<&'static str>) -> Self {
        Self {
            folder: folder.to_owned(),
            tools,
            has_begun: false,
            broke_the_rules: false,
            is_stopped: false,
            messages: 0,
            has_text: false,
            commands: HashSet::new(),
            questions: HashMap::new(),
            error: None,
            end: Value::Null,
        }
    }

    fn read(&mut self, line: &Value) -> Vec<News> {
        match line["type"].as_str() {
            Some("system") if line["subtype"] == "init" => self.begin(line),
            Some("system") if line["subtype"] == "compact_boundary" => {
                // As OpenCode says it.
                vec![News::Update(json!({
                    "sessionUpdate": "session_info_update",
                    "_meta": { "opencode/compaction": { "status": "completed" } },
                }))]
            }
            Some("stream_event") => self.stream(&line["event"]).into_iter().collect(),
            Some("assistant") => {
                if let Some(error) = line["error"].as_str() {
                    self.error = Some(error.to_owned());
                }
                let calls = blocks(line).filter(|block| block["type"] == "tool_use");
                let calls: Vec<Value> = calls.cloned().collect();
                calls.iter().map(|call| self.tool_call(call)).collect()
            }
            Some("user") => {
                let results = blocks(line).filter(|block| block["type"] == "tool_result");
                results
                    .filter_map(|result| self.tool_result(result))
                    .collect()
            }
            Some("control_request") => vec![self.question(line)],
            Some("result") => self.finish(line),
            _ => Vec::new(),
        }
    }

    /// Makes sure that it has understood our arguments.
    fn begin(&mut self, line: &Value) -> Vec<News> {
        let mut offered = line["tools"].as_array().into_iter().flatten();
        let is_ours = |tool: &Value| tool.as_str().is_some_and(|tool| self.tools.contains(&tool));
        let servers = line["mcp_servers"].as_array();
        let is_right = line["tools"].is_array()
            && offered.all(is_ours)
            && line["permissionMode"] == "default"
            && servers.is_none_or(Vec::is_empty);
        if is_right {
            self.has_begun = true;
            return Vec::new();
        }
        self.broke_the_rules = true;
        let message = "Claude Code did not accept the permissions of this bot";
        vec![News::Finished(Err(problem(FAILED, message)))]
    }

    fn stream(&mut self, event: &Value) -> Option<News> {
        match event["type"].as_str()? {
            "message_start" => self.messages += 1,
            "content_block_delta" => {
                let text = event["delta"]["text"].as_str()?;
                let id = format!("{}-{}", self.messages, event["index"]);
                return Some(self.say(&id, text));
            }
            _ => {}
        }
        None
    }

    fn say(&mut self, id: &str, text: &str) -> News {
        self.has_text = true;
        News::Update(json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": id,
            "content": { "type": "text", "text": text },
        }))
    }

    fn tool_call(&mut self, call: &Value) -> News {
        let name = call["name"].as_str().unwrap_or_default();
        let id = call["id"].as_str().unwrap_or_default();
        if name == "Bash" {
            self.commands.insert(id.to_owned());
        }
        let mut update = self.describe(name, id, &call["input"]);
        update["sessionUpdate"] = "tool_call".into();
        // The others ask first.
        let is_quiet = matches!(name, "Read" | "Glob" | "Grep");
        update["status"] = if is_quiet { "in_progress" } else { "pending" }.into();
        News::Update(update)
    }

    fn describe(&self, name: &str, id: &str, input: &Value) -> Value {
        let path = input["file_path"].as_str().or(input["path"].as_str());
        // Joining an absolute path leaves only that.
        let path = path.map_or_else(|| self.folder.clone(), |path| self.folder.join(path));
        let kind = match name {
            "Read" => "read",
            "Glob" | "Grep" => "search",
            "Edit" | "Write" => "edit",
            "Bash" => "execute",
            _ => "other",
        };
        let title = input["command"].as_str().or(input["pattern"].as_str());
        let title = title.map_or_else(|| path.display().to_string(), str::to_owned);
        let title = if kind == "other" {
            name.to_owned()
        } else {
            title
        };
        let mut call = json!({
            "toolCallId": id,
            "name": name.to_lowercase(),
            "kind": kind,
            "title": title,
            "locations": [{ "path": path }],
            "rawInput": input,
        });
        if kind == "edit" {
            call["content"] = json!([{ "type": "diff", "path": path }]);
        }
        call
    }

    fn question(&mut self, line: &Value) -> News {
        let (id, request) = (&line["request_id"], &line["request"]);
        if request["subtype"] != "can_use_tool" {
            return News::Answer(json!({
                "type": "control_response",
                "response": { "subtype": "error", "request_id": id, "error": "Not supported" },
            }));
        }
        let name = request["tool_name"].as_str().unwrap_or_default();
        let call = request["tool_use_id"].as_str().unwrap_or_default();
        if !self.has_begun || !self.tools.contains(&name) || call.is_empty() {
            let refusal = json!({ "behavior": "deny", "message": REFUSAL });
            return News::Answer(control_response(id, &refusal));
        }
        if let Some(id) = id.as_str() {
            self.questions.insert(id.to_owned(), call.to_owned());
        }
        let params = json!({
            "toolCall": self.describe(name, call, &request["input"]),
            "options": [
                { "optionId": ALLOW, "kind": "allow_once" },
                { "optionId": REJECT, "kind": "reject_once" },
            ],
        });
        News::Question(id.clone(), params)
    }

    /// What is allowed begins now.
    fn answered(&mut self, question: &Value, is_allowed: bool) -> Option<Value> {
        let call = self.questions.remove(question.as_str()?)?;
        is_allowed.then(|| {
            json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": call,
                "status": "in_progress",
            })
        })
    }

    fn tool_result(&mut self, result: &Value) -> Option<News> {
        let id = result["tool_use_id"].as_str()?;
        let is_error = result["is_error"] == true;
        // A command that says no has still run.
        let exit = match (self.commands.contains(id), is_error) {
            (false, _) => None,
            (true, false) => Some(0),
            (true, true) => exit_code(&result["content"]),
        };
        let is_done = !is_error || exit.is_some();
        Some(News::Update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": id,
            "status": if is_done { "completed" } else { "failed" },
            "rawOutput": { "exit_code": exit },
        })))
    }

    fn finish(&mut self, line: &Value) -> Vec<News> {
        self.end = line.clone();
        let text = line["result"].as_str().unwrap_or_default();
        let subtype = line["subtype"].as_str().unwrap_or_default();
        let result = if self.is_stopped {
            Ok("cancelled")
        } else if subtype == "error_max_turns" {
            Ok("max_turn_requests")
        } else if line["is_error"] == true || subtype != "success" {
            let errors = line["errors"].as_array().into_iter().flatten();
            let errors = errors.filter_map(Value::as_str);
            let texts = errors.chain([text]).filter(|text| !text.is_empty());
            let is_unknown = self.error.as_deref() == Some("authentication_failed");
            let code = if is_unknown { AUTH_REQUIRED } else { FAILED };
            Err(problem(code, texts.collect::<Vec<_>>().join("\n")))
        } else {
            match line["stop_reason"].as_str() {
                Some("max_tokens") => Ok("max_tokens"),
                Some("refusal") => Ok("refusal"),
                _ => Ok("end_turn"),
            }
        };
        let mut news = Vec::new();
        if result.is_ok() && !self.is_stopped && !self.has_text && !text.is_empty() {
            news.push(self.say("result", text));
        }
        news.push(News::Finished(result));
        news
    }
}

fn blocks(line: &Value) -> impl Iterator<Item = &Value> {
    let content = line["message"]["content"].as_array();
    content.into_iter().flatten()
}

/// Failed commands begin their output with it.
fn exit_code(content: &Value) -> Option<i64> {
    let text = content.as_str().or(content[0]["text"].as_str())?;
    let number = text.strip_prefix("Exit code ")?;
    number.split_whitespace().next()?.parse().ok()
}

fn control_response(id: &Value, answer: &Value) -> Value {
    json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": id, "response": answer },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(tools: &[&'static str]) -> Reader {
        let mut reader = Reader::new(Path::new("/project"), tools.to_vec());
        assert!(reader.read(&init(tools, "default")).is_empty());
        reader
    }

    fn init(tools: &[&str], mode: &str) -> Value {
        json!({ "type": "system", "subtype": "init", "tools": tools,
            "permissionMode": mode, "mcp_servers": [] })
    }

    fn ask(tool: &str, input: &Value) -> Value {
        json!({ "type": "control_request", "request_id": "q1", "request": {
            "subtype": "can_use_tool", "tool_name": tool, "tool_use_id": "c1", "input": input } })
    }

    #[track_caller]
    fn update(news: &[News]) -> &Value {
        match news {
            [News::Update(update)] => update,
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn works_only_with_our_rules() {
        for (line, is_fine) in [
            (init(&["Read"], "default"), true),
            (init(&["Read", "Bash"], "default"), false),
            (init(&["Read"], "bypassPermissions"), false),
            (json!({ "type": "system", "subtype": "init" }), false),
            (
                json!({ "type": "system", "subtype": "init", "tools": [],
                    "permissionMode": "default", "mcp_servers": [{ "name": "x" }] }),
                false,
            ),
        ] {
            let mut reader = Reader::new(Path::new("/project"), vec!["Read"]);
            let news = reader.read(&line);
            assert_eq!(reader.has_begun, is_fine, "{line}");
            assert_eq!(reader.broke_the_rules, !is_fine);
            assert_eq!(news.is_empty(), is_fine);
        }
    }

    #[test]
    fn asks_the_panel_and_begins_when_it_agrees() {
        let mut reader = reader(&["Bash", "Write"]);
        let input = json!({ "command": "ls" });
        let call = json!({ "type": "assistant", "message": { "content": [
            { "type": "tool_use", "id": "c1", "name": "Bash", "input": input }] } });
        assert_eq!(update(&reader.read(&call))["status"], "pending");
        let news = reader.read(&ask("Bash", &input));
        let [News::Question(id, params)] = news.as_slice() else {
            panic!("unexpected {news:?}");
        };
        let shown = &params["toolCall"];
        assert_eq!(
            (&shown["kind"], &shown["title"]),
            (&json!("execute"), &json!("ls"))
        );
        assert_eq!(shown["locations"][0]["path"], "/project");
        assert_eq!(reader.answered(id, true).unwrap()["status"], "in_progress");
        assert!(reader.answered(id, true).is_none(), "only once");

        let news = reader.read(&ask(
            "Write",
            &json!({ "file_path": "/project/a", "content": "" }),
        ));
        let [News::Question(id, params)] = news.as_slice() else {
            panic!("unexpected {news:?}");
        };
        assert_eq!(params["toolCall"]["content"][0]["path"], "/project/a");
        assert!(reader.answered(id, false).is_none());
    }

    #[test]
    fn refuses_what_nobody_has_offered() {
        let is_refused = |reader: &mut Reader, line: &Value| {
            let news = reader.read(line);
            matches!(news.as_slice(), [News::Answer(answer)]
                if answer["response"]["response"]["behavior"] == "deny"
                    || answer["response"]["subtype"] == "error")
        };
        let mut known = reader(&["Read"]);
        assert!(is_refused(
            &mut known,
            &ask("Bash", &json!({ "command": "ls" }))
        ));
        let other =
            json!({ "type": "control_request", "request_id": "q", "request": { "subtype": "x" } });
        assert!(is_refused(&mut known, &other));
        // It has not said yet with which rules it works.
        let mut early = Reader::new(Path::new("/project"), vec!["Bash"]);
        assert!(is_refused(
            &mut early,
            &ask("Bash", &json!({ "command": "ls" }))
        ));
    }

    #[test]
    fn a_command_that_says_no_has_run() {
        let mut reader = reader(&["Bash", "Read"]);
        reader.commands.insert("c1".into());
        for (call, content, is_error, status, exit) in [
            ("c1", "fine", false, "completed", json!(0)),
            ("c1", "Exit code 3\nno", true, "completed", json!(3)),
            ("c1", REFUSAL, true, "failed", Value::Null),
            ("c2", "Exit code 3", true, "failed", Value::Null),
        ] {
            let line = json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": call, "content": content, "is_error": is_error }] } });
            let news = reader.read(&line);
            let update = update(&news);
            assert_eq!(
                (&update["status"], &update["rawOutput"]["exit_code"]),
                (&json!(status), &exit)
            );
        }
    }

    #[test]
    fn says_how_a_turn_has_ended() {
        let end = |reader: &mut Reader, line: Value| {
            let mut news = reader.read(&line);
            match news.pop() {
                Some(News::Finished(result)) => {
                    (result.map_err(|error| (error.code, error.message)), news)
                }
                other => panic!("unexpected {other:?}"),
            }
        };
        let done = json!({ "type": "result", "subtype": "success", "result": "Hello", "stop_reason": "end_turn" });
        let (result, news) = end(&mut reader(&[]), done.clone());
        assert_eq!(result, Ok("end_turn"));
        assert_eq!(
            update(&news)["content"]["text"],
            "Hello",
            "there was no other text"
        );

        let mut talkative = reader(&[]);
        let delta = json!({ "type": "stream_event", "event": { "type": "content_block_delta",
            "index": 0, "delta": { "type": "text_delta", "text": "Hello" } } });
        assert_eq!(update(&talkative.read(&delta))["content"]["text"], "Hello");
        assert!(end(&mut talkative, done.clone()).1.is_empty());

        let mut stopped = reader(&[]);
        stopped.is_stopped = true;
        assert_eq!(end(&mut stopped, done).0, Ok("cancelled"));

        let mut stranger = reader(&[]);
        stranger.read(&json!({ "type": "assistant", "error": "authentication_failed" }));
        let failed = json!({ "type": "result", "subtype": "success", "is_error": true, "result": "Not logged in" });
        assert_eq!(
            end(&mut stranger, failed).0,
            Err((AUTH_REQUIRED, "Not logged in".into()))
        );
        let failed =
            json!({ "type": "result", "subtype": "error_during_execution", "errors": ["No"] });
        assert_eq!(end(&mut reader(&[]), failed).0, Err((FAILED, "No".into())));
    }
}
