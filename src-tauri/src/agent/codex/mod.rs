//! Starting the official, unmodified Codex CLI of the user.
//!
//! It signs in on its own. This app never reads its credentials, and only uses the
//! documented `codex exec --json`. See docs/roadmap.md.

#[cfg(all(test, unix))]
mod fake_tests;
#[cfg(all(test, target_os = "linux"))]
mod real_tests;
mod sandbox;
mod talk;

use std::{
    env, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use serde_json::Value;

pub use self::sandbox::{Rules, narrow};
use super::{
    acp::{Agent, Message},
    engine::{Catalog, LaunchError, Model},
    options::Choice,
    process::{Interrupt, Process},
    program::{self, ApiError, Found, Place, Program},
};
use crate::team::Permissions;

pub const PROGRAM: Program = Program {
    names: if cfg!(windows) {
        &["codex.exe", "codex.cmd"]
    } else {
        &["codex"]
    },
    installer: if cfg!(windows) {
        Place::LocalData(&["Programs", "OpenAI", "Codex", "bin"])
    } else {
        Place::Home(&[".local", "bin"])
    },
};
const NAME: &str = "Codex";
/// The first version that this was tried with. Older ones do not know all options, and
/// Codex may change them with every version.
const OLDEST: [u32; 3] = [0, 180, 0];
/// How long it may take to say something about itself.
const PATIENCE: Duration = Duration::from_secs(10);
/// It also tries to reach its servers for this, and we only want to know what the user has
/// set up.
const SHORT_PATIENCE: Duration = Duration::from_secs(4);
/// Without a file for the conversation.
const NOT_KEPT: &str = "--ephemeral";

/// What nobody needs here. Some of it works outside of the sandbox, and some would reach
/// into the account of the user. Others go on in the background, or never give up.
const SWITCHED_OFF: [&str; 14] = [
    "apps",
    "browser_use",
    "browser_use_external",
    "computer_use",
    "daemon_auto_start",
    "daemon_updates",
    "goals",
    "hooks",
    "image_generation",
    "in_app_browser",
    "plugins",
    "remote_plugin",
    "tool_suggest",
    "unbounded_connection_retries",
];

/// A bot has only the skills that the user has given it in this app, see `skills`.
const NO_SKILLS: [&str; 2] = [
    "skills.include_instructions=false",
    "skills.bundled.enabled=false",
];

/// Everything that stays the same as long as a bot plays with Codex.
#[derive(Clone)]
struct Launch {
    program: Found,
    folder: PathBuf,
    may: Permissions,
    /// Added to the instructions of Codex.
    prompt: Option<String>,
    /// Nobody goes on with the conversation, so Codex does not write it down.
    is_brief: bool,
    /// For tests with a model of their own.
    variables: Vec<(String, String)>,
    settings: Vec<String>,
}

/// Starts to play a bot. `receive` gets what the bot does, as if Codex spoke the Agent
/// Client Protocol. May take a few seconds.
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

/// What Codex says about itself. It uses nothing of the user's limits.
struct About {
    version: String,
    is_signed_in: bool,
    catalog: Catalog,
}

impl Launch {
    /// For somebody who may do nothing. `None` if Codex is not installed.
    fn new(folder: &Path) -> Option<Self> {
        Some(Self {
            program: PROGRAM.find()?,
            folder: folder.to_owned(),
            may: Permissions::default(),
            prompt: None,
            is_brief: false,
            variables: Vec::new(),
            settings: Vec::new(),
        })
    }

    fn command(&self) -> Command {
        let mut command = self.program.command(&self.folder);
        set_variables(&mut command);
        command.envs(self.variables.iter().cloned());
        command
    }

    /// Lets Codex work on a message. `more` comes after everything that is always the same.
    fn run(
        &self,
        settings: Vec<String>,
        more: &[String],
        temp: Option<&Path>,
        receive: impl FnMut(Option<Value>) + Send + 'static,
    ) -> io::Result<Process> {
        let mut command = self.command();
        command.args([
            "exec",
            "--json",
            // The user has decided about folders without git here.
            "--skip-git-repo-check",
            // They may start programs of their own, which know nothing of the sandbox.
            "--ignore-user-config",
            "--ignore-rules",
            "--web-search",
            "disabled",
        ]);
        let off = SWITCHED_OFF.map(|name| format!("features.{name}=false"));
        let off = off.into_iter().chain(NO_SKILLS.map(str::to_owned));
        let prompt = self.prompt.iter();
        let prompt = prompt.map(|it| format!("developer_instructions={}", sandbox::quote(it)));
        let all = settings.into_iter().chain(off).chain(prompt);
        for setting in all.chain(self.settings.iter().cloned()) {
            command.args(["-c", &setting]);
        }
        if let Some(temp) = temp {
            for name in ["TMPDIR", "TMP", "TEMP"] {
                command.env(name, temp);
            }
        }
        command.args(more);
        Process::start(command, Interrupt::Signal, receive)
    }

    fn ask(&self, args: &[&str], patience: Duration) -> Option<(bool, Vec<u8>)> {
        let mut command = self.command();
        command.args(args);
        program::output(command, patience)
    }

    fn is_signed_in(&self) -> bool {
        let status = self.ask(&["login", "status"], PATIENCE);
        status.is_some_and(|(is_signed_in, _)| is_signed_in)
    }

    /// `None` if it does not even know its version.
    fn introduce(&self) -> Option<About> {
        thread::scope(|scope| {
            let version = scope.spawn(|| self.ask(&["--version"], PATIENCE));
            let is_signed_in = scope.spawn(|| self.is_signed_in());
            let models = scope.spawn(|| self.ask(&["debug", "models"], PATIENCE));
            let report = scope.spawn(|| self.ask(&["doctor", "--json"], SHORT_PATIENCE));
            let (_, version) = version.join().ok()??;
            let read = |answer: Option<(bool, Vec<u8>)>| -> Value {
                let text = answer.map(|(_, text)| text).unwrap_or_default();
                serde_json::from_slice(&text).unwrap_or_default()
            };
            let is_signed_in = is_signed_in.join().ok()?;
            // Without an account, it only lists what it has heard of.
            let models = models.join().ok().filter(|_| is_signed_in).flatten();
            Some(About {
                version: read_version(&String::from_utf8_lossy(&version))?,
                is_signed_in,
                catalog: read_catalog(&read(models), &read(report.join().ok()?)),
            })
        })
    }
}

/// The program that the user has started this app from may have been Codex.
fn set_variables(command: &mut Command) {
    for (name, _) in env::vars_os() {
        // Also keys and tokens: only the account that the user has chosen in Codex counts.
        let is_ours = name.to_str().is_some_and(|name| name.starts_with("CODEX_"));
        if is_ours && name != "CODEX_HOME" || name == "OPENAI_API_KEY" {
            command.env_remove(name);
        }
    }
}

/// From `codex-cli 0.180.0`.
fn read_version(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let is_version = |word: &&str| word.starts_with(|c: char| c.is_ascii_digit());
    words.find(is_version).map(str::to_owned)
}

pub fn is_supported(initialized: &Value) -> bool {
    let info = &initialized["agentInfo"];
    let version = info["version"].as_str().unwrap_or_default();
    // What comes after a hyphen is a preview.
    let version = version.split('-').next().unwrap_or_default();
    let parts: Vec<u32> = version
        .split('.')
        .map_while(|part| part.parse().ok())
        .collect();
    info["name"] == NAME && parts.first() == Some(&OLDEST[0]) && parts.as_slice() >= &OLDEST[..]
}

/// May take a few seconds.
pub fn catalog(folder: &Path) -> Result<Catalog, ApiError> {
    let launch = Launch::new(folder).ok_or(ApiError::NotInstalled)?;
    let about = launch.introduce().ok_or(ApiError::Failed)?;
    if about.is_signed_in {
        Ok(about.catalog)
    } else {
        Err(ApiError::NotSignedIn)
    }
}

/// Only what the account of the user has. `report` is from `codex doctor`, which knows the
/// model that they have set up.
fn read_catalog(models: &Value, report: &Value) -> Catalog {
    let models = models["models"].as_array().into_iter().flatten();
    let mut models: Vec<&Value> = models.filter(|it| it["visibility"] == "list").collect();
    models.sort_by_key(|model| model["priority"].as_i64().unwrap_or(i64::MAX));
    let read = |model: &Value| {
        let id = model["slug"].as_str()?.to_owned();
        let efforts = model["supported_reasoning_levels"].as_array();
        let efforts = efforts.into_iter().flatten();
        let efforts = efforts.filter_map(|level| level["effort"].as_str());
        Some(Model {
            name: model["display_name"].as_str().unwrap_or(&id).to_owned(),
            vendor: String::new(),
            about: model["description"].as_str().unwrap_or_default().to_owned(),
            efforts: efforts
                .map(|effort| Choice {
                    id: effort.to_owned(),
                    name: effort.to_owned(),
                })
                .collect(),
            id,
        })
    };
    let models: Vec<Model> = models.into_iter().filter_map(read).collect();
    let chosen = report["checks"]["config.load"]["details"]["model"].as_str();
    let chosen = chosen.filter(|model| !model.is_empty() && !model.starts_with('<'));
    // Without a choice, Codex takes the first one.
    let first = models.first().map(|model| model.id.clone());
    Catalog {
        default: chosen.map(str::to_owned).or(first),
        models,
    }
}

/// Whether the user has signed in. Codex itself knows, this app never looks at how.
pub fn is_signed_in() -> bool {
    Launch::new(&env::temp_dir()).is_some_and(|launch| launch.is_signed_in())
}

/// May take a few seconds.
pub fn forget(sessions: &[String]) {
    let Some(launch) = Launch::new(&env::temp_dir()) else {
        return;
    };
    for session in sessions.iter().filter(|session| talk::is_real(session)) {
        launch.ask(&["delete", "--force", session], PATIENCE);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn knows_the_versions_that_keep_to_the_rules() {
        let is_fine = |text: &str| {
            let version = read_version(text);
            is_supported(&json!({ "agentInfo": { "name": NAME, "version": version } }))
        };
        assert!(is_fine("codex-cli 0.180.0\n") && is_fine("codex-cli 0.181.2-alpha.3"));
        assert!(!is_fine("codex-cli 0.179.9") && !is_fine("codex-cli 1.0.0") && !is_fine("codex"));
        assert!(!is_supported(&json!({})));
    }

    #[test]
    fn shows_only_the_models_of_the_account() {
        let models = json!({ "models": [
            { "slug": "b", "display_name": "B", "visibility": "list", "priority": 2 },
            { "slug": "x", "display_name": "X", "visibility": "hide", "priority": 0 },
            { "slug": "a", "display_name": "A", "visibility": "list", "priority": 1,
              "description": "For work",
              "supported_reasoning_levels": [{ "effort": "low" }, { "effort": "high" }] },
        ] });
        let report =
            |model: &str| json!({ "checks": { "config.load": { "details": { "model": model } } } });
        let catalog = read_catalog(&models, &report("<default>"));
        let all = catalog.models.iter();
        let all = all.map(|model| (&*model.id, &*model.name, &*model.about, model.efforts.len()));
        assert_eq!(
            all.collect::<Vec<_>>(),
            [("a", "A", "For work", 2), ("b", "B", "", 0)]
        );
        assert_eq!(catalog.default.as_deref(), Some("a"));

        let chosen = read_catalog(&models, &report("b"));
        assert_eq!(chosen.default.as_deref(), Some("b"));
        let nothing = read_catalog(&json!(null), &json!(null));
        assert!(nothing.models.is_empty() && nothing.default.is_none());
    }
}
