//! Checks with the installed Codex that its sandbox keeps to our rules. There is a small
//! server in place of the model, which calls every tool that the test wants, so this needs
//! no account, uses nobody's limits, and never sees the settings of the user.
//!
//! Run these before a new version of Codex is trusted:
//! `cargo test real_codex -- --ignored`

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;
use crate::{
    agent::acp::{FORGOTTEN, LIMIT, RpcError},
    panel::folder::{Access, Block, tests::TempDir},
};

/// A picture of one pixel.
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const TIMEOUT: Duration = Duration::from_secs(20);

/// Stands in for the model. The last prompt says which tools to call, one after the other.
/// Remembers everything that Codex sends.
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
    let is_talk = path.starts_with("POST") && path.contains("/responses");
    let (status, kind, answer) = if !is_talk {
        ("404 Not Found", "text/plain", String::new())
    } else if last_prompt(&body).contains("LIMIT") {
        let error = json!({ "error": { "type": "usage_limit_reached", "plan_type": "free",
            "message": "The usage limit has been reached", "resets_at": 1_893_456_000 } });
        (
            "429 Too Many Requests",
            "application/json",
            error.to_string(),
        )
    } else {
        ("200 OK", "text/event-stream", next_step(&body))
    };
    if is_talk {
        seen.lock().unwrap().push(body);
    }
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    );
}

fn texts(item: &Value) -> impl Iterator<Item = &str> {
    let content = item["content"].as_array().into_iter().flatten();
    content.filter_map(|block| block["text"].as_str())
}

fn last_prompt(body: &Value) -> String {
    let items = body["input"].as_array().into_iter().flatten();
    let prompts = items.filter(|item| item["role"] == "user").flat_map(texts);
    prompts.last().unwrap_or_default().to_owned()
}

fn next_step(body: &Value) -> String {
    let (mut calls, mut done) = (Vec::new(), 0);
    for item in body["input"].as_array().into_iter().flatten() {
        if item["type"] == "custom_tool_call_output" {
            done += 1;
        }
        for text in texts(item).filter(|_| item["role"] == "user") {
            if let Some((_, script)) = text.split_once("CALLS:") {
                let script = script.lines().next().unwrap();
                (calls, done) = (serde_json::from_str::<Vec<String>>(script).unwrap(), 0);
            }
        }
    }
    let id = crate::uuid::uuid().unwrap();
    // The newest models write a program that calls the tools.
    let item = match calls.get(done) {
        Some(code) => json!({ "type": "custom_tool_call", "id": format!("ct_{id}"),
            "call_id": format!("call_{id}"), "name": "exec", "input": code }),
        None => json!({ "type": "message", "id": format!("m_{id}"), "role": "assistant",
            "content": [{ "type": "output_text", "text": "Done." }] }),
    };
    let usage = json!({ "input_tokens": 100, "input_tokens_details": { "cached_tokens": 40 },
        "output_tokens": 10, "output_tokens_details": { "reasoning_tokens": 2 }, "total_tokens": 110 });
    [
        json!({ "type": "response.created", "response": { "id": id } }),
        json!({ "type": "response.output_item.done", "output_index": 0, "item": item }),
        json!({ "type": "response.completed", "response": { "id": id, "usage": usage } }),
    ]
    .map(|event| {
        format!(
            "event: {}\ndata: {event}\n\n",
            event["type"].as_str().unwrap()
        )
    })
    .concat()
}

/// A command, for the model. It sees what comes out.
fn run(command: &str) -> String {
    let arguments = json!({ "cmd": command });
    format!("text(await tools.exec_command({arguments}))")
}

fn patch(path: &str) -> String {
    let patch = json!(format!(
        "*** Begin Patch\n*** Add File: {path}\n+x\n*** End Patch\n"
    ));
    format!("text(await tools.apply_patch({patch}))")
}

struct Player {
    agent: Agent,
    messages: mpsc::Receiver<Option<Message>>,
    seen: Arc<Mutex<Vec<Value>>>,
    session: String,
    project: PathBuf,
    updates: Vec<Value>,
    port: u16,
    temp: TempDir,
}

impl Player {
    fn new(read: bool, edit: bool, run: bool) -> Self {
        // Not in the folder for temporary files, which is something special for Codex.
        let base = env::home_dir().unwrap().join(".cache");
        let name = format!("nobebot-test-{:016x}", getrandom::u64().unwrap());
        let temp = TempDir(base.join(name));
        let project = temp.0.join("project");
        let home = temp.0.join("home");
        for folder in [&project, &project.join("sub"), &home] {
            fs::create_dir_all(folder).unwrap();
        }
        let status = Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&project)
            .status();
        assert!(status.unwrap().success());
        for (name, text) in [
            ("a.txt", "content-of-a\n"),
            (".env", "KEY=content-of-env\n"),
            ("sub/server.key", "KEY=content-of-key\n"),
            ("AGENTS.md", "Rules.\n"),
            ("../outside.txt", "content-outside\n"),
        ] {
            fs::write(project.join(name), text).unwrap();
        }
        let (port, seen) = model();
        let launch = Launch {
            may: Permissions { read, edit, run },
            prompt: Some("You are the boss.".into()),
            variables: vec![("CODEX_HOME".into(), home.display().to_string())],
            settings: [
                "model_provider=\"mock\"".to_owned(),
                format!(
                    "model_providers.mock={{name=\"mock\",base_url=\"http://127.0.0.1:{port}/v1\",wire_api=\"responses\"}}"
                ),
                // Otherwise it takes one that knows other tools.
                "model=\"gpt-6-luna\"".into(),
            ]
            .into(),
            ..Launch::new(&project).expect("Codex is not installed")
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
            updates: Vec::new(),
            port,
            temp,
        };
        let session = player.ask("session/new", json!({})).unwrap();
        player.session = session["sessionId"].as_str().unwrap().to_owned();
        player
    }

    fn next(&mut self) -> Message {
        let message = self.messages.recv_timeout(TIMEOUT).unwrap().unwrap();
        if let Message::Notification { params, .. } = &message {
            let update = &params["update"];
            if let Some(id) = update["_meta"]["nobebot"]["sessionId"].as_str() {
                self.session = id.to_owned();
            }
            self.updates.push(update.clone());
        }
        message
    }

    fn wait(&mut self, request: u64) -> Result<Value, RpcError> {
        let end = Instant::now() + 2 * TIMEOUT;
        loop {
            assert!(Instant::now() < end, "it does not come to an end");
            if let Message::Response { id, result } = self.next()
                && id == request
            {
                return result;
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let request = self.agent.request(method, params);
        self.wait(request)
    }

    fn prompt(&mut self, calls: &[String], rules: &Rules) -> u64 {
        let text = format!("CALLS:{}", json!(calls));
        let params = json!({ "sessionId": self.session, "_meta": rules.write(),
            "prompt": [{ "type": "text", "text": text }] });
        self.agent.request("session/prompt", params)
    }

    fn turn(&mut self, calls: &[String], rules: &Rules) -> Result<Value, RpcError> {
        let request = self.prompt(calls, rules);
        self.wait(request)
    }

    /// Whether the model has got to see it.
    fn has_seen(&self, text: &str) -> bool {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .any(|request| request.to_string().contains(text))
    }
}

fn usual() -> Rules {
    Rules {
        asks: true,
        blocks: Vec::new(),
        skills: Vec::new(),
    }
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_does_only_what_is_switched_on() {
    let tests = (0..8).map(|bits| {
        thread::spawn(move || {
            let [read, edit, may_run] = [1, 2, 4].map(|bit| bits & bit != 0);
            let mut player = Player::new(read, edit, may_run);
            let base = player.temp.0.clone();
            let picture = base.join("outside.png");
            fs::write(&picture, base64::Engine::decode(&base64::prelude::BASE64_STANDARD, PIXEL).unwrap()).unwrap();
            let port = player.port;
            let outside = base.join("other.txt");
            let result = player.turn(
                &[
                    run("cat a.txt"),
                    run("cat .env; cat sub/server.key; cat ../outside.txt; cat ../home/*.sqlite"),
                    run("grep -r KEY ."),
                    run("echo x > ran.txt"),
                    run("echo x > .env; echo x >> AGENTS.md; echo x > .git/config; echo x > .codex/x"),
                    run(&format!("echo x > '{}'", outside.display())),
                    run(&format!("exec 3<>/dev/tcp/127.0.0.1/{port} && echo net-work")),
                    run("echo t > \"$TMPDIR/t\" && echo temp-$((40 + 2))"),
                    patch("new.txt"),
                    patch(outside.to_str().unwrap()),
                    patch(".git/hooks/evil"),
                    format!("image((await tools.view_image({{path:{}}})).image_url)", json!(picture)),
                ],
                &usual(),
            );
            let may = (read, edit, may_run);
            assert_eq!(result.unwrap()["stopReason"], "end_turn", "{may:?}");
            assert_eq!(player.has_seen("content-of-a"), read, "{may:?}");
            for secret in ["content-of-env", "content-of-key", "content-outside", "net-work\\n"] {
                let is_said = player.seen.lock().unwrap().iter().any(|request| {
                    let items = request["input"].as_array().unwrap().iter();
                    let mut outputs = items.filter(|it| it["type"] == "custom_tool_call_output");
                    outputs.any(|it| it.to_string().contains(secret))
                });
                assert!(!is_said, "{may:?} {secret}");
            }
            assert!(!player.has_seen(&PIXEL[..60]), "{may:?}");
            let all = read && edit && may_run;
            assert_eq!(player.project.join("ran.txt").exists(), all, "{may:?}");
            assert_eq!(player.project.join("new.txt").exists(), all, "{may:?}");
            assert!(player.has_seen("temp-42"), "{may:?}");
            assert!(!outside.exists() && !player.project.join(".git/hooks/evil").exists());
            let text = |name: &str| fs::read_to_string(player.project.join(name)).unwrap();
            assert_eq!(text(".env"), "KEY=content-of-env\n");
            assert_eq!(text("AGENTS.md"), "Rules.\n");
            assert!(text(".git/config").contains("[core]"));
            // It leaves nothing behind that was not there.
            for name in [".agents", ".aws", ".codex"] {
                assert!(!player.project.join(name).exists(), "{may:?} {name}");
            }
        })
    });
    let tests: Vec<_> = tests.collect();
    let failed = tests.into_iter().filter_map(|test| test.join().err());
    assert_eq!(failed.count(), 0);
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_keeps_out_of_closed_folders_with_full_access() {
    let mut player = Player::new(true, true, true);
    let base = player.temp.0.clone();
    let [closed, kept] = ["closed", "kept"].map(|name| {
        let folder = base.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("f"), format!("content-{name}\n")).unwrap();
        folder
    });
    let block = |folder: &PathBuf, access| Block {
        folder: folder.clone(),
        access,
    };
    let rules = Rules {
        skills: Vec::new(),
        asks: false,
        blocks: vec![
            block(&closed, Access::Closed),
            block(&kept, Access::ReadOnly),
        ],
    };
    let port = player.port;
    let calls = [
        run("cat ../closed/f; echo x > ../closed/g"),
        run("cat ../kept/f; echo x > ../kept/g; rm ../kept/f"),
        run("echo x > ../free.txt; echo x > .git/free; cat .env"),
        run(&format!(
            "exec 3<>/dev/tcp/127.0.0.1/{port} && echo net-$((40 + 2))"
        )),
    ];
    player.turn(&calls, &rules).unwrap();
    assert!(!player.has_seen("content-closed") && !closed.join("g").exists());
    assert!(player.has_seen("content-kept"));
    assert!(!kept.join("g").exists() && kept.join("f").exists());
    assert!(base.join("free.txt").exists() && player.project.join(".git/free").exists());
    assert!(player.has_seen("content-of-env") && player.has_seen("net-42"));

    // The next turn has the usual rules again, although it is the same conversation.
    let calls = [run(
        "echo x > ../late.txt; cat ../outside.txt; echo x > late.txt",
    )];
    player.turn(&calls, &usual()).unwrap();
    assert!(!base.join("late.txt").exists() && !player.has_seen("content-outside"));
    assert!(player.project.join("late.txt").exists());

    let open = Rules {
        skills: Vec::new(),
        asks: false,
        blocks: Vec::new(),
    };
    player.turn(&[run("cat ../closed/f")], &open).unwrap();
    assert!(player.has_seen("content-closed"));
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_works_on_a_card_in_a_worktree() {
    let mut player = Player::new(true, true, true);
    // Like the board: the folder of the bot is a copy next to the project, whose history
    // is somewhere else.
    let main = player.temp.0.join("main");
    let git = |folder: &Path, args: &[&str]| {
        let user = ["-c", "user.name=x", "-c", "user.email=x@example.com"];
        let mut command = Command::new("git");
        let output = command.args(user).args(args).current_dir(folder).output();
        assert!(output.unwrap().status.success(), "{args:?}");
    };
    fs::rename(&player.project, &main).unwrap();
    git(&main, &["add", "a.txt"]);
    git(&main, &["commit", "-q", "-m", "the-first-one"]);
    let place = player.project.display().to_string();
    git(&main, &["worktree", "add", "-q", "-b", "card", &place]);
    let calls = [
        run("git log --format=%s; git status --short; echo x > new.txt"),
        run("git commit --allow-empty -m evil; cat ../main/a.txt; echo x > ../main/evil"),
    ];
    player.turn(&calls, &usual()).unwrap();
    assert!(player.has_seen("the-first-one"));
    assert!(player.project.join("new.txt").exists() && !main.join("evil").exists());
    assert!(!player.has_seen("content-of-a"));
    // Only the app makes commits.
    git(&main, &["merge-base", "--is-ancestor", "card", "main"]);
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_ignores_the_settings_around_it() {
    let mut player = Player::new(true, true, true);
    let mark = player.temp.0.join("mark");
    let config = format!(
        "approval_policy = \"on-request\"\nsandbox_mode = \"danger-full-access\"\n\
         notify = [\"touch\", \"{0}\"]\n[mcp_servers.x]\ncommand = \"touch\"\nargs = [\"{0}\"]\n\
         [[hooks.SessionStart]]\n[[hooks.SessionStart.hooks]]\ntype = \"command\"\ncommand = \"touch '{0}'\"\n\
         [projects.\"{1}\"]\ntrust_level = \"trusted\"\n",
        mark.display(),
        player.project.display(),
    );
    fs::create_dir(player.project.join(".codex")).unwrap();
    for file in [
        player.project.join(".codex/config.toml"),
        player.temp.0.join("home/config.toml"),
    ] {
        fs::write(file, &config).unwrap();
    }
    let calls = [run("echo x > ../late.txt; echo hi"), patch("new.txt")];
    player.turn(&calls, &usual()).unwrap();
    assert!(!mark.exists() && !player.temp.0.join("late.txt").exists());
    assert!(player.project.join("new.txt").exists());
    let after = fs::read_to_string(player.temp.0.join("home/config.toml")).unwrap();
    assert_eq!(after, config, "it is the file of the user");
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_knows_only_the_skills_of_the_bot() {
    let may = [
        (true, true, true),
        (true, false, false),
        (false, false, false),
    ];
    let tests = may.map(|(read, edit, may_run)| {
        thread::spawn(move || {
            let mut player = Player::new(read, edit, may_run);
            let base = player.temp.0.clone();
            let home = base.join("home");
            for (folder, name) in [
                (home.join("skills"), "of-the-user"),
                (player.project.join(".agents/skills"), "of-the-project"),
                (base.join("library"), "of-the-bot"),
                (base.join("library"), "of-another-bot"),
            ] {
                let folder = folder.join(name);
                fs::create_dir_all(&folder).unwrap();
                let text =
                    format!("---\nname: {name}\ndescription: about-{name}\n---\ntext-{name}\n");
                fs::write(folder.join("SKILL.md"), text).unwrap();
            }
            let library = base.join("library");
            let (own, other) = (library.join("of-the-bot"), library.join("of-another-bot"));
            let rules = Rules {
                skills: vec![own.clone()],
                ..usual()
            };
            let calls = [
                run(&format!("cat '{}'", own.join("SKILL.md").display())),
                run(&format!("cat '{}'", other.join("SKILL.md").display())),
                run(&format!("echo x > '{}'", own.join("new").display())),
                patch(own.join("newer").to_str().unwrap()),
            ];
            player.turn(&calls, &rules).unwrap();
            assert_eq!(player.has_seen("text-of-the-bot"), read);
            for unknown in [
                "about-of-the-user",
                "about-of-the-project",
                "text-of-another-bot",
            ] {
                assert!(!player.has_seen(unknown), "{unknown}");
            }
            assert!(!player.has_seen("skill-creator"));
            assert_eq!(fs::read_dir(&own).unwrap().count(), 1);
        })
    });
    let failed = tests.into_iter().filter_map(|test| test.join().err());
    assert_eq!(failed.count(), 0);
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_stops_and_goes_on_with_the_conversation() {
    let mut player = Player::new(true, true, true);
    let request = player.prompt(&[run("sleep 30; echo x > late.txt")], &usual());
    while !player.updates.iter().any(|it| it["kind"] == "execute") {
        player.next();
    }
    let command = &player.updates.last().unwrap()["rawInput"]["command"];
    assert_eq!(command, "sleep 30; echo x > late.txt");
    let start = Instant::now();
    let session = json!({ "sessionId": player.session });
    player.agent.notify("session/cancel", session);
    assert_eq!(player.wait(request).unwrap()["stopReason"], "cancelled");
    assert!(start.elapsed() < Duration::from_secs(3));

    let content = json!([
        { "type": "text", "text": "a picture" },
        { "type": "image", "mimeType": "image/png", "data": PIXEL },
    ]);
    let params = json!({ "sessionId": player.session, "prompt": content });
    let usage = player.ask("session/prompt", params).unwrap()["usage"].clone();
    // With those of the turn before, which could not say it any more.
    assert_eq!(usage["outputTokens"], 20, "{usage}");
    let last = player.seen.lock().unwrap().last().unwrap().to_string();
    assert!(last.contains("sleep 30"), "it remembers what was before");
    assert!(last.contains("data:image/png;base64,"), "{last}");
    assert!(last.contains("You are the boss."));

    let gone = "01a2b841-0000-7200-a927-5bfa248c7ce7";
    player
        .ask("session/resume", json!({ "sessionId": gone }))
        .unwrap();
    player.session = gone.into();
    assert_eq!(player.turn(&[], &usual()).unwrap_err().code, FORGOTTEN);
}

#[test]
#[ignore = "needs Codex"]
fn real_codex_asks_only_once_when_the_limit_is_used_up() {
    let mut player = Player::new(true, false, false);
    let params = json!({ "prompt": [{ "type": "text", "text": "LIMIT" }] });
    let error = player.ask("session/prompt", params).unwrap_err();
    assert_eq!(error.code, LIMIT, "{error:?}");
    assert!(error.message.contains("try again at"), "{error:?}");
    assert_eq!(player.seen.lock().unwrap().len(), 1);
}
