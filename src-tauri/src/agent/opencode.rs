//! Starting OpenCode with rules of our own.

use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    acp::Interview,
    engine::{Catalog, Model},
    options,
    program::{ApiError, Place, Program},
    solo,
};
use crate::team::{Permissions, Team};

pub const PROGRAM: Program = Program {
    names: if cfg!(windows) {
        &["opencode.exe", "opencode.cmd"]
    } else {
        &["opencode"]
    },
    installer: Place::Home(&[".opencode", "bin"]),
};

/// The command that makes OpenCode talk to us, or `None` if it is not
/// installed. May take a few seconds.
pub fn command(folder: &Path, team: &Team, boss_prompt: &str) -> Option<Command> {
    with_config(folder, &config(team, boss_prompt))
}

/// The same for a single answer, see `solo`.
pub fn solo_command(folder: &Path, may: Permissions, system: &str) -> Option<Command> {
    with_config(folder, &solo_config(may, system))
}

fn with_config(folder: &Path, config: &Value) -> Option<Command> {
    let mut command = PROGRAM.command(folder)?;
    command
        .arg("acp")
        .env("OPENCODE_CONFIG_CONTENT", config.to_string());
    if !cfg!(debug_assertions) {
        command.stderr(Stdio::null());
    }
    Some(command)
}

/// Calls one operation of OpenCode's API for the project in `folder`, and
/// returns what it prints. May take a few seconds.
///
/// It uses a private server, because the shared one may not be running, or may
/// belong to another version.
pub fn api(folder: &Path, args: &[&str]) -> Result<Vec<u8>, ApiError> {
    let mut all = vec!["api", "--standalone"];
    all.extend(args);
    PROGRAM.output(folder, &all)
}

/// How long to ask about single models. There can be hundreds of them, and one
/// takes about 15 ms.
const PATIENCE: Duration = Duration::from_secs(10);

/// All models that the user can choose. Only a session knows the efforts of a
/// model, and only while it uses it, so this opens one and removes it again.
pub fn catalog(folder: &Path) -> Result<Catalog, ApiError> {
    let mut command = PROGRAM.command(folder).ok_or(ApiError::NotInstalled)?;
    command.arg("acp").stderr(Stdio::null());
    let time = PATIENCE + Duration::from_secs(10);
    let mut interview = Interview::start(command, time).map_err(|_| ApiError::Failed)?;
    let end = Instant::now() + PATIENCE;
    let has_time = || Instant::now() < end;
    read_catalog(folder, has_time, |method, params| {
        interview.ask(method, params)
    })
    .ok_or(ApiError::Failed)
}

/// Deletes the conversations that these sessions remember. May take a few
/// seconds.
pub fn forget(sessions: &[String]) {
    // Not in the project, because the user may not trust it any more.
    let command = std::env::home_dir().and_then(|home| PROGRAM.command(&home));
    let Some(mut command) = command else {
        return;
    };
    command.arg("acp").stderr(Stdio::null());
    let Ok(mut interview) = Interview::start(command, PATIENCE) else {
        return;
    };
    let params = json!({ "protocolVersion": 1, "clientCapabilities": {} });
    if interview.ask("initialize", params).is_some() {
        for session in sessions {
            interview.ask("session/delete", json!({ "sessionId": session }));
        }
    }
}

fn read_catalog(
    folder: &Path,
    has_time: impl Fn() -> bool,
    mut ask: impl FnMut(&str, Value) -> Option<Value>,
) -> Option<Catalog> {
    let params = json!({ "protocolVersion": 1, "clientCapabilities": {} });
    if !is_supported(&ask("initialize", params)?) {
        return None;
    }
    let opened = ask("session/new", json!({ "cwd": folder, "mcpServers": [] }))?;
    let session = opened["sessionId"].as_str()?;
    let choose = |model: &str| json!({ "sessionId": session, "configId": "model", "value": model });

    let default = options::current(&opened["configOptions"], "model").map(str::to_owned);
    let mut models = Vec::new();
    for choice in options::choices(&opened["configOptions"], "model") {
        let answer = has_time().then(|| ask("session/set_config_option", choose(&choice.id)));
        let set = answer.flatten().unwrap_or_default();
        let set = &set["configOptions"];
        let mut efforts = options::effort(set).map_or(Vec::new(), |id| options::choices(set, id));
        // The panel has a word of its own for it.
        efforts.retain(|effort| effort.id != "default");
        let (vendor, name) = match choice.name.split_once(" / ") {
            Some((vendor, name)) => (vendor.to_owned(), name.to_owned()),
            None => (String::new(), choice.name),
        };
        models.push(Model {
            id: choice.id,
            name,
            vendor,
            efforts,
            about: String::new(),
        });
    }
    // OpenCode begins the next session in this folder with the model of the last
    // one, so leave no traces.
    if let Some(default) = &default {
        ask("session/set_config_option", choose(default));
    }
    ask("session/delete", json!({ "sessionId": session }));
    Some(Catalog { models, default })
}

/// Settings that apply only to the OpenCode started by us.
///
/// Everyone in the team is an agent of its own. By default, OpenCode runs
/// commands and leaves the project folder without asking. The last matching
/// rule wins, and these come after those of the user and of the project.
fn config(team: &Team, boss_prompt: &str) -> Value {
    let agents = team.bots.iter().map(|bot| {
        let mut agent = json!({
            "description": format!("{} in the team in NobeBot", bot.name()),
            "mode": "primary",
            "permissions": rules(bot.permissions()),
        });
        // The others keep the instructions that OpenCode has for the model.
        if bot.id == team.boss().id {
            agent["system"] = boss_prompt.into();
        }
        (bot.agent(), agent)
    });
    json!({ "agents": serde_json::Map::from_iter(agents) })
}

fn solo_config(may: Permissions, system: &str) -> Value {
    json!({ "agents": { (solo::AGENT): {
        "description": "Answers a single question of NobeBot",
        "mode": "primary",
        "permissions": rules(may),
        "system": system,
    } } })
}

/// Everything that `is_secret` in panel/changes.rs knows is among these.
const SECRETS: [&str; 19] = [
    "*.env*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "*.jks",
    "*.keystore",
    "*.kdbx",
    "*id_rsa*",
    "*id_dsa*",
    "*id_ecdsa*",
    "*id_ed25519*",
    "*netrc*",
    "*.npmrc",
    "*.pypirc",
    "*.pgpass",
    "*.htpasswd",
    "*credentials*",
    "*secret*",
];

fn rules(may: Permissions) -> Vec<Value> {
    let rule = |action, resource, effect| json!({ "action": action, "resource": resource, "effect": effect });
    let allow = |action| rule(action, "*", "allow");
    let mut rules = if may.edit && may.run {
        // What the user has added to OpenCode is not known here, so ask.
        let mut rules = vec![rule("*", "*", "ask")];
        rules.push(allow("execute"));
        rules
    } else {
        vec![rule("*", "*", "deny")]
    };
    if may.edit {
        // The app has to know the file before it changes, and which files need the user.
        // The network always does. See panel/consent.rs.
        rules.extend(["edit", "webfetch", "websearch"].map(|action| rule(action, "*", "ask")));
    }
    if may.read {
        rules.extend(["read", "glob"].map(allow));
        // It shows what is in the files, and does not look at the rules for `read`. The
        // app only lets the user decide if there is a secret to be found.
        rules.push(rule("grep", "*", "ask"));
    }
    // More than there are secrets. The app knows them better, and asks no more than needed.
    rules.extend(SECRETS.map(|name| rule("read", name, "ask")));
    rules.push(rule("external_directory", "*", "ask"));
    for (is_allowed, actions) in [
        (may.read, &["read", "glob", "grep"][..]),
        (may.edit, &["edit"]),
    ] {
        if !is_allowed {
            rules.extend(actions.iter().map(|action| rule(action, "*", "deny")));
        }
    }
    rules.push(rule("shell", "*", if may.run { "ask" } else { "deny" }));
    // A bot has only the skills that the user has given it in this app, see `skills`.
    rules.push(rule("skill", "*", "deny"));
    // Others would work in the background with rules of their own, and nobody
    // could stop them. `execute` can call these tools as well.
    rules
        .extend(["subagent", "opencode_*", "automation_*"].map(|action| rule(action, "*", "deny")));
    rules
}

/// Whether the agent understands `config`. OpenCode 1 would ignore the rules.
pub fn is_supported(initialized: &Value) -> bool {
    let info = &initialized["agentInfo"];
    info["name"] == "OpenCode"
        && info["version"]
            .as_str()
            .is_some_and(|version| version.starts_with("2."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Bot, BotId, Role, TeamId};

    const fn may(read: bool, edit: bool, run: bool) -> Permissions {
        Permissions { read, edit, run }
    }

    const ALL: [Permissions; 8] = [
        may(false, false, false),
        may(false, false, true),
        may(false, true, false),
        may(false, true, true),
        may(true, false, false),
        may(true, false, true),
        may(true, true, false),
        may(true, true, true),
    ];

    /// What OpenCode decides for a tool. The last matching rule wins.
    fn effect(may: Permissions, action: &str, resource: &str) -> String {
        let matches = |pattern: &Value, text: &str| {
            let pattern = pattern.as_str().unwrap();
            pattern == text
                || pattern
                    .strip_suffix('*')
                    .is_some_and(|start| text.starts_with(start))
        };
        let rules = rules(may);
        let rule = rules
            .iter()
            .rfind(|rule| matches(&rule["action"], action) && matches(&rule["resource"], resource));
        rule.unwrap()["effect"].as_str().unwrap().to_owned()
    }

    #[test]
    fn everyone_may_do_only_what_is_switched_on() {
        for may in ALL {
            let effect = |action| effect(may, action, "anything");
            for (action, is_allowed, expected) in [
                ("read", may.read, "allow"),
                ("glob", may.read, "allow"),
                ("grep", may.read, "ask"),
                ("edit", may.edit, "ask"),
                ("shell", may.run, "ask"),
                ("webfetch", may.edit, "ask"),
                ("some_tool_of_the_user", may.edit && may.run, "ask"),
                ("execute", may.edit && may.run, "allow"),
            ] {
                let expected = if is_allowed { expected } else { "deny" };
                assert_eq!(effect(action), expected, "{may:?} {action}");
            }
            assert_eq!(effect("external_directory"), "ask");
            for action in [
                "subagent",
                "skill",
                "opencode_session_create",
                "automation_create",
            ] {
                assert_eq!(effect(action), "deny", "{may:?} {action}");
            }
        }
    }

    #[test]
    fn asks_before_using_secrets_or_files_that_run_programs() {
        for may in ALL {
            let expected = |is_allowed| if is_allowed { "ask" } else { "deny" };
            assert_eq!(effect(may, "read", "*.env"), expected(may.read));
            for resource in ["*.env", "*.opencode/*", "*.agents/*", "*.git/*"] {
                assert_eq!(effect(may, "edit", resource), expected(may.edit));
            }
        }
    }

    #[test]
    fn everybody_in_the_team_has_rules() {
        let mut team = Team::standard(TeamId(1), BotId(1));
        let mut custom = Bot::new(BotId(5), Role::Custom);
        custom.may.read = true;
        assert!(team.save(custom));
        let config = config(&team, "prompt");
        for bot in &team.bots {
            let agent = &config["agents"][bot.agent()];
            assert_eq!(agent["permissions"], json!(rules(bot.permissions())));
            let is_boss = bot.role == Role::Boss;
            assert_eq!(agent["system"] == "prompt", is_boss);
        }
        let custom = &config["agents"]["nobebot-agent-5"]["permissions"];
        assert_eq!(*custom, json!(rules(may(true, false, false))));
    }

    #[test]
    fn a_single_answer_comes_without_tools() {
        let config = solo_config(may(false, false, false), "who you are");
        let agent = &config["agents"][solo::AGENT];
        assert_eq!(agent["system"], "who you are");
        let permissions = agent["permissions"].as_array().unwrap();
        assert!(permissions.iter().all(|rule| rule["action"] == "read"
            || rule["action"] == "external_directory"
            || rule["effect"] == "deny"));
        for action in [
            "read", "glob", "grep", "edit", "shell", "execute", "webfetch", "any",
        ] {
            assert_eq!(effect(may(false, false, false), action, "x"), "deny");
        }
    }

    #[test]
    fn asks_every_model_for_its_efforts_and_leaves_no_traces() {
        let info = json!({ "agentInfo": { "name": "OpenCode", "version": "2.6.7" } });
        let session = json!({ "sessionId": "s", "configOptions": [{
            "id": "model",
            "currentValue": "x/b",
            "options": [
                { "value": "x/a", "name": "X / A" },
                { "value": "x/b", "name": "B" },
            ],
        }] });
        let efforts = json!({ "configOptions": [{
            "id": "effort",
            "currentValue": "default",
            "options": [
                { "value": "low", "name": "Low" },
                { "value": "default", "name": "Default" },
            ],
        }] });
        let read = |has_time: bool| {
            let mut asked = Vec::new();
            let catalog = read_catalog(
                Path::new("/"),
                || has_time,
                |method, params| {
                    asked.push(format!("{method} {}", params["value"]));
                    Some(match method {
                        "initialize" => info.clone(),
                        "session/new" => session.clone(),
                        _ if params["value"] == "x/a" => efforts.clone(),
                        _ => json!({ "configOptions": [] }),
                    })
                },
            );
            (catalog.unwrap(), asked)
        };
        let (catalog, asked) = read(true);
        assert_eq!(catalog.default.as_deref(), Some("x/b"));
        let [a, b] = catalog.models.as_slice() else {
            panic!("{catalog:?}");
        };
        assert_eq!((a.vendor.as_str(), a.name.as_str()), ("X", "A"));
        assert_eq!((b.vendor.as_str(), b.name.as_str()), ("", "B"));
        let ids: Vec<&str> = a.efforts.iter().map(|effort| effort.id.as_str()).collect();
        assert_eq!(ids, ["low"]);
        assert!(b.efforts.is_empty());
        let end = [r#"session/set_config_option "x/b""#, "session/delete null"];
        assert_eq!(asked[asked.len() - 2..], end);

        // Then the list is still complete.
        let (catalog, asked) = read(false);
        assert_eq!(catalog.models.len(), 2);
        assert_eq!(asked[2..], end);
    }

    #[test]
    fn only_supports_the_version_that_knows_the_rules() {
        let info = |name, version| json!({ "agentInfo": { "name": name, "version": version } });
        assert!(is_supported(&info("OpenCode", "2.6.7")));
        assert!(!is_supported(&info("OpenCode", "1.18.0")));
        assert!(!is_supported(&info("Other", "2.0.0")));
        assert!(!is_supported(&json!({})));
    }
}
