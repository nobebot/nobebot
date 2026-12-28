//! The programs that can play the bots.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    acp::{Agent, Message},
    antigravity::{self, StartError},
    claude, codex, opencode, opencode_project,
    options::Choice,
    program::{ApiError, Program},
};
use crate::team::{Bot, BotId, Permissions, Team};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    OpenCode,
    Antigravity,
    Claude,
    Codex,
}

/// One running program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    /// Plays everybody in the team, each in a session of their own.
    OpenCode,
    /// Takes its rules when it starts, so it plays only one bot.
    Antigravity(BotId),
    /// The same, but it only runs while the bot has something to do.
    Claude(BotId),
    /// The same.
    Codex(BotId),
}

#[derive(Debug)]
pub enum LaunchError {
    NotInstalled,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// Who offers it, if the engine says so.
    pub vendor: String,
    /// How much it can be told to think. Empty if there is no choice.
    pub efforts: Vec<Choice>,
    /// What the engine says that it is good at. Only for a model that chooses one.
    #[serde(skip)]
    pub about: String,
}

/// What an engine offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Catalog {
    pub models: Vec<Model>,
    /// The model that it uses without a choice, if it tells.
    pub default: Option<String>,
}

impl Engine {
    pub const ALL: [Self; 4] = [Self::OpenCode, Self::Antigravity, Self::Claude, Self::Codex];

    pub fn host(self, bot: BotId) -> Host {
        match self {
            Self::OpenCode => Host::OpenCode,
            Self::Antigravity => Host::Antigravity(bot),
            Self::Claude => Host::Claude(bot),
            Self::Codex => Host::Codex(bot),
        }
    }

    /// Off until the user has read what that means, and switches it on.
    pub fn is_experimental(self) -> bool {
        self == Self::Claude
    }

    /// Whether a model can answer without getting to know any tools. Must match
    /// `WITHOUT_TOOLS` in src/panel/draft.ts.
    pub fn works_without_tools(self) -> bool {
        match self {
            Self::OpenCode | Self::Claude => true,
            // It has rules for some tools, but no way to switch off all of them.
            Self::Antigravity => false,
            // The sandbox stops its commands, but it would still try them.
            Self::Codex => false,
        }
    }

    /// What of this it can keep to. Never more.
    pub fn narrow(self, may: Permissions) -> Permissions {
        match self {
            Self::Codex => codex::narrow(may),
            Self::OpenCode | Self::Antigravity | Self::Claude => may,
        }
    }

    /// Whether the user has signed in, if this version has a way to say it. May take a few
    /// seconds.
    pub fn is_signed_in(self, version: Option<[u32; 3]>) -> Option<bool> {
        match self {
            Self::Claude => claude::is_signed_in(),
            Self::Codex => Some(codex::is_signed_in()),
            // It also has models that need no account.
            Self::OpenCode => None,
            Self::Antigravity => antigravity::is_signed_in(version?),
        }
    }

    /// Whether it cannot ask before it does something. Then it gets to know what the user
    /// has decided with every message, and refuses the rest.
    pub fn never_asks(self) -> bool {
        self == Self::Codex
    }

    /// Whether a bot can open the files of its skills, which are not in the project. Must
    /// match `isTextOnly` in src/panel/library.ts.
    pub fn opens_skills(self) -> bool {
        match self {
            // It asks the app, which knows the skills.
            Self::OpenCode => true,
            // The app names the folders with every message.
            Self::Claude | Self::Codex => true,
            // Its rules close everything outside of the project, and are the same for
            // several bots. Whatever it offers instead was never tried with an account.
            Self::Antigravity => false,
        }
    }

    /// Starts it for a single answer, see `solo`. May take a few seconds.
    pub fn start_solo(
        self,
        folder: &Path,
        may: Permissions,
        system: &str,
        receive: impl FnMut(Option<Message>) + Send + 'static,
    ) -> Result<Agent, LaunchError> {
        let command = match self {
            Self::OpenCode => {
                opencode::solo_command(folder, may, system).ok_or(LaunchError::NotInstalled)?
            }
            Self::Antigravity => antigravity_command(folder, may)?,
            Self::Claude => return claude::start_solo(folder, may, system.to_owned(), receive),
            Self::Codex => return codex::start_solo(folder, may, system.to_owned(), receive),
        };
        Agent::spawn(command, receive).map_err(|error| LaunchError::Failed(error.to_string()))
    }

    /// The mode that a session has to be in for our rules to apply.
    pub fn mode(self, bot: &Bot) -> String {
        match self {
            Self::OpenCode => bot.agent(),
            Self::Antigravity | Self::Claude | Self::Codex => "default".to_owned(),
        }
    }

    pub fn is_supported(self, initialized: &Value) -> bool {
        match self {
            Self::OpenCode => opencode::is_supported(initialized),
            Self::Antigravity => antigravity::is_supported(initialized),
            Self::Claude => claude::is_supported(initialized),
            Self::Codex => codex::is_supported(initialized),
        }
    }

    /// The source of its events, see docs/events.md.
    pub fn source(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::Antigravity => "antigravity",
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// What it runs in this folder without asking, and without a way for us to
    /// prevent it.
    pub fn programs_in(self, folder: &Path) -> Vec<PathBuf> {
        match self {
            Self::OpenCode => opencode_project::programs_in(folder),
            Self::Antigravity => antigravity::programs_in(folder),
            // We start it without the settings of the project.
            Self::Claude | Self::Codex => Vec::new(),
        }
    }

    /// May take a few seconds. OpenCode loads the plugins in the folder for it.
    pub fn catalog(self, folder: &Path) -> Result<Catalog, ApiError> {
        match self {
            Self::OpenCode => opencode::catalog(folder),
            Self::Antigravity => antigravity::catalog(folder),
            Self::Claude => claude::catalog(folder),
            Self::Codex => codex::catalog(folder),
        }
    }

    /// Deletes what it remembers of these sessions, if there is a way. May take a
    /// few seconds.
    pub fn forget(self, sessions: &[String]) {
        match self {
            Self::OpenCode => opencode::forget(sessions),
            Self::Codex => codex::forget(sessions),
            // Claude Code deletes old conversations by itself. Antigravity cannot do
            // it through the protocol.
            Self::Antigravity | Self::Claude => {}
        }
    }

    pub fn program(self) -> &'static Program {
        match self {
            Self::OpenCode => &opencode::PROGRAM,
            Self::Antigravity => &antigravity::PROGRAM,
            Self::Claude => &claude::PROGRAM,
            Self::Codex => &codex::PROGRAM,
        }
    }
}

fn antigravity_command(folder: &Path, may: Permissions) -> Result<Command, LaunchError> {
    antigravity::command(folder, may).map_err(|error| match error {
        StartError::NotInstalled => LaunchError::NotInstalled,
        StartError::Failed(error) => LaunchError::Failed(error.to_string()),
    })
}

impl Host {
    /// Starts it. `receive` gets its messages, and `None` when it exits. May take
    /// a few seconds.
    pub fn start(
        self,
        folder: &Path,
        team: &Team,
        boss_prompt: &str,
        receive: impl FnMut(Option<Message>) + Send + 'static,
    ) -> Result<Agent, LaunchError> {
        let find = |bot| {
            let bot = team.bot(bot);
            bot.ok_or_else(|| LaunchError::Failed(String::new()))
        };
        let command = match self {
            Self::OpenCode => {
                opencode::command(folder, team, boss_prompt).ok_or(LaunchError::NotInstalled)?
            }
            Self::Antigravity(bot) => antigravity_command(folder, find(bot)?.permissions())?,
            Self::Claude(bot) => {
                let bot = find(bot)?;
                let prompt = (bot.id == team.boss().id).then(|| boss_prompt.to_owned());
                return claude::start(folder, bot.permissions(), prompt, receive);
            }
            Self::Codex(bot) => {
                let bot = find(bot)?;
                let prompt = (bot.id == team.boss().id).then(|| boss_prompt.to_owned());
                return codex::start(folder, bot.permissions(), prompt, receive);
            }
        };
        Agent::spawn(command, receive).map_err(|error| LaunchError::Failed(error.to_string()))
    }
}
