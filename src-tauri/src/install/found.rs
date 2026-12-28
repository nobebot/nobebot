//! What is installed, and how it came there. Only what we know how to replace
//! gets replaced, and nothing gets a second copy next to it.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use serde::Serialize;

use super::{
    recipe::{self, Machine, System},
    signature,
    tested::{Tested, Version},
};
use crate::agent::{
    engine::Engine,
    program::{self, Found},
};

const PATIENCE: Duration = Duration::from_secs(20);
const NPM: &[&str] = if cfg!(windows) {
    &["npm.cmd"]
} else {
    &["npm"]
};

/// How a program came to the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// With the official installer, or with ours, which does the same.
    Official,
    /// With `npm install --global`, for example under nvm.
    Npm { prefix: PathBuf },
    /// Homebrew, a package of the system, another tool, or a script of the user.
    Other,
}

/// How the installed version compares to the tested one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Tested,
    Older,
    Newer,
    /// It did not say.
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct Installed {
    version: Option<String>,
    path: PathBuf,
    pub standing: Standing,
}

impl Installed {
    /// Whether it can at least say that.
    pub fn has_version(&self) -> bool {
        self.version.is_some()
    }
}

/// How the publisher installs a program that is not there.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Instructions {
    command: &'static str,
    sources: &'static [&'static str],
    docs: &'static str,
    /// Where it goes.
    target: PathBuf,
    /// How much there is to download, in bytes. It may be a bit more or less, because the
    /// publisher installs the newest version.
    size: Option<u64>,
}

/// What we can do about an older program.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub way: Way,
    /// How much there is to download, in bytes.
    size: u64,
    /// The server that it comes from.
    source: &'static str,
    /// Where it goes.
    target: PathBuf,
    /// Whose signature the system checks as well.
    signer: Option<&'static str>,
    /// The first number of the version changes, so it may work differently.
    is_big_step: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Download,
    Npm,
}

/// Everything there is to know about one program.
#[derive(Debug, Serialize)]
pub struct Look {
    pub installed: Option<Installed>,
    /// The version that the engine was tested with.
    tested: String,
    /// Not if everything is fine, or if the user has to do it.
    pub offer: Option<Offer>,
    /// Only for a program that is not there, if there is one for this computer.
    install: Option<Instructions>,
    /// The command for the terminal. Nothing without the program.
    sign_in: Option<String>,
    /// `None` if the program has no way to say it.
    is_signed_in: Option<bool>,
    #[serde(skip)]
    pub npm: Option<Npm>,
}

/// npm, and where it puts its programs.
#[derive(Clone, Debug)]
pub struct Npm {
    pub program: Found,
    pub prefix: PathBuf,
}

impl Npm {
    pub fn command(&self) -> Command {
        // It would read the settings of a project.
        let folder = env::home_dir().unwrap_or_else(env::temp_dir);
        self.program.command(&folder)
    }

    /// Whether it can work without the rights of an administrator.
    fn may_write(&self) -> bool {
        let packages = packages(&self.prefix);
        let name = format!(".nobebot-{:016x}", getrandom::u64().unwrap_or_default());
        [packages, programs(&self.prefix)].iter().all(|folder| {
            let file = folder.join(&name);
            fs::write(&file, "").is_ok() && fs::remove_file(&file).is_ok()
        })
    }
}

/// Looks at all of them at once. May take a few seconds.
pub fn look_at_all() -> Vec<(Engine, Look)> {
    let threads = Engine::ALL.map(|engine| (engine, thread::spawn(move || look(engine))));
    let looks = threads.into_iter();
    looks
        .filter_map(|(engine, thread)| Some((engine, thread.join().ok()?)))
        .collect()
}

/// May take a few seconds.
pub fn look(engine: Engine) -> Look {
    let tested = Tested::of(engine);
    let version = tested.version();
    let mut look = Look {
        installed: None,
        tested: version.to_string(),
        offer: None,
        install: None,
        sign_in: None,
        is_signed_in: None,
        npm: None,
    };
    let download = |is_big_step| {
        // There is none for Codex.
        let file = tested.file()?;
        Some(Offer {
            way: Way::Download,
            size: file.size,
            source: host(&file.url),
            target: engine.program().official()?,
            signer: signature::publisher(engine),
            is_big_step,
        })
    };
    let Some(found) = engine.program().find() else {
        look.install = instructions(engine);
        return look;
    };
    let mut command = found.command(&env::temp_dir());
    command.arg("--version");
    let installed = ask(command);
    let standing = compare(installed, version);
    let is_big_step = installed.is_some_and(|installed| installed.major() != version.major());
    look.installed = Some(Installed {
        version: installed.map(|version| version.to_string()),
        path: found.program.clone(),
        standing,
    });
    look.sign_in = Some(super::sign_in(engine, &found.program));
    look.is_signed_in = engine.is_signed_in(installed.map(|version| version.0));
    if standing != Standing::Older {
        return look;
    }
    match origin(engine, &found.program) {
        Origin::Official => look.offer = download(is_big_step),
        Origin::Npm { prefix } => {
            let Some(package) = &tested.npm else {
                return look;
            };
            let near = env::join_paths([programs(&prefix)]).unwrap_or_default();
            let program = program::search(NPM, &near, None)
                .or_else(|| program::search(NPM, &found.path, None));
            let Some(program) = program else {
                return look;
            };
            let npm = Npm {
                program: Found {
                    program,
                    path: found.path,
                },
                prefix,
            };
            if !npm.may_write() {
                return look;
            }
            look.offer = Some(Offer {
                way: Way::Npm,
                size: package.main.size + package.parts().map(|part| part.size).sum::<u64>(),
                source: "registry.npmjs.org",
                target: npm.prefix.clone(),
                signer: None,
                is_big_step,
            });
            look.npm = Some(npm);
        }
        Origin::Other => {}
    }
    look
}

fn instructions(engine: Engine) -> Option<Instructions> {
    let recipe = recipe::recipe(engine, System::CURRENT, Machine::current()?)?;
    Some(Instructions {
        command: recipe.command,
        sources: recipe.sources,
        docs: recipe.docs,
        target: engine.program().official()?,
        size: Tested::of(engine).file().map(|file| file.size),
    })
}

fn ask(command: Command) -> Option<Version> {
    let (_, text) = program::output(command, PATIENCE)?;
    Version::find(&String::from_utf8_lossy(&text))
}

fn compare(installed: Option<Version>, tested: Version) -> Standing {
    match installed.map(|installed| installed.cmp(&tested)) {
        None => Standing::Unknown,
        Some(std::cmp::Ordering::Less) => Standing::Older,
        Some(std::cmp::Ordering::Equal) => Standing::Tested,
        Some(std::cmp::Ordering::Greater) => Standing::Newer,
    }
}

fn host(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or(url)
}

pub fn origin(engine: Engine, program: &Path) -> Origin {
    let is_official = || is_official(engine, program, &engine.program().official()?);
    if is_official().unwrap_or(false) {
        return Origin::Official;
    }
    let npm = Tested::of(engine).npm.as_ref();
    match npm.and_then(|npm| npm_prefix(program, &npm.main.name)) {
        Some(prefix) => Origin::Npm { prefix },
        None => Origin::Other,
    }
}

fn is_official(engine: Engine, program: &Path, official: &Path) -> Option<bool> {
    let is_there = program.file_name() == official.file_name()
        && fs::canonicalize(program.parent()?).ok()?
            == fs::canonicalize(official.parent()?).ok()?;
    if !is_there {
        return Some(false);
    }
    let is_link = program.symlink_metadata().ok()?.is_symlink();
    // The installer of Claude Code keeps several versions, and a link to one.
    // Users may have put a script there instead.
    if engine == Engine::Claude && cfg!(unix) {
        let versions = official.parent()?.parent()?.join("share/claude/versions");
        let real = fs::canonicalize(program).ok()?;
        return Some(is_link && real.starts_with(fs::canonicalize(versions).ok()?));
    }
    Some(!is_link)
}

/// The folder that npm was told to install into, if it has installed this program.
fn npm_prefix(program: &Path, package: &str) -> Option<PathBuf> {
    let folder = fs::canonicalize(program.parent()?).ok()?;
    let prefix = if cfg!(windows) {
        // The program is a script next to the packages.
        program.parent()?.to_owned()
    } else {
        // The program is a link into its package.
        folder.parent()?.to_owned()
    };
    let package = packages(&prefix).join(package);
    if !package.join("package.json").is_file() {
        return None;
    }
    let real = fs::canonicalize(program).ok()?;
    let is_its = cfg!(windows) || real.starts_with(fs::canonicalize(&package).ok()?);
    is_its.then_some(prefix)
}

fn packages(prefix: &Path) -> PathBuf {
    if cfg!(windows) {
        prefix.join("node_modules")
    } else {
        prefix.join("lib").join("node_modules")
    }
}

fn programs(prefix: &Path) -> PathBuf {
    if cfg!(windows) {
        prefix.to_owned()
    } else {
        prefix.join("bin")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn write(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn compares_with_the_tested_version() {
        let compare = |installed| super::compare(Version::find(installed), Version([2, 6, 7]));
        assert_eq!(compare("2.6.7"), Standing::Tested);
        assert_eq!(compare("1.19.6"), Standing::Older);
        assert_eq!(compare("2.6.10"), Standing::Newer);
        assert_eq!(compare("hello"), Standing::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn knows_who_has_installed_it() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new();
        let home = &temp.0;
        // Like nvm.
        let prefix = home.join("node/v26");
        let real = packages(&prefix).join("@opencode/cli/bin/opencode.exe");
        write(&real);
        write(&packages(&prefix).join("@opencode/cli/package.json"));
        fs::create_dir_all(prefix.join("bin")).unwrap();
        let program = prefix.join("bin/opencode");
        symlink(&real, &program).unwrap();
        assert_eq!(npm_prefix(&program, "@opencode/cli"), Some(prefix.clone()));
        // Version 1 is in another package with the same program.
        assert_eq!(npm_prefix(&program, "opencode-ai"), None);

        // A program of its own next to the packages of npm.
        let other = prefix.join("bin/other");
        write(&other);
        assert_eq!(npm_prefix(&other, "@opencode/cli"), None);

        // The installer of Claude Code.
        let official = home.join(".local/bin/claude");
        let version = home.join(".local/share/claude/versions/2.1.357");
        write(&version);
        fs::create_dir_all(official.parent().unwrap()).unwrap();
        symlink(&version, &official).unwrap();
        let is_official = |engine, program| super::is_official(engine, program, &official);
        assert_eq!(is_official(Engine::Claude, &official), Some(true));
        assert_eq!(is_official(Engine::Claude, &program), Some(false));
        // A link to somewhere else belongs to the user.
        assert_eq!(is_official(Engine::Antigravity, &official), Some(false));
        fs::remove_file(&official).unwrap();
        write(&official);
        assert_eq!(is_official(Engine::Claude, &official), Some(false));
        assert_eq!(is_official(Engine::Antigravity, &official), Some(true));
    }

    #[cfg(windows)]
    #[test]
    fn knows_what_npm_has_installed() {
        let temp = TempDir::new();
        let prefix = temp.0.join("npm");
        let program = prefix.join("opencode.cmd");
        write(&program);
        assert_eq!(npm_prefix(&program, "@opencode/cli"), None);
        write(&packages(&prefix).join("@opencode/cli/package.json"));
        assert_eq!(npm_prefix(&program, "@opencode/cli"), Some(prefix));
        assert_eq!(npm_prefix(&program, "opencode-ai"), None);
    }

    #[test]
    fn sees_whether_npm_needs_an_administrator() {
        let temp = TempDir::new();
        let npm = Npm {
            program: Found {
                program: "npm".into(),
                path: "".into(),
            },
            prefix: temp.0.clone(),
        };
        assert!(!npm.may_write(), "there is no such folder");
        fs::create_dir_all(packages(&temp.0)).unwrap();
        fs::create_dir_all(programs(&temp.0)).unwrap();
        assert!(npm.may_write());
        assert_eq!(fs::read_dir(packages(&temp.0)).unwrap().count(), 0);
    }
}
