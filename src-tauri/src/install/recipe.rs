//! How the publishers say that their programs get installed, for every system. These
//! commands are a part of the app: nothing that a bot, a project or a skill says gets into
//! them. Compared with the documentation on 2026-12-28, see "How programs get installed" in
//! docs/roadmap.md.

use std::env::consts;

use super::tested;
use crate::agent::engine::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Linux,
    MacOs,
    Windows,
}

impl System {
    pub const CURRENT: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::MacOs
    } else {
        Self::Linux
    };
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Linux, Self::MacOs, Self::Windows];
}

/// What matters about the processor and the libraries of a computer.
#[derive(Clone, Copy, Debug)]
pub struct Machine {
    pub is_arm: bool,
    /// Without AVX2.
    pub is_old: bool,
    /// Alpine and others.
    pub has_musl: bool,
}

impl Machine {
    /// `None` if none of the programs is made for it.
    pub fn current() -> Option<Self> {
        matches!(consts::ARCH, "x86_64" | "aarch64").then(|| Self {
            is_arm: consts::ARCH == "aarch64",
            is_old: !tested::has_avx2(),
            has_musl: tested::has_musl(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// What gets run, and what the user can also run in a terminal.
    pub command: &'static str,
    /// The servers that it uses, the one with the instructions first.
    pub sources: &'static [&'static str],
    /// Where the publisher describes it.
    pub docs: &'static str,
}

const CLAUDE: &str = "https://code.claude.com/docs/en/setup";
const CODEX: &str = "https://learn.chatgpt.com/docs/codex/cli";
const ANTIGRAVITY: &str = "https://antigravity.google/docs/getting-started/?tab=cli";
const OPENCODE: &str = "https://opencode.ai/docs/";

/// OpenCode has no script for Windows, only the program itself. It goes where the script for
/// the other systems puts it.
macro_rules! opencode_for_windows {
    ($file:literal) => {
        concat!(
            "$ErrorActionPreference = 'Stop'; ",
            "$zip = \"$env:TEMP\\nobebot-opencode.zip\"; ",
            "irm https://opencode.ai/update/api/latest/cli/opencode/",
            $file,
            " -OutFile $zip; ",
            "Expand-Archive $zip \"$env:USERPROFILE\\.opencode\\bin\" -Force; ",
            "Remove-Item $zip"
        )
    };
}

/// `None` if the publisher has nothing for this computer.
pub fn recipe(engine: Engine, system: System, machine: Machine) -> Option<Recipe> {
    let is_windows = system == System::Windows;
    Some(match engine {
        Engine::Claude => Recipe {
            command: if is_windows {
                "irm https://claude.ai/install.ps1 | iex"
            } else {
                "curl -fsSL https://claude.ai/install.sh | bash"
            },
            sources: &["claude.ai", "downloads.claude.ai"],
            docs: CLAUDE,
        },
        Engine::Codex => Recipe {
            command: if is_windows {
                "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\""
            } else {
                "curl -fsSL https://chatgpt.com/codex/install.sh | sh"
            },
            sources: &["chatgpt.com", "releases.openai.com", "github.com"],
            docs: CODEX,
        },
        Engine::Antigravity if machine.has_musl => return None,
        Engine::Antigravity => Recipe {
            command: if is_windows {
                "irm https://antigravity.google/cli/install.ps1 | iex"
            } else {
                "curl -fsSL https://antigravity.google/cli/install.sh | bash"
            },
            sources: &[
                "antigravity.google",
                "antigravity-cli-auto-updater-974169037036.us-central1.run.app",
                "storage.googleapis.com",
            ],
            docs: ANTIGRAVITY,
        },
        Engine::OpenCode if is_windows => Recipe {
            command: match (machine.is_arm, machine.is_old) {
                (true, _) => opencode_for_windows!("opencode-windows-arm64.zip"),
                (_, true) => opencode_for_windows!("opencode-windows-x64-baseline.zip"),
                _ => opencode_for_windows!("opencode-windows-x64.zip"),
            },
            sources: &["opencode.ai"],
            docs: OPENCODE,
        },
        Engine::OpenCode => Recipe {
            command: "curl -fsSL https://opencode.ai/v2/install | bash",
            sources: &["opencode.ai", "registry.npmjs.org"],
            docs: OPENCODE,
        },
    })
}

impl Recipe {
    /// The shell that runs it, and what it gets. The command itself stays as it is.
    pub fn shell(&self, system: System) -> (&'static str, Vec<&'static str>) {
        if system != System::Windows {
            // Otherwise nobody would notice that the script could not be downloaded.
            return ("bash", vec!["-o", "pipefail", "-c", self.command]);
        }
        let mut arguments = vec!["-NoProfile", "-NonInteractive"];
        // This one starts PowerShell itself, which is what we do here.
        let inside = self
            .command
            .strip_prefix("powershell -ExecutionPolicy ByPass -c \"")
            .and_then(|command| command.strip_suffix('"'));
        if inside.is_some() {
            arguments.extend(["-ExecutionPolicy", "ByPass"]);
        }
        arguments.extend(["-Command", inside.unwrap_or(self.command)]);
        ("powershell.exe", arguments)
    }
}

/// What the user runs to sign in, without anything that would choose one of the ways for
/// them. `claude` and `agy` ask how, and `claude auth login` and `agy login` do not.
pub fn sign_in(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Claude | Engine::Antigravity => &[],
        Engine::Codex => &["login"],
        Engine::OpenCode => &["auth", "login"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: Machine = Machine {
        is_arm: false,
        is_old: false,
        has_musl: false,
    };

    /// All recipes for all computers.
    fn all() -> Vec<(Engine, System, Recipe)> {
        let mut all = Vec::new();
        for engine in Engine::ALL {
            for system in System::ALL {
                for (is_arm, is_old) in [(false, false), (false, true), (true, false)] {
                    let machine = Machine {
                        is_arm,
                        is_old,
                        ..USUAL
                    };
                    all.push((engine, system, recipe(engine, system, machine).unwrap()));
                }
            }
        }
        all
    }

    #[test]
    fn every_system_has_the_documented_command() {
        let command = |engine, system| recipe(engine, system, USUAL).unwrap().command;
        for system in [System::Linux, System::MacOs] {
            for (engine, script) in [
                (Engine::Claude, "https://claude.ai/install.sh | bash"),
                (Engine::Codex, "https://chatgpt.com/codex/install.sh | sh"),
                (
                    Engine::Antigravity,
                    "https://antigravity.google/cli/install.sh | bash",
                ),
                (Engine::OpenCode, "https://opencode.ai/v2/install | bash"),
            ] {
                assert_eq!(command(engine, system), format!("curl -fsSL {script}"));
            }
        }
        let windows = |engine| command(engine, System::Windows);
        assert_eq!(
            windows(Engine::Claude),
            "irm https://claude.ai/install.ps1 | iex"
        );
        assert_eq!(
            windows(Engine::Antigravity),
            "irm https://antigravity.google/cli/install.ps1 | iex"
        );
        assert_eq!(
            windows(Engine::Codex),
            "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\""
        );
        assert!(windows(Engine::OpenCode).contains("/opencode-windows-x64.zip "));
    }

    #[test]
    fn nothing_needs_an_administrator() {
        for (engine, _, recipe) in all() {
            let command = recipe.command.to_lowercase();
            for word in ["sudo", "doas", "pkexec", "su ", "runas", "npm", "winget"] {
                assert!(!command.contains(word), "{engine:?}: {command}");
            }
        }
    }

    #[test]
    fn everything_comes_from_the_publisher_and_encrypted() {
        for (engine, _, recipe) in all() {
            let mut addresses = recipe.command.split("https://").skip(1);
            let address = addresses.next().unwrap();
            assert_eq!(addresses.next(), None, "{engine:?}");
            assert_eq!(address.split('/').next(), Some(recipe.sources[0]));
            assert!(!recipe.command.contains("http://"));
            assert!(recipe.docs.starts_with("https://"));
        }
    }

    #[test]
    fn the_shell_gets_the_command_as_it_is() {
        for (engine, system, recipe) in all() {
            let (shell, arguments) = recipe.shell(system);
            let last = *arguments.last().unwrap();
            if system != System::Windows {
                assert_eq!((shell, last), ("bash", recipe.command));
                continue;
            }
            assert_eq!(shell, "powershell.exe");
            assert!(recipe.command.contains(last));
            // Only where the publisher says so.
            let is_loose = arguments.contains(&"ByPass");
            assert_eq!(is_loose, engine == Engine::Codex);
            assert!(!last.contains("powershell"));
        }
    }

    #[test]
    fn windows_gets_the_program_for_its_processor() {
        let file = |is_arm, is_old| {
            let machine = Machine {
                is_arm,
                is_old,
                ..USUAL
            };
            let recipe = recipe(Engine::OpenCode, System::Windows, machine).unwrap();
            let name = recipe.command.split("/opencode/").nth(1).unwrap();
            name.split(' ').next().unwrap()
        };
        assert_eq!(file(false, false), "opencode-windows-x64.zip");
        assert_eq!(file(false, true), "opencode-windows-x64-baseline.zip");
        assert_eq!(file(true, false), "opencode-windows-arm64.zip");
    }

    #[test]
    fn antigravity_does_not_work_with_musl() {
        let machine = Machine {
            has_musl: true,
            ..USUAL
        };
        assert_eq!(recipe(Engine::Antigravity, System::Linux, machine), None);
        assert!(recipe(Engine::Claude, System::Linux, machine).is_some());
    }

    #[test]
    fn signing_in_leaves_the_choice_to_the_user() {
        for engine in Engine::ALL {
            for argument in sign_in(engine) {
                assert!(!argument.starts_with('-'), "{engine:?}: {argument}");
            }
        }
    }
}
