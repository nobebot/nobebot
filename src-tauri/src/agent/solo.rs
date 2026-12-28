//! A single answer of a model, outside of all conversations. Nothing of it stays: it
//! has a session of its own, which is deleted afterwards.
//!
//! Nobody can be asked, so everything that would need the user is refused.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    acp::{AUTH_REQUIRED, Agent, LIMIT, Message, RpcError},
    engine::{Engine, LaunchError},
    options,
};
use crate::{
    team::{Permissions, Player},
    uuid::uuid,
};

/// How long to wait for the whole answer.
const PATIENCE: Duration = Duration::from_secs(240);
/// How long to wait until the engine has forgotten it.
const GOODBYE: Duration = Duration::from_secs(3);
/// The name of its rules in OpenCode, see `opencode::solo_command`.
pub const AGENT: &str = "nobebot-solo";

pub struct Task<'a> {
    pub player: &'a Player,
    /// Never more than reading.
    pub may: Permissions,
    pub folder: &'a Path,
    /// Who the model is, and what it has to do.
    pub system: &'a str,
    pub prompt: &'a str,
}

pub enum Event {
    /// From the engine, and `None` when it is gone.
    Agent(Option<Message>),
    /// The user does not want the answer any more.
    Cancel,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    NotInstalled,
    Unsupported,
    NotSignedIn,
    NoModel,
    /// It has done something that the rules forbid.
    RulesIgnored,
    Cancelled,
    /// The account may not ask anything more for now. With the words of the engine.
    Limit(String),
    /// With the words of the engine, which may be empty.
    Failed(String),
}

impl Failure {
    fn unknown() -> Self {
        Self::Failed(String::new())
    }
}

/// Asks once. May take minutes. Everything that comes in has to go to `sender`, which
/// leads to `events`.
pub fn ask(
    task: &Task,
    sender: Sender<Event>,
    events: &Receiver<Event>,
) -> Result<String, Failure> {
    let engine = task.player.engine;
    let may = task.may;
    if may.edit || may.run || (!may.read && !engine.works_without_tools()) {
        return Err(Failure::RulesIgnored);
    }
    let agent = engine
        .start_solo(task.folder, may, task.system, move |message| {
            let _ = sender.send(Event::Agent(message));
        })
        .map_err(|error| match error {
            LaunchError::NotInstalled => Failure::NotInstalled,
            LaunchError::Failed(error) => Failure::Failed(error),
        })?;
    answer(agent, events, task)
}

/// The same with an engine that has started already.
pub fn answer(agent: Agent, events: &Receiver<Event>, task: &Task) -> Result<String, Failure> {
    Talk::new(agent, events, task.may).run(task)
}

/// An empty folder that is gone afterwards. An engine that starts there finds nothing
/// of the user.
pub struct EmptyFolder(PathBuf);

impl EmptyFolder {
    pub fn new() -> io::Result<Self> {
        let name = uuid().map_err(io::Error::other)?;
        let path = env::temp_dir().join(format!("nobebot-{name}"));
        let mut builder = fs::DirBuilder::new();
        // Fails if it is there already.
        builder.recursive(false);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for EmptyFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Talk<'a> {
    agent: Agent,
    events: &'a Receiver<Event>,
    may: Permissions,
    end: Instant,
    session: Option<String>,
    /// What it has said since it used a tool for the last time, by message.
    texts: Vec<(String, String)>,
}

impl<'a> Talk<'a> {
    fn new(agent: Agent, events: &'a Receiver<Event>, may: Permissions) -> Self {
        Self {
            agent,
            events,
            may,
            end: Instant::now() + PATIENCE,
            session: None,
            texts: Vec::new(),
        }
    }

    fn run(mut self, task: &Task) -> Result<String, Failure> {
        let answer = self.talk(task);
        self.forget();
        answer
    }

    fn talk(&mut self, task: &Task) -> Result<String, Failure> {
        let engine = task.player.engine;
        let hello = json!({ "protocolVersion": 1, "clientCapabilities": {} });
        let hello = self.request("initialize", hello)?;
        if !engine.is_supported(&hello) {
            return Err(Failure::Unsupported);
        }
        let place = json!({ "cwd": task.folder, "mcpServers": [] });
        let opened = self.request("session/new", place)?;
        let session = opened["sessionId"].as_str().ok_or(Failure::unknown())?;
        self.session = Some(session.to_owned());
        let options = opened["configOptions"].clone();
        // OpenCode begins the next session in a folder with the model of the last one.
        let before = options::current(&options, "model").map(str::to_owned);
        self.set_up(task.player, options)?;

        // Only Antigravity did not get it when it started.
        let prompt = match engine {
            Engine::Antigravity => format!("{}\n\n{}", task.system, task.prompt),
            Engine::OpenCode | Engine::Claude | Engine::Codex => task.prompt.to_owned(),
        };
        let content = json!([{ "type": "text", "text": prompt }]);
        let result = self.request(
            "session/prompt",
            json!({ "sessionId": self.session, "prompt": content }),
        );
        if let Some(before) = before.filter(|_| task.player.model.is_some()) {
            let _ = self.set("model", &before);
        }
        if result?["stopReason"] != "end_turn" {
            return Err(Failure::unknown());
        }
        let texts = self.texts.iter().map(|(_, text)| text.trim());
        let text = texts.collect::<Vec<_>>().join("\n\n").trim().to_owned();
        (!text.is_empty()).then_some(text).ok_or(Failure::unknown())
    }

    /// Without its rules, it does not begin.
    fn set_up(&mut self, player: &Player, mut options: Value) -> Result<(), Failure> {
        let mode = match player.engine {
            Engine::OpenCode => AGENT,
            Engine::Antigravity | Engine::Claude | Engine::Codex => "default",
        };
        if options::current(&options, "mode") != Some(mode) {
            options = self
                .set("mode", mode)
                .map_err(|error| refused(error, Failure::Unsupported))?;
            if options::current(&options, "mode") != Some(mode) {
                return Err(Failure::Unsupported);
            }
        }
        if let Some(model) = &player.model
            && options::current(&options, "model") != Some(model)
        {
            options = self
                .set("model", model)
                .map_err(|error| refused(error, Failure::NoModel))?;
        }
        // What the model does not know is no choice.
        if let Some(effort) = &player.effort
            && let Some(id) = options::effort(&options)
            && options::choices(&options, id)
                .iter()
                .any(|choice| choice.id == *effort)
        {
            self.set(id, effort)?;
        }
        Ok(())
    }

    fn set(&mut self, id: &str, value: &str) -> Result<Value, Failure> {
        let params = json!({ "sessionId": self.session, "configId": id, "value": value });
        let result = self.request("session/set_config_option", params)?;
        Ok(result["configOptions"].clone())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        let asked = self.agent.request(method, params);
        loop {
            let left = self.end.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Agent(Some(message))) => {
                    if let Some(result) = self.read(asked, message)? {
                        return result.map_err(|error| match error.code {
                            AUTH_REQUIRED => Failure::NotSignedIn,
                            LIMIT => Failure::Limit(error.message),
                            _ => Failure::Failed(error.message),
                        });
                    }
                }
                Ok(Event::Cancel) => return Err(Failure::Cancelled),
                Ok(Event::Agent(None)) | Err(_) => return Err(Failure::unknown()),
            }
        }
    }

    /// The answer to the request `asked`, if this is it.
    fn read(
        &mut self,
        asked: u64,
        message: Message,
    ) -> Result<Option<Result<Value, RpcError>>, Failure> {
        match message {
            Message::Response { id, result } if id == asked => return Ok(Some(result)),
            Message::Response { .. } => {}
            // Also everything that needs the user.
            Message::Request { id, .. } => self.agent.refuse(&id),
            Message::Notification { params, .. } => self.update(&params["update"])?,
        }
        Ok(None)
    }

    fn update(&mut self, update: &Value) -> Result<(), Failure> {
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                let id = update["messageId"].as_str().unwrap_or_default();
                let text = update["content"]["text"].as_str().unwrap_or_default();
                match self.texts.last_mut() {
                    Some((known, all)) if known == id => all.push_str(text),
                    _ => self.texts.push((id.to_owned(), text.to_owned())),
                }
            }
            Some("tool_call" | "tool_call_update") => {
                // What it says before is not the answer.
                self.texts.clear();
                // An attempt is refused. If it was not, the rules do not work.
                let kind = update["kind"].as_str().unwrap_or_default();
                let is_reading = self.may.read
                    && !matches!(kind, "edit" | "delete" | "move" | "execute" | "fetch");
                if update["status"] == "completed" && !is_reading {
                    return Err(Failure::RulesIgnored);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Ends what it may still do, and leaves no conversation behind.
    fn forget(mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        let params = json!({ "sessionId": session });
        self.agent.notify("session/cancel", params.clone());
        let asked = self.agent.request("session/delete", params);
        let end = Instant::now() + GOODBYE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Agent(Some(Message::Response { id, .. }))) if id == asked => return,
                Ok(Event::Agent(Some(Message::Request { id, .. }))) => self.agent.refuse(&id),
                Ok(Event::Agent(None)) | Err(_) => return,
                Ok(_) => {}
            }
        }
    }
}

/// An engine that says no to a choice says more by that than with its words.
fn refused(failure: Failure, meaning: Failure) -> Failure {
    match failure {
        Failure::Failed(_) => meaning,
        failure => failure,
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use super::*;
    use crate::agent::acp::problem;

    /// An engine that follows a script: every method has its answer, and what comes
    /// before it. Returns the answer and what it was asked.
    fn talk(
        player: &Player,
        may: Permissions,
        mut answer: impl FnMut(&str, &Value) -> (Vec<Value>, Result<Value, RpcError>) + Send + 'static,
    ) -> (Result<String, Failure>, Vec<String>) {
        let (agent, asked) = Agent::without_process();
        let (sender, events) = mpsc::channel();
        let script = thread::spawn(move || {
            let mut all = Vec::new();
            for message in asked {
                let Some(method) = message["method"].as_str() else {
                    all.push(format!("answer {}", message["error"]["code"]));
                    continue;
                };
                let value = message["params"]["value"].as_str().unwrap_or_default();
                all.push(format!("{method} {value}").trim().to_owned());
                let Some(id) = message["id"].as_u64() else {
                    continue;
                };
                let (updates, result) = answer(method, &message["params"]);
                for update in updates {
                    let message = if update["ask"].is_null() {
                        Message::Notification {
                            method: "session/update".into(),
                            params: json!({ "update": update }),
                        }
                    } else {
                        Message::Request {
                            id: 7.into(),
                            method: "session/request_permission".into(),
                            params: update,
                        }
                    };
                    let _ = sender.send(Event::Agent(Some(message)));
                }
                let _ = sender.send(Event::Agent(Some(Message::Response { id, result })));
            }
            all
        });
        let task = Task {
            player,
            may,
            folder: Path::new("/"),
            system: "system",
            prompt: "prompt",
        };
        let answer = Talk::new(agent, &events, may).run(&task);
        (answer, script.join().unwrap())
    }

    fn options(mode: &str, model: &str) -> Value {
        json!({ "sessionId": "s", "configOptions": [
            { "id": "mode", "currentValue": mode },
            { "id": "model", "currentValue": model },
            { "id": "effort", "currentValue": "default", "options": [{ "value": "low" }] },
        ] })
    }

    fn says(id: &str, text: &str) -> Value {
        json!({ "sessionUpdate": "agent_message_chunk", "messageId": id, "content": { "text": text } })
    }

    fn opencode(method: &str, params: &Value) -> Value {
        match method {
            "initialize" => {
                json!({ "agentInfo": { "name": "OpenCode", "version": "2.6.7" } })
            }
            "session/new" => options("build", "x/a"),
            "session/set_config_option" if params["configId"] == "model" => {
                options(AGENT, params["value"].as_str().unwrap())
            }
            "session/set_config_option" => options(AGENT, "x/a"),
            "session/prompt" => json!({ "stopReason": "end_turn" }),
            _ => json!({}),
        }
    }

    fn player() -> Player {
        Player {
            engine: Engine::OpenCode,
            model: Some("x/b".into()),
            effort: Some("low".into()),
        }
    }

    const NOTHING: Permissions = Permissions {
        read: false,
        edit: false,
        run: false,
    };

    #[test]
    fn asks_with_the_chosen_model_and_leaves_nothing_behind() {
        let (answer, asked) = talk(&player(), NOTHING, |method, params| {
            let is_prompt = method == "session/prompt";
            let updates = if is_prompt {
                vec![
                    says("1", "Hello "),
                    json!({ "ask": true }),
                    says("1", "you"),
                ]
            } else {
                Vec::new()
            };
            (updates, Ok(opencode(method, params)))
        });
        assert_eq!(answer.as_deref(), Ok("Hello you"));
        assert_eq!(
            asked,
            [
                "initialize",
                "session/new",
                "session/set_config_option nobebot-solo",
                "session/set_config_option x/b",
                "session/set_config_option low",
                "session/prompt",
                // Nobody can be asked.
                "answer -32601",
                // As it was before.
                "session/set_config_option x/a",
                "session/cancel",
                "session/delete",
            ]
        );
    }

    #[test]
    fn does_not_trust_an_engine_that_uses_tools_anyway() {
        let used = |kind: &str, status: &str| json!({ "sessionUpdate": "tool_call", "kind": kind, "status": status });
        let try_it = |may, update: Value| {
            let script = move |method: &str, params: &Value| {
                let updates = if method == "session/prompt" {
                    vec![says("1", "Let me see"), update.clone(), says("2", "Done")]
                } else {
                    Vec::new()
                };
                (updates, Ok(opencode(method, params)))
            };
            talk(&player(), may, script).0
        };
        let read = Permissions {
            read: true,
            ..NOTHING
        };
        assert_eq!(
            try_it(NOTHING, used("read", "completed")),
            Err(Failure::RulesIgnored)
        );
        assert_eq!(
            try_it(NOTHING, used("read", "failed")).as_deref(),
            Ok("Done")
        );
        assert_eq!(
            try_it(read, used("read", "completed")).as_deref(),
            Ok("Done")
        );
        assert_eq!(
            try_it(read, used("execute", "completed")),
            Err(Failure::RulesIgnored)
        );
    }

    #[test]
    fn says_why_there_is_no_answer() {
        let fail = |at: &'static str, code| {
            talk(&player(), NOTHING, move |method, params| {
                let error = problem(code, "why");
                let is_it = at == method || params["configId"] == at;
                let result = if is_it {
                    Err(error)
                } else {
                    Ok(opencode(method, params))
                };
                (Vec::new(), result)
            })
            .0
        };
        assert_eq!(
            fail("session/prompt", -1),
            Err(Failure::Failed("why".into()))
        );
        assert_eq!(
            fail("session/prompt", AUTH_REQUIRED),
            Err(Failure::NotSignedIn)
        );
        assert_eq!(fail("mode", -1), Err(Failure::Unsupported));
        assert_eq!(fail("model", -1), Err(Failure::NoModel));
        // It has said nothing.
        assert_eq!(fail("nowhere", -1), Err(Failure::unknown()));
    }

    #[test]
    fn stops_at_once_when_the_user_wants_it() {
        let (agent, asked) = Agent::without_process();
        let (sender, events) = mpsc::channel();
        sender.send(Event::Cancel).unwrap();
        drop(sender);
        let (player, may) = (player(), NOTHING);
        let task = Task {
            player: &player,
            may,
            folder: Path::new("/"),
            system: "",
            prompt: "",
        };
        let answer = Talk::new(agent, &events, may).run(&task);
        assert_eq!(answer, Err(Failure::Cancelled));
        assert_eq!(asked.iter().count(), 1, "nothing but the first question");
    }

    #[test]
    fn only_engines_without_tools_get_a_task_without_them() {
        let (sender, events) = mpsc::channel();
        let player = Player {
            engine: Engine::Antigravity,
            ..Player::default()
        };
        let task = Task {
            player: &player,
            may: NOTHING,
            folder: Path::new("/"),
            system: "",
            prompt: "",
        };
        assert_eq!(ask(&task, sender, &events), Err(Failure::RulesIgnored));
    }

    #[test]
    fn an_empty_folder_is_gone_afterwards() {
        let folder = EmptyFolder::new().unwrap();
        let path = folder.path().to_owned();
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
        fs::write(path.join("left"), "over").unwrap();
        drop(folder);
        assert!(!path.exists());
    }
}
