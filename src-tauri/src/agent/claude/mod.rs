//! Starting the official, unmodified Claude Code. This is an experiment, and off
//! until the user switches it on.
//!
//! It signs in on its own. This app never reads its credentials, and only uses
//! what its documentation offers to other programs. See docs/roadmap.md, also for
//! how to take this engine out again.

#[cfg(test)]
mod real_tests;
mod talk;
mod usage;

use std::{
    env, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use serde_json::{Value, json};

use super::{
    acp::{Agent, Message},
    engine::{Catalog, LaunchError, Model},
    options::{Choice, DEFAULT},
    process::{Interrupt, Process},
    program::{ApiError, Found, Place, Program, output},
};
use crate::{about::open_page, team::Permissions};

pub const PROGRAM: Program = Program {
    names: if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    },
    installer: Place::Home(&[".local", "bin"]),
};
const NAME: &str = "Claude Code";
const RULES: &str = "https://code.claude.com/docs/en/legal-and-compliance";
/// The first version with `--restricted`.
const OLDEST: [u32; 3] = [2, 1, 248];
/// Since then, it counts the tokens of the whole conversation.
const COUNTS_FOR_ALL: [u32; 3] = [2, 1, 277];
/// Everything that begins with a slash is text for the model.
const NO_COMMANDS: &str = "--disable-slash-commands";
/// Without a file for the conversation.
const NOT_KEPT: &str = "--no-session-persistence";
/// How long it may take to say what it offers.
const PATIENCE: Duration = Duration::from_secs(15);

/// Everything that stays the same as long as a bot plays with Claude Code.
#[derive(Clone)]
struct Launch {
    program: Found,
    folder: PathBuf,
    may: Permissions,
    /// Added to the instructions of Claude Code.
    prompt: Option<String>,
    /// Nobody goes on with the conversation, so Claude Code does not write it down.
    is_brief: bool,
    /// For tests with a model of their own.
    variables: Vec<(String, String)>,
}

/// Starts to play a bot. `receive` gets what the bot does, as if Claude Code
/// spoke the Agent Client Protocol. May take a few seconds.
pub fn start(
    folder: &Path,
    may: Permissions,
    prompt: Option<String>,
    receive: impl FnMut(Option<Message>) + Send + 'static,
) -> Result<Agent, LaunchError> {
    let launch = Launch {
        may,
        prompt,
        ..Launch::new(folder).ok_or(LaunchError::NotInstalled)?
    };
    Ok(talk::start(launch, receive))
}

/// The same for a single answer, see `solo`.
pub fn start_solo(
    folder: &Path,
    may: Permissions,
    system: String,
    receive: impl FnMut(Option<Message>) + Send + 'static,
) -> Result<Agent, LaunchError> {
    let launch = Launch {
        may,
        prompt: Some(system),
        is_brief: true,
        ..Launch::new(folder).ok_or(LaunchError::NotInstalled)?
    };
    Ok(talk::start(launch, receive))
}

impl Launch {
    /// For somebody who may do nothing. `None` if Claude Code is not installed.
    fn new(folder: &Path) -> Option<Self> {
        Some(Self {
            program: PROGRAM.find()?,
            folder: folder.to_owned(),
            may: Permissions::default(),
            prompt: None,
            is_brief: false,
            variables: Vec::new(),
        })
    }

    /// Runs Claude Code. It waits for messages, one per line.
    fn run(
        &self,
        more: &[String],
        receive: impl FnMut(Option<Value>) + Send + 'static,
    ) -> io::Result<Process> {
        let mut command = self.program.command(&self.folder);
        command.args(arguments(self.may)).args(more);
        set_variables(&mut command);
        command.envs(self.variables.iter().cloned());
        command.stderr(Stdio::piped());
        let interrupt = Interrupt::Message(json!({
            "type": "control_request",
            "request_id": "stop",
            "request": { "subtype": "interrupt" },
        }));
        Process::start(command, interrupt, receive)
    }

    /// What Claude Code says about itself. It uses nothing of the user's limits.
    fn introduce(&self) -> Option<Value> {
        let (sender, lines) = std::sync::mpsc::channel();
        let process = self
            .run(&[NOT_KEPT, NO_COMMANDS].map(str::to_owned), move |line| {
                let _ = sender.send(line);
            })
            .ok()?;
        process.send(&json!({
            "type": "control_request",
            "request_id": "hello",
            "request": { "subtype": "initialize" },
        }));
        let end = std::time::Instant::now() + PATIENCE;
        let answer = loop {
            let left = end.saturating_duration_since(std::time::Instant::now());
            match lines.recv_timeout(left) {
                Ok(Some(line)) if line["type"] == "control_response" => {
                    break Some(line["response"]["response"].clone());
                }
                Ok(Some(_)) => {}
                _ => break None,
            }
        };
        process.finish();
        answer.filter(Value::is_object)
    }
}

/// Shows the user what Anthropic allows. The page cannot open other addresses.
#[tauri::command(async)]
pub fn open_claude_rules() {
    open_page(RULES);
}

/// The tools that the bot gets to know at all.
fn tools(may: Permissions) -> Vec<&'static str> {
    let mut tools = Vec::new();
    if may.read {
        tools.extend(["Read", "Glob", "Grep"]);
    }
    if may.edit {
        tools.extend(["Edit", "Write"]);
    }
    if may.run {
        tools.push("Bash");
    }
    tools
}

/// Files that Claude Code never opens. A question would not do, because a search in the
/// whole folder shows them without one. The same as in `is_secret` in panel/changes.rs, but
/// examples count as well.
pub const SECRETS: [&str; 25] = [
    "*.env",
    "*.env.*",
    ".envrc",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    "*.keystore",
    "*.kdbx",
    "id_rsa*",
    "id_dsa*",
    "id_ecdsa*",
    "id_ed25519*",
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".pgpass",
    ".htpasswd",
    "credentials",
    "credentials.*",
    "secrets.*",
    "secret.*",
];

/// Deny wins over ask. What is in neither list happens without a question, and
/// that is only reading in the folder.
fn rules(may: Permissions) -> Value {
    let secrets = SECRETS.map(|name| format!("Read(**/{name})"));
    let mut deny: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let mut ask = Vec::new();
    if !may.read {
        // Also for files that a message mentions with an @.
        deny.extend(["Read", "Glob", "Grep"]);
    }
    let edits = ["Edit", "Write", "NotebookEdit"];
    if may.edit { &mut ask } else { &mut deny }.extend(edits);
    // Without the rule, it runs what it takes for harmless without a question.
    if may.run { &mut ask } else { &mut deny }.push("Bash");
    json!({
        "disableAllHooks": true,
        "autoMemoryEnabled": false,
        "permissions": { "deny": deny, "ask": ask },
    })
}

fn arguments(may: Permissions) -> Vec<String> {
    let rules = rules(may).to_string();
    let tools = tools(may).join(",");
    [
        // Leaves out the settings of the user and of the project, with their
        // hooks and permissions, and keeps the tools for files in the folder.
        "--restricted",
        "--strict-mcp-config",
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--verbose",
        // Questions come to us. If nobody answers, nothing happens.
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        "default",
        "--settings",
        &rules,
        "--tools",
        &tools,
    ]
    .map(str::to_owned)
    .into()
}

fn set_variables(command: &mut Command) {
    forget_session(command);
    command
        // So that we always know in which folder a command runs.
        .env("CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR", "1")
        .env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1")
        .env("DISABLE_TELEMETRY", "1")
        .env("DISABLE_ERROR_REPORTING", "1");
}

/// Leaves out what a session of Claude Code has set for its commands.
pub fn forget_session(command: &mut Command) {
    // Somebody may have started this app from a session of Claude Code. What that
    // has set for its own commands is not for ours.
    if env::var_os("CLAUDECODE").is_some() {
        for (name, _) in env::vars_os() {
            let is_inherited = name.to_str().is_some_and(|name| {
                name.starts_with("CLAUDE") && name != "CLAUDE_CONFIG_DIR"
                    || name == "ANTHROPIC_BASE_URL"
            });
            if is_inherited {
                command.env_remove(name);
            }
        }
    }
}

/// The versions that can keep to the rules. Others are refused.
pub fn is_supported(initialized: &Value) -> bool {
    let info = &initialized["agentInfo"];
    let parts = parts(info["version"].as_str().unwrap_or_default());
    info["name"] == NAME && parts.first() == Some(&OLDEST[0]) && parts.as_slice() >= &OLDEST[..]
}

/// Whether a run also counts what the runs before it have used.
fn counts_for_all(version: &str) -> bool {
    parts(version).as_slice() >= &COUNTS_FOR_ALL[..]
}

fn parts(version: &str) -> Vec<u32> {
    let parts = version.split('.');
    parts.map_while(|part| part.parse().ok()).collect()
}

/// Whether the user has signed in. Claude Code itself knows, this app never looks at how.
/// `None` if it does not say. May take a few seconds.
pub fn is_signed_in() -> Option<bool> {
    let mut command = PROGRAM.command(&env::temp_dir())?;
    command.args(["auth", "status"]);
    set_variables(&mut command);
    let (is_success, text) = output(command, PATIENCE)?;
    read_status(is_success, &text)
}

/// The exit code says it. Without the answer, the command itself has failed.
fn read_status(is_success: bool, text: &[u8]) -> Option<bool> {
    let answer: Value = serde_json::from_slice(text).ok()?;
    answer.is_object().then_some(is_success)
}

/// May take a few seconds.
pub fn catalog(folder: &Path) -> Result<Catalog, ApiError> {
    let launch = Launch::new(folder).ok_or(ApiError::NotInstalled)?;
    let answer = launch.introduce().ok_or(ApiError::Failed)?;
    Ok(read_catalog(&answer))
}

/// This part of the answer is not documented. Without it, there is only the
/// default model.
fn read_catalog(answer: &Value) -> Catalog {
    let list = answer["models"].as_array();
    let entries = || list.into_iter().flatten();
    let standard = entries().find(|entry| entry["value"] == DEFAULT);
    let standard = standard.and_then(|entry| entry["resolvedModel"].as_str());
    let mut default = None;
    let mut models = Vec::new();
    for entry in entries() {
        let Some(id) = entry["value"].as_str().filter(|id| *id != DEFAULT) else {
            continue;
        };
        if default.is_none() && standard.is_some() && entry["resolvedModel"].as_str() == standard {
            default = Some(id.to_owned());
        }
        let efforts = entry["supportedEffortLevels"].as_array();
        let efforts = efforts.into_iter().flatten().filter_map(Value::as_str);
        models.push(Model {
            id: id.to_owned(),
            name: name_of(entry).unwrap_or(id).to_owned(),
            vendor: String::new(),
            about: about_of(entry).to_owned(),
            efforts: efforts
                .map(|effort| Choice {
                    id: effort.to_owned(),
                    name: effort.to_owned(),
                })
                .collect(),
        });
    }
    Catalog { models, default }
}

/// With its version, which only the description has: `Opus 5.6 · For …`.
fn name_of(entry: &Value) -> Option<&str> {
    let name = entry["displayName"].as_str()?;
    let about = entry["description"].as_str().unwrap_or_default();
    let full = about.split(" · ").next().unwrap_or_default();
    Some(if full.starts_with(name) { full } else { name })
}

/// The rest of the same description.
fn about_of(entry: &Value) -> &str {
    let about = entry["description"].as_str().unwrap_or_default();
    about.split_once(" · ").map_or(about, |(_, about)| about)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_answer_says_whether_somebody_is_signed_in() {
        let answer = br#"{ "loggedIn": false, "authMethod": "none" }"#;
        assert_eq!(read_status(false, answer), Some(false));
        assert_eq!(read_status(true, answer), Some(true));
        assert_eq!(read_status(false, b"error: unknown command"), None);
    }

    #[test]
    fn everyone_may_do_only_what_is_switched_on() {
        for bits in 0..8 {
            let [read, edit, run] = [1, 2, 4].map(|bit| bits & bit != 0);
            let may = Permissions { read, edit, run };
            let rules = rules(may);
            let has = |list: &str, rule: &str| {
                let list = rules["permissions"][list].as_array().unwrap();
                list.iter().any(|known| known == rule)
            };
            for (tool, is_on, needs_question) in [
                ("Read", read, false),
                ("Glob", read, false),
                ("Grep", read, false),
                ("Edit", edit, true),
                ("Write", edit, true),
                ("Bash", run, true),
            ] {
                assert_eq!(tools(may).contains(&tool), is_on, "{may:?} {tool}");
                assert_eq!(has("deny", tool), !is_on, "{may:?} {tool}");
                assert_eq!(has("ask", tool), is_on && needs_question, "{may:?} {tool}");
            }
            assert!(has("deny", "Read(**/*.env)"));
            assert!(rules["permissions"]["allow"].is_null());
            let arguments = arguments(may);
            assert!(arguments.contains(&"--restricted".to_owned()));
            assert_eq!(arguments.last(), Some(&tools(may).join(",")));
        }
    }

    #[test]
    fn knows_the_versions_that_keep_to_the_rules() {
        let is_fine = |version: &str| {
            is_supported(&json!({ "agentInfo": { "name": NAME, "version": version } }))
        };
        assert!(is_fine("2.1.357") && is_fine("2.1.248") && is_fine("2.2.0"));
        assert!(!is_fine("2.1.247") && !is_fine("1.9.999") && !is_fine("3.0.0"));
        assert!(counts_for_all("2.1.277") && counts_for_all("2.2.0"));
        assert!(!counts_for_all("2.1.276") && !counts_for_all(""));
        assert!(!is_fine("2") && !is_fine("") && !is_supported(&json!({})));
    }

    #[test]
    fn reads_the_list_of_models() {
        let catalog = read_catalog(&json!({ "models": [
            { "value": "default", "resolvedModel": "claude-b-2", "displayName": "Default (recommended)" },
            { "value": "a", "resolvedModel": "claude-a-1", "displayName": "A", "description": "For questions" },
            { "value": "b", "resolvedModel": "claude-b-2", "displayName": "B",
              "description": "B 2 · For work", "supportedEffortLevels": ["low", "high"] },
        ] }));
        let models = catalog.models.iter();
        let models = models.map(|model| (&*model.id, &*model.name, model.efforts.len()));
        assert_eq!(models.collect::<Vec<_>>(), [("a", "A", 0), ("b", "B 2", 2)]);
        assert_eq!(catalog.default.as_deref(), Some("b"));
        let abouts = catalog.models.iter().map(|model| &*model.about);
        assert_eq!(abouts.collect::<Vec<_>>(), ["For questions", "For work"]);

        let nothing = read_catalog(&json!({}));
        assert!(nothing.models.is_empty() && nothing.default.is_none());
    }
}
