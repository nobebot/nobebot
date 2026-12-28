//! With a small script in place of Codex, so these need no account and no network. What
//! it prints is what Codex 0.180.0 has printed, see `real_tests`.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::*;
use crate::{
    agent::{
        acp::{AUTH_REQUIRED, COMPACT, FAILED, FORGOTTEN, LIMIT, RpcError},
        engine::Engine,
        solo::{self, EmptyFolder, Failure},
    },
    panel::folder::tests::TempDir,
};

const TIMEOUT: Duration = Duration::from_secs(20);

/// Writes down how it was started. The message says what it has to do.
const CODEX: &str = r#"#!/usr/bin/env node
const fs = require("node:fs");
const home = process.env.FAKE_HOME;
const args = process.argv.slice(2);
const has = (name) => fs.existsSync(`${home}/${name}`);
const say = (line) => console.log(JSON.stringify(line));
if (args[0] === "--version") {
  console.log("codex-cli 0.180.0");
} else if (args.join(" ") === "login status") {
  console.error(has("signed-out") ? "Not logged in" : "Logged in using ChatGPT");
  process.exit(has("signed-out") ? 1 : 0);
} else if (args.join(" ") === "debug models") {
  const level = (effort) => ({ effort, description: "" });
  const model = (slug, visibility, priority) =>
    ({ slug, display_name: slug.toUpperCase(), visibility, priority, supported_reasoning_levels: [level("low"), level("high")] });
  say({ models: [model("luna", "list", 1), model("secret", "hide", 0), model("small", "list", 2)] });
} else if (args[0] === "doctor") {
  const model = has("model") ? fs.readFileSync(`${home}/model`, "utf8") : "<default>";
  say({ checks: { "config.load": { details: { model } } } });
} else if (args[0] === "exec") {
  const text = fs.readFileSync(0, "utf8");
  const images = args.filter((_, index) => args[index - 1] === "--image");
  const run = { args, text, temp: process.env.TMPDIR, key: process.env.CODEX_API_KEY ?? null, images: images.map((path) => fs.readFileSync(path, "utf8")) };
  fs.appendFileSync(`${home}/runs`, `${JSON.stringify(run)}\n`);
  const known = args.includes("resume") ? args[args.indexOf("resume") + 1] : undefined;
  console.error("warning: Untrusted project-local configuration is disabled.");
  if (known === "gone") {
    console.error("Error: thread/resume: thread/resume failed: no rollout found for thread id gone (code -32600)");
    process.exit(1);
  }
  say({ type: "thread.started", thread_id: known ?? "t1" });
  say({ type: "turn.started" });
  const item = (type, item) => say({ type, item });
  const fail = (message) => {
    say({ type: "error", message });
    say({ type: "turn.failed", error: { message } });
    process.exit(1);
  };
  if (text.includes("LIMIT")) {
    fail("You’ve hit your usage limit. Upgrade to Plus to continue using Codex (https://chatgpt.com/explore/plus), or try again at 3:05 PM.");
  }
  if (text.includes("OFFLINE")) fail("Connection failed: error sending request");
  if (text.includes("WAIT")) {
    item("item.started", { id: "item_0", type: "command_execution", command: "/bin/bash -lc 'sleep 60'", exit_code: null, status: "in_progress" });
    process.on("SIGINT", () => process.exit(1));
    setTimeout(() => {}, 60_000);
  } else {
    item("item.completed", { id: "item_0", type: "error", message: "careful", severity: "warning" });
    item("item.completed", { id: "item_1", type: "agent_message", text: "I look." });
    item("item.started", { id: "item_2", type: "tool_call", tool: "exec" });
    const ls = { id: "item_3", type: "command_execution", command: "/bin/bash -lc 'ls src'" };
    item("item.started", { ...ls, exit_code: null, status: "in_progress" });
    item("item.completed", { ...ls, exit_code: 2, status: "failed" });
    item("item.completed", { id: "item_4", type: "file_change", changes: [{ path: `${process.cwd()}/a.txt`, kind: "add" }], status: "completed" });
    item("item.updated", { id: "item_5", type: "todo_list", items: [{ text: "a", completed: true }, { text: "b", completed: false }] });
    item("item.completed", { id: "item_6", type: "agent_message", text: "Done." });
    const turns = fs.readFileSync(`${home}/runs`, "utf8").trim().split("\n").length;
    say({ type: "turn.completed", usage: { input_tokens: 100 * turns, cached_input_tokens: 40 * turns, output_tokens: 10 * turns } });
  }
}
"#;

struct Player {
    agent: Agent,
    messages: mpsc::Receiver<Option<Message>>,
    session: String,
    updates: Vec<Value>,
    home: PathBuf,
    project: PathBuf,
    _temp: TempDir,
}

fn launch(temp: &TempDir) -> Launch {
    let home = temp.0.join("home");
    let project = temp.0.join("project");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let program = temp.0.join("codex");
    fs::write(&program, CODEX).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    Launch {
        program: Found {
            program,
            path: env::var_os("PATH").unwrap_or_default(),
        },
        folder: project,
        may: Permissions {
            read: true,
            edit: true,
            run: true,
        },
        prompt: Some("You are the \"boss\".\nBe kind.".into()),
        is_brief: false,
        variables: vec![("FAKE_HOME".into(), home.display().to_string())],
        settings: Vec::new(),
    }
}

impl Player {
    fn new() -> Self {
        let temp = TempDir::new();
        let launch = launch(&temp);
        let (sender, messages) = mpsc::channel();
        let (home, project) = (temp.0.join("home"), launch.folder.clone());
        let agent = talk::start(launch, move |message| {
            let _ = sender.send(message);
        });
        Self {
            agent,
            messages,
            session: String::new(),
            updates: Vec::new(),
            home,
            project,
            _temp: temp,
        }
    }

    fn open() -> Self {
        let mut player = Self::new();
        let about = player.ask("initialize", json!({})).unwrap();
        assert!(is_supported(&about), "{about}");
        let session = player.ask("session/new", json!({})).unwrap();
        player.session = session["sessionId"].as_str().unwrap().to_owned();
        player
    }

    fn next(&mut self) -> Message {
        let message = self.messages.recv_timeout(TIMEOUT).unwrap().unwrap();
        if let Message::Notification { params, .. } = &message {
            // The panel throws away what is about another session.
            assert_eq!(params["sessionId"], *self.session);
            let update = &params["update"];
            if let Some(id) = update["_meta"]["nobebot"]["sessionId"].as_str() {
                self.session = id.to_owned();
            } else {
                self.updates.push(update.clone());
            }
        }
        message
    }

    fn wait(&mut self, request: u64) -> Result<Value, RpcError> {
        loop {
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

    fn say(&mut self, text: &str) -> Result<Value, RpcError> {
        let content = json!([{ "type": "text", "text": text }]);
        let params = json!({ "sessionId": self.session, "prompt": content });
        self.ask("session/prompt", params)
    }

    fn runs(&self) -> Vec<Value> {
        let runs = fs::read_to_string(self.home.join("runs")).unwrap_or_default();
        let runs = runs.lines().map(|run| serde_json::from_str(run).unwrap());
        runs.collect()
    }
}

/// The options of a run, one per line.
fn options(run: &Value) -> String {
    let args = run["args"].as_array().unwrap().iter();
    let args: Vec<&str> = args.map(|arg| arg.as_str().unwrap()).collect();
    args.join("\n")
}

#[test]
fn talks_and_goes_on_with_the_conversation() {
    let mut player = Player::open();
    let first = player.say("hello").unwrap();
    assert_eq!(first["stopReason"], "end_turn");
    assert_eq!(player.session, "t1", "the name that Codex has given it");
    let kinds: Vec<&str> = player
        .updates
        .iter()
        .map(|update| update["sessionUpdate"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "agent_message_chunk",
            "tool_call_update",
            "tool_call_update",
            "tool_call_update",
            "plan",
            "agent_message_chunk"
        ]
    );
    let texts = player.updates.iter();
    let texts: Vec<&str> = texts
        .filter_map(|it| it["content"]["text"].as_str())
        .collect();
    assert_eq!(texts, ["I look.", "Done."]);
    let ran = &player.updates[2];
    assert_eq!(ran["rawInput"]["command"], "ls src");
    assert_eq!(
        (&ran["status"], &ran["rawOutput"]["exit_code"]),
        (&json!("completed"), &json!(2))
    );
    let changed = &player.updates[3];
    let file = player.project.canonicalize().unwrap().join("a.txt");
    assert_eq!(
        (&changed["kind"], &changed["locations"][0]["path"]),
        (&json!("edit"), &json!(file))
    );

    let second = player.say("and now?").unwrap();
    // Codex tells what the whole conversation has used.
    assert_eq!(first["usage"], second["usage"]);
    assert_eq!(
        second["usage"],
        json!({ "inputTokens": 60, "cachedReadTokens": 40, "cachedWriteTokens": 0, "outputTokens": 10 })
    );

    let runs = player.runs();
    let [one, two] = [&runs[0], &runs[1]].map(options);
    assert!(one.starts_with("exec\n--json\n"), "{one}");
    assert!(
        !one.contains("resume") && two.ends_with("\nresume\nt1\n-"),
        "{two}"
    );
    for all in [&one, &two] {
        assert!(
            all.contains("--ignore-user-config\n--ignore-rules\n"),
            "{all}"
        );
        assert!(all.contains("approval_policy=\"never\""), "{all}");
        assert!(all.contains("\".\"=\"write\"") && all.contains("network={enabled=false}"));
        assert!(all.contains(r#"developer_instructions="You are the \"boss\".\nBe kind.""#));
        assert!(!all.contains("danger") && !all.contains("--trust"), "{all}");
        // Others can see the options of every program.
        assert!(!all.contains("hello") && !all.contains("and now?"), "{all}");
    }
    assert_eq!(
        (&runs[0]["text"], &runs[1]["text"]),
        (&json!("hello"), &json!("and now?"))
    );
    let temp = PathBuf::from(runs[0]["temp"].as_str().unwrap());
    assert!(
        temp.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("nobebot-")
    );
    assert!(!temp.exists(), "it is gone afterwards");
}

#[test]
fn goes_on_after_a_restart() {
    let mut player = Player::new();
    player.ask("initialize", json!({})).unwrap();
    player.session = "t7".into();
    let opened = player
        .ask("session/resume", json!({ "sessionId": "t7" }))
        .unwrap();
    assert_eq!(opened["sessionId"], "t7");
    let answer = player.say("hello").unwrap();
    // Nobody knows how much of it is new.
    assert!(answer["usage"].is_null());
    assert!(player.say("more").unwrap()["usage"]["outputTokens"] == 10);
    assert!(options(&player.runs()[0]).ends_with("\nresume\nt7\n-"));

    // The panel keeps what Codex has counted, so nothing is lost the next time.
    // Older versions have also kept the models.
    let spent = |total: u64| {
        let before = json!({ "input": total, "cached": 0, "written": 0, "output": 0 });
        json!({ "nobebot": { "spent": { "spent": before, "models": ["small"] } } })
    };
    let mut go_on = |before: Value| {
        let params = json!({ "sessionId": "t7", "_meta": before });
        player.ask("session/resume", params).unwrap();
        player.say("hello").unwrap()
    };
    let answer = go_on(spent(0));
    let about = &answer["_meta"]["nobebot"];
    let total = about["spent"]["spent"]["output"].as_u64().unwrap();
    assert_eq!(answer["usage"]["outputTokens"], total);
    assert!(total > 0);
    // That cannot be.
    assert!(go_on(spent(1_000_000))["usage"].is_null());

    player.session = "gone".into();
    player
        .ask("session/resume", json!({ "sessionId": "gone" }))
        .unwrap();
    assert_eq!(player.say("hello").unwrap_err().code, FORGOTTEN);

    // Nothing was said in it before the app was closed.
    player.session = "new-1".into();
    player
        .ask("session/resume", json!({ "sessionId": "new-1" }))
        .unwrap();
    player.say("hello").unwrap();
    assert!(!options(player.runs().last().unwrap()).contains("resume"));
}

#[test]
fn offers_the_models_of_the_account_and_takes_the_one_from_codex() {
    let model = |run: &Value| {
        let all = options(run);
        let mut lines = all.lines().skip_while(|line| *line != "--model");
        lines.nth(1).map(str::to_owned)
    };
    let mut player = Player::open();
    player.say("hello").unwrap();
    let set = |player: &mut Player, id: &str, value: &str| {
        player.ask(
            "session/set_config_option",
            json!({ "configId": id, "value": value }),
        )
    };
    let options = set(&mut player, "model", "small").unwrap()["configOptions"].clone();
    let known = crate::agent::options::choices(&options, "model");
    let known: Vec<&str> = known.iter().map(|choice| &*choice.id).collect();
    assert_eq!(known, ["default", "luna", "small"]);
    assert!(set(&mut player, "model", "secret").is_err());
    set(&mut player, "effort", "high").unwrap();
    player.say("hello").unwrap();
    let runs = player.runs();
    assert_eq!(model(&runs[0]).as_deref(), Some("luna"));
    assert_eq!(model(&runs[1]).as_deref(), Some("small"));
    assert!(super::fake_tests::options(&runs[1]).contains("\n--effort\nhigh\n"));

    let mut player = Player::new();
    fs::write(player.home.join("model"), "small").unwrap();
    player.ask("initialize", json!({})).unwrap();
    let session = player.ask("session/new", json!({})).unwrap();
    player.session = session["sessionId"].as_str().unwrap().to_owned();
    player.say("hello").unwrap();
    assert_eq!(model(&player.runs()[0]).as_deref(), Some("small"));
}

#[test]
fn stops_at_once_and_goes_on_afterwards() {
    let mut player = Player::open();
    let content = json!([{ "type": "text", "text": "WAIT" }]);
    let params = json!({ "sessionId": player.session, "prompt": content });
    let request = player.agent.request("session/prompt", params);
    while player.updates.is_empty() {
        player.next();
    }
    let start = Instant::now();
    let params = json!({ "sessionId": player.session });
    player.agent.notify("session/cancel", params);
    let result = player.wait(request).unwrap();
    assert_eq!(result["stopReason"], "cancelled");
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(player.say("go on").unwrap()["stopReason"], "end_turn");
    assert!(options(&player.runs()[1]).ends_with("\nresume\nt1\n-"));
}

#[test]
fn says_so_if_the_user_has_not_signed_in() {
    let mut player = Player::new();
    fs::write(player.home.join("signed-out"), "").unwrap();
    let error = player.ask("initialize", json!({})).unwrap_err();
    assert_eq!(error.code, AUTH_REQUIRED);
    assert!(player.runs().is_empty(), "it did not even try");

    // Or signs out while the bots work.
    let mut player = Player::open();
    fs::write(player.home.join("signed-out"), "").unwrap();
    assert_eq!(player.say("OFFLINE").unwrap_err().code, AUTH_REQUIRED);
}

#[test]
fn does_not_try_again_when_the_limit_is_used_up() {
    let mut player = Player::open();
    let error = player.say("LIMIT").unwrap_err();
    assert_eq!(error.code, LIMIT);
    assert!(error.message.contains("try again at 3:05 PM"), "{error:?}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(player.runs().len(), 1);
    // Without the internet, it is something else.
    assert_eq!(player.say("OFFLINE").unwrap_err().code, FAILED);
}

#[test]
fn gets_pictures_as_files_for_one_turn() {
    let mut player = Player::open();
    let content = json!([
        { "type": "text", "text": "look" },
        { "type": "image", "mimeType": "image/png", "data": "cGljdHVyZQ==" },
        { "type": "image", "mimeType": "../../x", "data": "b3RoZXI=" },
    ]);
    let params = json!({ "sessionId": player.session, "prompt": content });
    player.ask("session/prompt", params).unwrap();
    let run = &player.runs()[0];
    assert_eq!(run["images"], json!(["picture", "other"]));
    let all = options(run);
    let paths = all.lines().filter(|line| line.contains("/picture-"));
    let paths: Vec<PathBuf> = paths.map(PathBuf::from).collect();
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|path| !path.exists()));
}

#[test]
fn has_full_access_only_when_the_panel_says_so() {
    let mut player = Player::open();
    for (meta, is_full) in [
        (json!(null), false),
        (json!({ "nobebot": { "asks": true, "blocks": [] } }), false),
        (json!({ "nobebot": { "asks": false, "blocks": [] } }), true),
        (json!({ "nobebot": { "asks": true, "blocks": [] } }), false),
    ] {
        let content = json!([{ "type": "text", "text": "hello" }]);
        let params = json!({ "sessionId": player.session, "prompt": content, "_meta": meta });
        player.ask("session/prompt", params).unwrap();
        let all = options(player.runs().last().unwrap());
        let is_open = all.contains("default_permissions=\":danger-full-access\"");
        assert_eq!(is_open, is_full, "{meta}");
    }
}

#[test]
fn does_not_pretend_to_shorten_its_memory() {
    let mut player = Player::open();
    player.say("hello").unwrap();
    player.updates.clear();
    assert_eq!(player.say(COMPACT).unwrap()["stopReason"], "end_turn");
    assert!(player.updates.is_empty() && player.runs().len() == 1);
}

#[test]
fn answers_a_single_question() {
    let temp = TempDir::new();
    let read = Permissions {
        read: true,
        ..Permissions::default()
    };
    let folder = EmptyFolder::new().unwrap();
    let ask = |prompt: &str| {
        let launch = Launch {
            may: read,
            is_brief: true,
            ..launch(&temp)
        };
        let (sender, events) = mpsc::channel();
        let agent = talk::start(launch, move |message| {
            let _ = sender.send(solo::Event::Agent(message));
        });
        let player = crate::team::Player {
            engine: Engine::Codex,
            model: Some("small".into()),
            effort: None,
        };
        let task = solo::Task {
            player: &player,
            may: read,
            folder: folder.path(),
            system: "",
            prompt,
        };
        solo::answer(agent, &events, &task)
    };
    let limit = ask("LIMIT").unwrap_err();
    assert!(
        matches!(&limit, Failure::Limit(words) if words.contains("usage limit")),
        "{limit:?}"
    );
    fs::write(temp.0.join("home/signed-out"), "").unwrap();
    assert_eq!(ask("hello"), Err(Failure::NotSignedIn));
    fs::remove_file(temp.0.join("home/signed-out")).unwrap();
    // This one changes a file, although it may only read.
    assert_eq!(ask("hello"), Err(Failure::RulesIgnored));
    let runs = fs::read_to_string(temp.0.join("home/runs")).unwrap();
    assert!(
        runs.contains("--ephemeral") && !runs.contains("\\\"write\\\"},network"),
        "{runs}"
    );
}
