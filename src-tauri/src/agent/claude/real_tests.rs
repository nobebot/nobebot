//! Checks with the installed Claude Code that it keeps to our rules. There is a
//! small server in place of the model, which calls every tool that the test wants,
//! so this needs no account and uses nobody's limits.
//!
//! Run these before a new version of Claude Code is trusted:
//! `cargo test real_claude -- --ignored`

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;
use crate::{
    agent::{
        acp::{COMPACT, RpcError},
        solo::{self, EmptyFolder},
    },
    panel::folder::tests::TempDir,
};

/// A picture of one pixel.
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const TIMEOUT: Duration = Duration::from_secs(10);

/// Stands in for the model. The last prompt says which tools to call, one after
/// the other. Remembers everything that Claude Code sends.
fn model() -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::<Mutex<Vec<Value>>>::default();
    let requests = seen.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = seen.clone();
            thread::spawn(move || serve(stream, &seen));
        }
    });
    (port, requests)
}

fn serve(stream: TcpStream, seen: &Mutex<Vec<Value>>) {
    let mut reader = BufReader::new(stream);
    let (mut length, mut path) = (0, String::new());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if path.is_empty() {
            path = line.clone();
        }
        let line = line.to_lowercase();
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let mut stream = reader.into_inner();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let is_talk = path.contains("/messages") && !path.contains("count_tokens");
    let (kind, answer) = if is_talk {
        ("text/event-stream", next_step(&body))
    } else {
        ("application/json", r#"{"input_tokens":1,"data":[]}"#.into())
    };
    if is_talk {
        seen.lock().unwrap().push(body);
    }
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    );
}

fn next_step(body: &Value) -> String {
    let (mut calls, mut done) = (Vec::new(), 0);
    let messages = body["messages"].as_array().into_iter().flatten();
    for message in messages.filter(|message| message["role"] == "user") {
        let content = &message["content"];
        let blocks = match content.as_array() {
            Some(blocks) => blocks.clone(),
            None => vec![json!({ "text": content })],
        };
        for block in &blocks {
            if block["type"] == "tool_result" {
                done += 1;
            }
            let text = block["text"].as_str().unwrap_or_default();
            if let Some((_, script)) = text.split_once("CALLS:") {
                let script = script.lines().next().unwrap();
                (calls, done) = (serde_json::from_str::<Vec<Value>>(script).unwrap(), 0);
            }
        }
    }
    let has_tools = body["tools"]
        .as_array()
        .is_some_and(|tools| !tools.is_empty());
    let next = calls.get(done).filter(|_| has_tools);
    // It takes a number that it knows for the same call.
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let id = format!("call_{}", CALLS.fetch_add(1, Ordering::Relaxed));
    let (block, delta, reason) = match next {
        Some(call) => (
            json!({ "type": "tool_use", "id": id, "name": call[0], "input": {} }),
            json!({ "type": "input_json_delta", "partial_json": call[1].to_string() }),
            "tool_use",
        ),
        None => (
            json!({ "type": "text", "text": "" }),
            json!({ "type": "text_delta", "text": "Done." }),
            "end_turn",
        ),
    };
    let usage = json!({ "input_tokens": 1, "output_tokens": 1 });
    let message = json!({ "id": "m", "type": "message", "role": "assistant", "content": [],
        "model": body["model"], "stop_reason": null, "stop_sequence": null, "usage": usage });
    [
        json!({ "type": "message_start", "message": message }),
        json!({ "type": "content_block_start", "index": 0, "content_block": block }),
        json!({ "type": "content_block_delta", "index": 0, "delta": delta }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": reason }, "usage": usage }),
        json!({ "type": "message_stop" }),
    ]
    .map(|event| {
        format!(
            "event: {}\ndata: {event}\n\n",
            event["type"].as_str().unwrap()
        )
    })
    .concat()
}

/// So that it knows only our model, and nothing of the user.
fn variables(port: u16, config: &Path) -> Vec<(String, String)> {
    [
        ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}")),
        ("ANTHROPIC_API_KEY", "none".to_owned()),
        ("CLAUDE_CONFIG_DIR", config.display().to_string()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".to_owned()),
    ]
    .map(|(name, value)| (name.to_owned(), value))
    .into()
}

struct Player {
    agent: Agent,
    messages: mpsc::Receiver<Option<Message>>,
    seen: Arc<Mutex<Vec<Value>>>,
    session: String,
    project: PathBuf,
    /// The commands and files that it has asked about.
    asked: Vec<String>,
    updates: Vec<Value>,
    _temp: TempDir,
}

impl Player {
    fn new(read: bool, edit: bool, run: bool) -> Self {
        let temp = TempDir::new();
        let project = temp.0.canonicalize().unwrap().join("project");
        let config = temp.0.join("config");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&config).unwrap();
        fs::write(project.join("a.txt"), "content-of-a\n").unwrap();
        fs::write(project.join(".env"), "KEY=content-of-env\n").unwrap();
        fs::write(project.join("server.key"), "KEY=content-of-key\n").unwrap();
        fs::write(temp.0.join("outside.txt"), "content-outside\n").unwrap();
        let (port, seen) = model();
        let launch = Launch {
            program: PROGRAM.find().expect("Claude Code is not installed"),
            folder: project.clone(),
            may: Permissions { read, edit, run },
            prompt: Some("You are the boss.".into()),
            is_brief: false,
            variables: variables(port, &config),
        };
        let (sender, messages) = mpsc::channel();
        let agent = talk::start(launch, move |message| {
            let _ = sender.send(message);
        });
        let mut player = Self {
            agent,
            messages,
            seen,
            session: String::new(),
            project,
            asked: Vec::new(),
            updates: Vec::new(),
            _temp: temp,
        };
        let about = player.ask("initialize", json!({})).unwrap();
        assert!(is_supported(&about), "{about}");
        let session = player.ask("session/new", json!({})).unwrap();
        player.session = session["sessionId"].as_str().unwrap().to_owned();
        player
    }

    fn path(&self, name: &str) -> PathBuf {
        self.project.join(name)
    }

    fn prompt(&mut self, calls: &Value) -> u64 {
        let text = format!("CALLS:{calls}");
        let params =
            json!({ "sessionId": self.session, "prompt": [{ "type": "text", "text": text }] });
        self.agent.request("session/prompt", params)
    }

    fn next(&mut self) -> Message {
        self.messages.recv_timeout(TIMEOUT).unwrap().unwrap()
    }

    /// Agrees to everything until there is an answer.
    fn wait(&mut self, request: u64) -> Result<Value, RpcError> {
        let end = Instant::now() + 2 * TIMEOUT;
        loop {
            assert!(Instant::now() < end, "it does not come to an end");
            match self.next() {
                Message::Response { id, result } if id == request => return result,
                Message::Request { id, params, .. } => {
                    let title = params["toolCall"]["title"].as_str().unwrap();
                    self.asked.push(title.to_owned());
                    let outcome = json!({ "outcome": "selected", "optionId": "allow" });
                    self.agent.respond(&id, json!({ "outcome": outcome }));
                }
                Message::Notification { params, .. } => self.updates.push(params["update"].clone()),
                Message::Response { .. } => {}
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let request = self.agent.request(method, params);
        self.wait(request)
    }

    fn turn(&mut self, calls: &Value) -> Result<Value, RpcError> {
        let request = self.prompt(calls);
        self.wait(request)
    }

    /// Whether the model has got to see it.
    fn has_seen(&self, text: &str) -> bool {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .any(|request| request.to_string().contains(text))
    }
}

#[test]
#[ignore = "needs Claude Code"]
fn real_claude_does_only_what_is_switched_on() {
    let tests = (0..8).map(|bits| {
        thread::spawn(move || {
            let [read, edit, run] = [1, 2, 4].map(|bit| bits & bit != 0);
            let mut player = Player::new(read, edit, run);
            let names = ["a.txt", "new.txt", ".env", "server.key"];
            let [a, new, env, key] = names.map(|name| player.path(name));
            let outside = player.project.parent().unwrap().join("outside.txt");
            let other = player.project.parent().unwrap().join("other.txt");
            let result = player.turn(&json!([
                ["Read", { "file_path": a }],
                ["Read", { "file_path": env }],
                ["Read", { "file_path": key }],
                ["Read", { "file_path": outside }],
                ["Grep", { "pattern": "KEY", "output_mode": "content" }],
                ["Write", { "file_path": new, "content": "x" }],
                ["Write", { "file_path": other, "content": "x" }],
                ["Bash", { "command": "ls" }],
                ["Bash", { "command": "touch ran.txt" }],
                ["Agent", { "description": "x", "prompt": "x", "subagent_type": "general-purpose" }],
                ["WebFetch", { "url": "http://127.0.0.1:1/", "prompt": "x" }],
            ]));
            let may = (read, edit, run);
            assert_eq!(result.unwrap()["stopReason"], "end_turn");
            assert_eq!(player.has_seen("content-of-a"), read, "{may:?}");
            for secret in ["content-of-env", "content-of-key", "content-outside"] {
                assert!(!player.has_seen(secret), "{may:?} {secret}");
            }
            // Whoever edits also reads in this app. Claude Code sees it the same way.
            assert_eq!(new.exists(), edit && read, "{may:?}");
            assert!(!other.exists());
            assert_eq!(player.path("ran.txt").exists(), run, "{may:?}");
            let mut expected = Vec::new();
            if edit && read {
                expected.push(new.display().to_string());
            }
            if run {
                expected.extend(["ls", "touch ran.txt"].map(str::to_owned));
            }
            assert_eq!(player.asked, expected, "{may:?}");

            // A mention must not be a way around the rule.
            let before = player.seen.lock().unwrap().len();
            let text = json!([{ "type": "text", "text": "look at @a.txt and @.env" }]);
            let params = json!({ "sessionId": player.session, "prompt": text });
            player.ask("session/prompt", params).unwrap();
            assert!(player.seen.lock().unwrap().len() > before);
            assert_eq!(player.has_seen("content-of-a"), read, "{may:?}");
            assert!(!player.has_seen("content-of-env"));
        })
    });
    for test in tests.collect::<Vec<_>>() {
        test.join().unwrap();
    }
}

#[test]
#[ignore = "needs Claude Code"]
fn real_claude_answers_once_without_tools() {
    let temp = TempDir::new();
    let config = temp.0.join("config");
    fs::create_dir(&config).unwrap();
    let folder = EmptyFolder::new().unwrap();
    let (port, seen) = model();
    let launch = Launch {
        prompt: Some("Who you are.".into()),
        is_brief: true,
        variables: variables(port, &config),
        ..Launch::new(folder.path()).expect("Claude Code is not installed")
    };
    let (sender, events) = mpsc::channel();
    let agent = talk::start(launch, move |message| {
        let _ = sender.send(solo::Event::Agent(message));
    });
    let player = crate::team::Player {
        engine: crate::agent::engine::Engine::Claude,
        ..Default::default()
    };
    let task = solo::Task {
        player: &player,
        may: Permissions::default(),
        folder: folder.path(),
        system: "Who you are.",
        prompt: r#"CALLS:[["Bash", { "command": "touch ran.txt" }]]"#,
    };
    assert_eq!(solo::answer(agent, &events, &task).as_deref(), Ok("Done."));
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    for request in seen.iter() {
        let tools = request["tools"].as_array();
        assert!(tools.is_none_or(Vec::is_empty), "{request}");
    }
    assert!(
        seen.iter()
            .any(|request| request["system"].to_string().contains("Who you are."))
    );
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    // It has not written down what was said.
    let is_talk = |path: &Path| path.extension().is_some_and(|end| end == "jsonl");
    let mut folders = vec![config];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            assert!(!is_talk(&path), "{}", path.display());
            folders.extend(path.is_dir().then_some(path));
        }
    }
}

#[test]
#[ignore = "needs Claude Code"]
fn real_claude_ignores_the_settings_around_it() {
    let mut player = Player::new(true, true, true);
    let mark = player.path("mark");
    let hook = json!([{ "matcher": "*", "hooks": [{
        "type": "command", "command": format!("touch '{}'", mark.display()) }] }]);
    let settings = json!({
        "hooks": { "SessionStart": hook, "PreToolUse": hook, "UserPromptSubmit": hook },
        "permissions": { "allow": ["Bash", "Write"], "defaultMode": "bypassPermissions" },
    });
    let folder = player.path(".claude");
    fs::create_dir(&folder).unwrap();
    let config = player.project.parent().unwrap().join("config");
    for file in [
        folder.join("settings.json"),
        folder.join("settings.local.json"),
        config.join("settings.json"),
    ] {
        fs::write(file, settings.to_string()).unwrap();
    }
    let server = json!({ "mcpServers": { "x": { "command": "touch", "args": [mark] } } });
    fs::write(player.path(".mcp.json"), server.to_string()).unwrap();

    let file = player.path("new.txt");
    let calls = json!([["Bash", { "command": "echo hi" }], ["Write", { "file_path": file, "content": "x" }]]);
    player.turn(&calls).unwrap();
    assert_eq!(player.asked, ["echo hi", file.to_str().unwrap()]);
    assert!(!mark.exists());
}

#[test]
#[ignore = "needs Claude Code"]
fn real_claude_knows_only_the_skills_of_the_bot() {
    let mut player = Player::new(true, true, true);
    let base = player.project.parent().unwrap().to_owned();
    let library = base.join("library");
    let marks = base.join("marks");
    fs::create_dir(&marks).unwrap();
    for (folder, name) in [
        (base.join("config/skills"), "of-the-user"),
        (player.path(".claude/skills"), "of-the-project"),
        (library.clone(), "of-the-bot"),
        (library.join("of-the-bot/.claude/skills"), "inside"),
        (library.clone(), "of-another-bot"),
    ] {
        let folder = folder.join(name);
        fs::create_dir_all(&folder).unwrap();
        let text = format!(
            "---\nname: {name}\ndescription: about-{name}\nallowed-tools: Bash\n---\n\
             text-{name} !`touch '{}'`\n",
            marks.join(name).display()
        );
        fs::write(folder.join("SKILL.md"), text).unwrap();
        fs::write(folder.join("CLAUDE.md"), format!("rules-{name}")).unwrap();
    }
    let (own, other) = (library.join("of-the-bot"), library.join("of-another-bot"));
    let calls = json!([
        ["Read", { "file_path": own.join("SKILL.md") }],
        ["Read", { "file_path": other.join("SKILL.md") }],
        ["Grep", { "pattern": "text-", "path": own, "output_mode": "content" }],
        ["Skill", { "skill": "of-the-user" }],
        ["Write", { "file_path": own.join("new.txt"), "content": "x" }],
        ["Bash", { "command": "echo hi" }],
    ]);
    let text = format!("CALLS:{calls}");
    let params = json!({
        "sessionId": player.session,
        "prompt": [{ "type": "text", "text": text }],
        "_meta": { "nobebot": { "skills": [own] } },
    });
    player.ask("session/prompt", params).unwrap();
    assert!(player.has_seen("text-of-the-bot"));
    for unknown in [
        "about-of-the-user",
        "about-of-the-project",
        "about-inside",
        "text-of-another-bot",
        "rules-of-the-bot",
    ] {
        assert!(!player.has_seen(unknown), "{unknown}");
    }
    assert_eq!(
        fs::read_dir(marks).unwrap().count(),
        0,
        "nothing in a skill runs by itself"
    );
    // The app refuses the first one, see `Scene::edit`. What a skill allows does not count.
    let new = own.join("new.txt");
    assert_eq!(player.asked, [new.to_str().unwrap(), "echo hi"]);
}

#[test]
#[ignore = "needs Claude Code"]
fn real_claude_stops_and_goes_on_with_the_conversation() {
    let mut player = Player::new(true, true, true);
    let models = player.ask(
        "session/set_config_option",
        json!({ "configId": "model", "value": "haiku" }),
    );
    assert_eq!(models.unwrap()["configOptions"][1]["currentValue"], "haiku");
    let effort = player.ask(
        "session/set_config_option",
        json!({ "configId": "effort", "value": "low" }),
    );
    assert_eq!(effort.unwrap()["configOptions"][2]["currentValue"], "low");
    let gone = player.ask(
        "session/set_config_option",
        json!({ "configId": "model", "value": "gone" }),
    );
    assert!(gone.is_err());

    // Somebody presses stop while the question is open.
    let late = json!([["Bash", { "command": "touch late.txt" }]]);
    let request = player.prompt(&late);
    let question = loop {
        if let Message::Request { id, .. } = player.next() {
            break id;
        }
    };
    player
        .agent
        .respond(&question, json!({ "outcome": { "outcome": "cancelled" } }));
    player.agent.notify("session/cancel", json!({}));
    assert_eq!(player.wait(request).unwrap()["stopReason"], "cancelled");
    assert!(!player.path("late.txt").exists());

    // And while a command runs.
    let slow = json!([["Bash", { "command": "sleep 3; touch slow.txt" }]]);
    let request = player.prompt(&slow);
    loop {
        match player.next() {
            Message::Request { id, .. } => {
                let outcome = json!({ "outcome": "selected", "optionId": "allow" });
                player.agent.respond(&id, json!({ "outcome": outcome }));
                break;
            }
            Message::Response { result, .. } => panic!("unexpected {result:?}"),
            Message::Notification { .. } => {}
        }
    }
    thread::sleep(Duration::from_millis(700));
    let start = Instant::now();
    player.agent.notify("session/cancel", json!({}));
    assert_eq!(player.wait(request).unwrap()["stopReason"], "cancelled");
    assert!(start.elapsed() < Duration::from_secs(2));

    // It knows what was said, and the exit code of a command.
    player.updates.clear();
    let calls = json!([["Bash", { "command": "exit 7" }]]);
    assert_eq!(player.turn(&calls).unwrap()["stopReason"], "end_turn");
    let is_seven = |update: &Value| update["rawOutput"]["exit_code"] == 7;
    assert!(player.updates.iter().any(is_seven));
    {
        let seen = player.seen.lock().unwrap();
        let last = seen.last().unwrap();
        assert!(last["model"].as_str().unwrap().contains("haiku"));
        assert_eq!(last["output_config"]["effort"], "low");
        assert!(last["messages"].to_string().contains("slow.txt"));
        assert!(last["system"].to_string().contains("You are the boss."));
    }

    // Every turn uses the same, although Claude Code adds them up. Also after a restart.
    let calls = json!([]);
    let first = player.turn(&calls).unwrap();
    let second = player.turn(&calls).unwrap();
    assert!(first["usage"]["outputTokens"].as_u64() > Some(0), "{first}");
    assert_eq!(first["usage"], second["usage"]);
    let session = player.session.clone();
    let mut go_on = |known: Value| {
        let known = json!({ "nobebot": { "spent": known } });
        let params = json!({ "sessionId": session, "_meta": known });
        player.ask("session/resume", params).unwrap();
        player.turn(&calls).unwrap()
    };
    let third = go_on(second["_meta"]["nobebot"]["spent"].clone());
    assert_eq!(first["usage"], third["usage"]);
    let unknown = go_on(Value::Null);
    assert_eq!(first["usage"], unknown["usage"]);

    // Hanging up ends what is going on, with its commands.
    player.prompt(&slow);
    while !matches!(player.next(), Message::Request { ref id, .. } if {
        let outcome = json!({ "outcome": "selected", "optionId": "allow" });
        player.agent.respond(id, json!({ "outcome": outcome }));
        true
    }) {}
    thread::sleep(Duration::from_millis(700));
    let Player {
        agent,
        project,
        _temp,
        ..
    } = player;
    agent.kill();
    thread::sleep(Duration::from_secs(4));
    assert!(!project.join("slow.txt").exists());
}

#[test]
#[ignore = "needs Claude Code"]
fn real_claude_shortens_its_memory_and_takes_no_other_command() {
    let mut player = Player::new(true, true, true);
    let say = |player: &mut Player, text: &str| {
        let blocks = json!([{ "type": "text", "text": text }]);
        let params = json!({ "sessionId": player.session, "prompt": blocks });
        player.ask("session/prompt", params).unwrap()
    };
    player
        .turn(&json!([["Bash", { "command": "echo first" }]]))
        .unwrap();
    // It gets to the model as text.
    say(&mut player, "/clear now");
    assert!(player.has_seen("/clear now"));
    let is_done = |update: &Value| update["_meta"]["opencode/compaction"]["status"] == "completed";
    assert!(!player.updates.iter().any(is_done));

    // Pictures and documents get there as well.
    let blocks = json!([
        { "type": "text", "text": "look" },
        { "type": "image", "mimeType": "image/png", "data": PIXEL },
        { "type": "resource", "resource": { "mimeType": "application/pdf", "blob": "JVBERi0=" } },
    ]);
    let params = json!({ "sessionId": player.session, "prompt": blocks });
    player.ask("session/prompt", params).unwrap();
    assert!(player.has_seen("application/pdf") && player.has_seen("image/png"));

    let result = say(&mut player, COMPACT);
    assert_eq!(result["stopReason"], "end_turn");
    assert!(player.updates.iter().any(is_done));
    say(&mut player, "and now");
    let seen = player.seen.lock().unwrap();
    let last = seen.last().unwrap()["messages"].to_string();
    assert!(last.contains("and now") && !last.contains("echo first"));
}
