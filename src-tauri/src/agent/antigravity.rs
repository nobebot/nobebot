//! Starting the official, unmodified Antigravity CLI.
//!
//! It signs in on its own. This app never reads its credentials, and only talks
//! to it through the Agent Client Protocol, which its terms allow. See
//! docs/roadmap.md.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};

use serde_json::{Value, json};

use super::{
    engine::{Catalog, Model},
    options::Choice,
    program::{self, ApiError, Place, Program},
};
use crate::{panel::consent::PROTECTED, team::Permissions};

pub const PROGRAM: Program = Program {
    names: if cfg!(windows) {
        &["agy.exe"]
    } else {
        &["agy"]
    },
    installer: if cfg!(windows) {
        Place::LocalData(&["agy", "bin"])
    } else {
        Place::Home(&[".local", "bin"])
    },
};
/// The first version with `agy login --status`, from its changelog.
const TELLS_STATUS: [u32; 3] = [1, 5, 28];
/// How long it may take to say that.
const PATIENCE: Duration = Duration::from_secs(20);
/// The names of these folders are all that Antigravity accepts.
const CUSTOMIZATIONS: [&str; 4] = [".agents", ".agent", "_agents", "_agent"];

pub enum StartError {
    NotInstalled,
    Failed(io::Error),
}

/// The command that makes Antigravity talk to us.
///
/// It takes no rules through the protocol, and does not ask before it changes
/// files. But it can use other settings than those of the user. It reads them when
/// it starts, so every bot needs its own process.
pub fn command(folder: &Path, may: Permissions) -> Result<Command, StartError> {
    let mut command = PROGRAM.command(folder).ok_or(StartError::NotInstalled)?;
    let name = settings_name(may);
    write_settings(&name, &rules(may).to_string()).map_err(StartError::Failed)?;
    command
        .args(["acp", "--disable-telemetry", "--cli_dir_name"])
        .arg(name);
    if !cfg!(debug_assertions) {
        command.stderr(Stdio::null());
    }
    Ok(command)
}

/// It has to be here. Antigravity takes any other path as relative to its own
/// folder, and then silently works without the rules.
fn write_settings(name: &str, rules: &str) -> io::Result<()> {
    let home = env::home_dir().ok_or(io::ErrorKind::NotFound)?;
    let folder = home.join(".gemini").join("antigravity-cli").join(name);
    fs::create_dir_all(&folder)?;
    let file = folder.join("settings.json");
    // Another bot with the same rules may be about to read it, also one that starts
    // at the same time in another tab.
    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock();
    if fs::read_to_string(&file).is_ok_and(|known| known == rules) {
        return Ok(());
    }
    fs::write(file, rules)
}

/// Bots with the same rules share the settings, so there are only a few.
fn settings_name(may: Permissions) -> String {
    let mut name = "nobebot".to_owned();
    for (is_allowed, part) in [(may.read, "-read"), (may.edit, "-edit"), (may.run, "-run")] {
        name.push_str(if is_allowed { part } else { "" });
    }
    if name == "nobebot" {
        name + "-none"
    } else {
        name
    }
}

/// These files tell the bots how to work. They are in `PROTECTED` as well, but only in
/// small letters.
const INSTRUCTIONS: [&str; 3] = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];

/// Files with passwords and keys. The rules only take whole names, so this leaves out
/// something like `server.key`. The app tells the user when a bot has opened one of the
/// others.
const SECRETS: [&str; 12] = [
    ".env",
    ".env.local",
    ".env.production",
    ".envrc",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".pgpass",
    ".htpasswd",
    "id_rsa",
    "id_ed25519",
];

/// Deny wins over ask, and ask wins over allow.
fn rules(may: Permissions) -> Value {
    let mut deny = Vec::new();
    let mut ask = Vec::new();
    if may.read {
        ask.extend(SECRETS.map(|name| format!("read_file({name})")));
    } else {
        deny.push("read_file(*)".to_owned());
    }
    if may.edit {
        // Antigravity and git run what is in some of these files, so changing them
        // would be a way around the rule for commands.
        let places = PROTECTED.iter().chain(&INSTRUCTIONS).chain(&SECRETS);
        ask.extend(places.map(|place| format!("write_file({place})")));
    } else {
        deny.push("write_file(*)".to_owned());
    }
    let commands = ["command(*)", "unsandboxed(*)"].map(str::to_owned);
    if may.run {
        ask.extend(commands);
    } else {
        deny.extend(commands);
    }
    // Nobody knows what these tools do.
    if may.edit && may.run {
        ask.push("mcp(*)".to_owned());
    } else {
        deny.push("mcp(*)".to_owned());
    }
    deny.extend(["execute_url(*)", "download_url(*)"].map(str::to_owned));
    json!({
        "agentMode": "",
        "toolPermission": "request-review",
        "allowNonWorkspaceAccess": false,
        "permissions": { "deny": deny, "ask": ask },
    })
}

/// Whether the user has signed in. Antigravity itself knows, this app never looks at how.
/// `None` if it does not say. May take a few seconds.
pub fn is_signed_in(version: [u32; 3]) -> Option<bool> {
    if version < TELLS_STATUS {
        return None;
    }
    let mut command = PROGRAM.command(&env::temp_dir())?;
    command.args(["login", "--status"]);
    read_status(program::answer(command, PATIENCE)?.0.code())
}

/// Anything else means that the command itself has failed.
fn read_status(code: Option<i32>) -> Option<bool> {
    match code {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// The versions that the rules were tested with.
pub fn is_supported(initialized: &Value) -> bool {
    let info = &initialized["agentInfo"];
    info["name"] == "Antigravity ACP Server"
        && info["version"]
            .as_str()
            .is_some_and(|version| version.starts_with("1."))
}

/// All models that the user can choose. The list does not say which one is the
/// default.
pub fn catalog(folder: &Path) -> Result<Catalog, ApiError> {
    let output = PROGRAM.output(folder, &["models"])?;
    Ok(Catalog {
        models: read_models(&String::from_utf8_lossy(&output)),
        default: None,
    })
}

/// The list has a line for every effort, but the protocol keeps them apart:
/// `gemini-helium-high<TAB>Gemini Helium (High)`.
fn read_models(output: &str) -> Vec<Model> {
    /// What can be an effort, and not a part of the name. From low to high.
    const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    let mut models: Vec<Model> = Vec::new();
    for (id, name) in output.lines().filter_map(|line| line.split_once('\t')) {
        let (id, name) = (id.trim(), name.trim());
        let (id, name, effort) = match (id.rsplit_once('-'), name.rsplit_once(" (")) {
            (Some((model, effort)), Some((name, label))) if EFFORTS.contains(&effort) => {
                let label = label.trim_end_matches(')');
                (model, name, Some((effort, label)))
            }
            _ => (id, name, None),
        };
        let index = models.iter().position(|known| known.id == id);
        let index = index.unwrap_or_else(|| {
            models.push(Model {
                id: id.to_owned(),
                name: name.to_owned(),
                vendor: String::new(),
                efforts: Vec::new(),
                about: String::new(),
            });
            models.len() - 1
        });
        models[index]
            .efforts
            .extend(effort.map(|(id, name)| Choice {
                id: id.to_owned(),
                name: name.to_owned(),
            }));
    }
    for model in &mut models {
        let place = |effort: &Choice| EFFORTS.iter().position(|known| *known == effort.id);
        model.efforts.sort_by_key(place);
    }
    models
}

/// Files with which a project can make Antigravity run programs. It does so
/// without asking when it is used through the protocol.
pub fn programs_in(folder: &Path) -> Vec<PathBuf> {
    const NAMES: [&str; 8] = [
        "hooks.json",
        "mcp_config.json",
        "plugins",
        "plugins.json",
        "agents",
        "agents.json",
        "workflows",
        "workflows.json",
    ];
    let mut found = Vec::new();
    for place in folder.ancestors() {
        let customizations = CUSTOMIZATIONS.map(|name| place.join(name));
        let files = customizations
            .iter()
            .flat_map(|folder| NAMES.map(|name| folder.join(name)))
            .chain([place.join(".gemini").join("config.json")]);
        found.extend(files.filter(|file| file.exists()));
        // It looks no further than the root of the repository.
        if place.join(".git").exists() || place.join(".jj").exists() {
            return found;
        }
    }
    // Not in a repository, so only the folder itself counts.
    found.retain(|file| file.starts_with(folder));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    #[test]
    fn everyone_may_do_only_what_is_switched_on() {
        let mut names = Vec::new();
        for bits in 0..8 {
            let [read, edit, run] = [1, 2, 4].map(|bit| bits & bit != 0);
            let may = Permissions { read, edit, run };
            let rules = rules(may);
            let has = |list: &str, rule: &str| {
                let list = rules["permissions"][list].as_array().unwrap();
                list.iter().any(|known| known == rule)
            };
            assert_eq!(has("deny", "read_file(*)"), !read, "{may:?}");
            assert_eq!(has("deny", "write_file(*)"), !edit, "{may:?}");
            assert_eq!(has("ask", "write_file(.agents)"), edit, "{may:?}");
            assert_eq!(has("ask", "write_file(.husky)"), edit, "{may:?}");
            assert_eq!(has("ask", "write_file(.envrc)"), edit, "{may:?}");
            assert_eq!(has("deny", "command(*)"), !run, "{may:?}");
            assert_eq!(has("ask", "command(*)"), run, "{may:?}");
            assert_eq!(has("deny", "mcp(*)"), !(edit && run), "{may:?}");
            names.push(settings_name(may));
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 8, "other rules need another folder");
    }

    #[test]
    fn only_an_answer_says_whether_somebody_is_signed_in() {
        assert_eq!(read_status(Some(0)), Some(true));
        assert_eq!(read_status(Some(1)), Some(false));
        assert_eq!(read_status(Some(2)), None);
        assert_eq!(read_status(None), None);
        // Older versions would not understand the question.
        assert_eq!(is_signed_in([1, 5, 27]), None);
    }

    #[test]
    fn reads_the_list_of_models() {
        let output = "Fetching available models...\n\
            gemini-helium-high\tGemini Helium (High)\n\
            gemini-helium-low\tGemini Helium (Low)\n\
            other-1\tOther 1\n";
        let models = read_models(output);
        let read = models.iter().map(|model| {
            let efforts = model.efforts.iter().map(|effort| effort.name.as_str());
            let efforts: Vec<&str> = efforts.collect();
            (model.id.as_str(), model.name.as_str(), efforts.join(" "))
        });
        assert_eq!(
            read.collect::<Vec<_>>(),
            [
                ("gemini-helium", "Gemini Helium", "Low High".to_owned()),
                ("other-1", "Other 1", String::new()),
            ]
        );
    }

    #[test]
    fn finds_what_a_project_wants_to_run() {
        let temp = TempDir::new();
        let inner = temp.0.join("a").join("b");
        fs::create_dir_all(&inner).unwrap();
        let hooks = temp.0.join(".agents").join("hooks.json");
        fs::create_dir(temp.0.join(".agents")).unwrap();
        fs::write(temp.0.join(".agents").join("AGENTS.md"), "text").unwrap();
        assert_eq!(programs_in(&temp.0), [] as [PathBuf; 0]);

        fs::write(&hooks, "{}").unwrap();
        assert_eq!(programs_in(&temp.0), std::slice::from_ref(&hooks));
        assert_eq!(programs_in(&inner), [] as [PathBuf; 0]);
        fs::create_dir(temp.0.join(".git")).unwrap();
        assert_eq!(programs_in(&inner), [hooks]);
    }
}
