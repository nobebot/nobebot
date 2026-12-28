//! Getting a program and putting it in its place, without the rights of an
//! administrator. A file is not used before its checksum was compared with the
//! list in the app.

use std::{
    env,
    fs::{self, File as Output},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde::Serialize;
use sha2::{Digest, Sha256, Sha512};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};

use super::{
    found::Npm,
    signature,
    tested::{File, Tested},
};
use crate::agent::{claude, engine::Engine, program};

const REGISTRY: &str = "https://registry.npmjs.org/";
/// How long the server may say nothing.
const SILENCE: Duration = Duration::from_secs(20);
/// How long the installer of a program or npm may take. They may download as well.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// What npm says about one version of a package is much shorter.
const LONGEST_ANSWER: u64 = 1 << 20;

/// Why it did not work. Nothing has changed then, unless it says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The bots are working, or another program is being installed.
    Busy,
    /// It is there already, or the user has to do it.
    NothingToDo,
    Cancelled,
    NoConnection,
    /// The file is not the one that was tested.
    WrongFile,
    /// Windows or macOS do not know the signature of the publisher.
    WrongSignature,
    /// No room, or no permission to write there.
    CannotWrite,
    /// The installer of the program or npm has failed.
    InstallerFailed,
    /// Everything went well, but the program does not start or is another version.
    DoesNotWork,
    /// The installer needs a program that is not there.
    MissingTool,
    TookTooLong,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        eprintln!("could not install: {error}");
        Self::CannotWrite
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "stage")]
pub enum Progress {
    Download {
        done: u64,
        size: u64,
    },
    /// This cannot be cancelled any more.
    Install,
    /// What the installer of a publisher says, in its own words.
    Say {
        line: String,
    },
    /// How much it has downloaded, if it says so.
    Part {
        percent: u8,
    },
}

/// One installation.
pub struct Job<'a> {
    pub engine: Engine,
    /// A folder of the app that nobody else uses. It is gone afterwards.
    pub folder: &'a Path,
    pub cancelled: &'a AtomicBool,
    pub report: &'a dyn Fn(Progress),
}

impl Job<'_> {
    /// Downloads the tested version and puts it where the official installer would.
    pub fn download(&self) -> Result<(), Problem> {
        let tested = Tested::of(self.engine);
        let file = tested.file().ok_or(Problem::NothingToDo)?;
        let target = self.engine.program().official();
        let target = target.ok_or(Problem::CannotWrite)?;
        self.prepare()?;
        let result = self.install(file, &target);
        // It is big, and only needed once.
        let _ = fs::remove_dir_all(self.folder);
        result
    }

    /// Also removes what is left of the last time.
    fn prepare(&self) -> io::Result<()> {
        if self.folder.exists() {
            fs::remove_dir_all(self.folder)?;
        }
        fs::create_dir_all(self.folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(self.folder, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    fn install(&self, file: &File, target: &Path) -> Result<(), Problem> {
        let name = file.url.rsplit('/').next().unwrap_or_default();
        let download = self.folder.join(name);
        self.fetch(&agent(true), file, &download)?;
        (self.report)(Progress::Install);
        let is_archive = name.ends_with(".tgz") || name.ends_with(".tar.gz");
        if self.engine == Engine::Claude {
            signature::check(self.engine, &download)?;
            return install_claude(&download, file, target);
        }
        let parent = target.parent().ok_or(Problem::CannotWrite)?;
        fs::create_dir_all(parent)?;
        // In the same folder, so that it only has to be renamed at the end.
        let suffix = env::consts::EXE_SUFFIX;
        let new = parent.join(format!("nobebot-{:016x}.new{suffix}", random()));
        let result = if is_archive {
            unpack(&download, inside(self.engine), &new)
        } else {
            fs::copy(&download, &new).map(drop)
        };
        let result = result
            .map_err(Problem::from)
            .and_then(|()| signature::check(self.engine, &new))
            .and_then(|()| Ok(make_executable(&new)?))
            .and_then(|()| Ok(replace(&new, target)?));
        if result.is_err() {
            let _ = fs::remove_file(&new);
        }
        result
    }

    /// Downloads a file and compares it with its checksum.
    fn fetch(&self, agent: &Agent, file: &File, to: &Path) -> Result<(), Problem> {
        let no_connection = |error: &dyn std::fmt::Display| {
            eprintln!("could not download {}: {error}", file.url);
            Problem::NoConnection
        };
        let progress = |done| {
            (self.report)(Progress::Download {
                done,
                size: file.size,
            });
        };
        progress(0);
        let answer = agent.get(&file.url).call();
        let answer = answer.map_err(|error| no_connection(&error))?;
        if answer.status() != 200 {
            return Err(no_connection(&answer.status()));
        }
        let mut content = answer.into_body().into_reader();
        let mut output = Output::create(to)?;
        let mut hash = Hash::for_length(file.hash.len());
        let mut buffer = vec![0; 1 << 16];
        let mut done = 0;
        let mut told = 0;
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(Problem::Cancelled);
            }
            let read = content.read(&mut buffer);
            let read = read.map_err(|error| no_connection(&error))?;
            if read == 0 {
                break;
            }
            done += read as u64;
            if done > file.size {
                return Err(Problem::WrongFile);
            }
            output.write_all(&buffer[..read])?;
            hash.update(&buffer[..read]);
            if done - told >= file.size / 200 {
                told = done;
                progress(done);
            }
        }
        output.sync_all()?;
        if hash.finish() == file.hash {
            Ok(())
        } else {
            Err(Problem::WrongFile)
        }
    }

    /// Has npm replace what it has installed.
    pub fn update_with_npm(&self, npm: &Npm) -> Result<(), Problem> {
        let tested = Tested::of(self.engine);
        let packages = tested.npm.as_ref().ok_or(Problem::NothingToDo)?;
        let version = tested.version().to_string();
        let agent = agent(true);
        for package in packages.parts().chain([&packages.main]) {
            let integrity = integrity(&agent, REGISTRY, &package.name, &version)?;
            if integrity != package.integrity {
                return Err(Problem::WrongFile);
            }
        }
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(Problem::Cancelled);
        }
        (self.report)(Progress::Install);
        let mut command = npm.command();
        command.args(npm_arguments(&npm.prefix, &packages.main.name, &version));
        run(command)
    }
}

/// npm compares what it downloads with the same checksum.
fn npm_arguments(prefix: &Path, package: &str, version: &str) -> Vec<std::ffi::OsString> {
    let scope = package.split('/').next().unwrap_or_default();
    let mut arguments: Vec<std::ffi::OsString> = vec!["install".into(), "--global".into()];
    arguments.extend(["--prefix".into(), prefix.into()]);
    arguments.extend(
        [
            // The user may have set up others, also only for these names.
            format!("--registry={REGISTRY}"),
            format!("--{scope}:registry={REGISTRY}"),
            // The program comes with these.
            "--include=optional".into(),
            // A script puts the program in its place. npm 12 does not run any without
            // this, and older versions do not know it.
            "--ignore-scripts=false".into(),
            format!("--allow-scripts={package}"),
            "--no-audit".into(),
            "--no-fund".into(),
            "--no-update-notifier".into(),
            format!("{package}@{version}"),
        ]
        .map(Into::into),
    );
    arguments
}

/// The checksum that npm has for a package.
fn integrity(agent: &Agent, registry: &str, name: &str, version: &str) -> Result<String, Problem> {
    let url = format!("{registry}{}/{version}", name.replace('/', "%2f"));
    let failed = |error: &dyn std::fmt::Display| {
        eprintln!("could not ask npm about {name}: {error}");
        Problem::NoConnection
    };
    let answer = agent.get(&url).call().map_err(|error| failed(&error))?;
    if answer.status() != 200 {
        return Err(failed(&answer.status()));
    }
    let mut text = Vec::new();
    let content = answer.into_body().into_reader();
    let read = content.take(LONGEST_ANSWER).read_to_end(&mut text);
    read.map_err(|error| failed(&error))?;
    let about: serde_json::Value = serde_json::from_slice(&text).unwrap_or_default();
    let integrity = about["dist"]["integrity"].as_str();
    Ok(integrity.unwrap_or_default().to_owned())
}

/// Only follows addresses from the list in the app, so no server can send us to
/// another one.
fn agent(is_secure: bool) -> Agent {
    let tls = TlsConfig::builder()
        // What the system trusts, because companies may have their own.
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .https_only(is_secure)
        .max_redirects(0)
        .timeout_resolve(Some(SILENCE))
        .timeout_connect(Some(SILENCE))
        .timeout_recv_response(Some(SILENCE))
        .timeout_per_read(Some(SILENCE))
        .tls_config(tls)
        .build()
        .into()
}

enum Hash {
    Short(Sha256),
    Long(Box<Sha512>),
}

impl Hash {
    fn for_length(digits: usize) -> Self {
        if digits == 64 {
            Self::Short(Sha256::new())
        } else {
            Self::Long(Box::default())
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Short(hash) => hash.update(data),
            Self::Long(hash) => hash.update(data),
        }
    }

    fn finish(self) -> String {
        let digits = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        match self {
            Self::Short(hash) => digits(&hash.finalize()),
            Self::Long(hash) => digits(&hash.finalize()),
        }
    }
}

/// Lets the official installer do it, which also takes care of old versions. Then
/// makes sure that it has installed the same file.
fn install_claude(download: &Path, file: &File, target: &Path) -> Result<(), Problem> {
    make_executable(download)?;
    let mut command = Command::new(download);
    let version = Tested::of(Engine::Claude).version().to_string();
    command.args(["install", &version]);
    command.current_dir(download.parent().unwrap_or(Path::new(".")));
    claude::forget_session(&mut command);
    run(command)?;
    let mut hash = Hash::for_length(file.hash.len());
    let mut installed = Output::open(target).map_err(|_| Problem::InstallerFailed)?;
    let mut buffer = vec![0; 1 << 16];
    loop {
        match installed.read(&mut buffer)? {
            0 => break,
            read => hash.update(&buffer[..read]),
        }
    }
    if hash.finish() == file.hash {
        Ok(())
    } else {
        Err(Problem::WrongFile)
    }
}

fn run(mut command: Command) -> Result<(), Problem> {
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    match program::output(command, PATIENCE) {
        Some((true, _)) => Ok(()),
        Some((false, text)) => {
            eprintln!("the installer failed: {}", String::from_utf8_lossy(&text));
            Err(Problem::InstallerFailed)
        }
        None => Err(Problem::InstallerFailed),
    }
}

/// Where the program is in the archive.
fn inside(engine: Engine) -> &'static str {
    match engine {
        Engine::OpenCode if cfg!(windows) => "package/bin/opencode.exe",
        Engine::OpenCode => "package/bin/opencode",
        _ => "antigravity",
    }
}

/// Takes out one file, and ignores all others.
fn unpack(archive: &Path, name: &str, to: &Path) -> io::Result<()> {
    let archive = flate2::read::GzDecoder::new(Output::open(archive)?);
    for entry in tar::Archive::new(archive).entries()? {
        let mut entry = entry?;
        if entry.header().entry_type().is_file() && entry.path()? == Path::new(name) {
            let mut output = Output::create_new(to)?;
            io::copy(&mut entry, &mut output)?;
            return output.sync_all();
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("there is no {name} in the archive"),
    ))
}

fn make_executable(program: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(program, fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = program;
    Ok(())
}

/// Puts the new program in the place of the old one, which may still be running.
fn replace(new: &Path, target: &Path) -> io::Result<()> {
    if !cfg!(windows) || !target.exists() {
        return fs::rename(new, target);
    }
    // Windows does not replace a running program, but it lets us move it away.
    let old = old_name(target);
    if old.exists() {
        fs::remove_file(&old)?;
    }
    fs::rename(target, &old)?;
    fs::rename(new, target).inspect_err(|_| {
        let _ = fs::rename(&old, target);
    })?;
    // Not while it is running. Then the next update does it.
    let _ = fs::remove_file(&old);
    Ok(())
}

fn old_name(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(".old");
    target.with_file_name(name)
}

fn random() -> u64 {
    getrandom::u64().unwrap_or_default()
}

/// Where the programs of the user are, for a command that the user can run.
pub fn is_on_path(program: &Path) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).any(|folder| Some(folder.as_path()) == program.parent())
}

#[cfg(test)]
#[path = "work_tests.rs"]
mod tests;
