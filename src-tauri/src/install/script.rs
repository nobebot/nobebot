//! Runs the installer of a publisher: shows how far it is, can end it, and finds out why it
//! has failed.

use std::{
    collections::VecDeque,
    env,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use regex::Regex;
use serde::Serialize;

use super::{
    found,
    recipe::{Recipe, System},
    work::{Problem, Progress},
};
use crate::agent::{
    claude,
    engine::Engine,
    program::{self, Found},
};

/// How long everything may take. The programs have hundreds of megabytes.
const PATIENCE: Duration = Duration::from_secs(30 * 60);
/// How often we look whether the user has changed their mind.
const PULSE: Duration = Duration::from_millis(100);
/// How long it may take to clean up when it has to end.
const GRACE: Duration = Duration::from_secs(3);
/// How long the rest of what it has said may take. Something may go on in the background,
/// and keep the pipe open.
const REST: Duration = Duration::from_millis(500);
/// How many of the last lines tell what has happened.
const LAST_LINES: usize = 6;
const LONGEST_LINE: usize = 300;

/// The process that is running now. The end of the app has to end it as well.
static RUNNING: Mutex<Option<u32>> = Mutex::new(None);

/// Why it did not work, for the panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub problem: Problem,
    /// What the installer has said at the end, or what is missing.
    pub detail: Option<String>,
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self {
            problem,
            detail: None,
        }
    }
}

/// Installs a program that is not there yet.
pub fn install(
    engine: Engine,
    recipe: Recipe,
    cancelled: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(), Failure> {
    let command = command(recipe, System::CURRENT)?;
    let target = engine.program().official();
    let was_there = target.as_ref().is_some_and(|it| it.exists());
    let done = run(command, cancelled, report).and_then(|lines| {
        let installed = found::look(engine).installed;
        let is_working = installed.is_some_and(|installed| installed.has_version());
        is_working.then_some(()).ok_or(Failure {
            problem: Problem::DoesNotWork,
            detail: join(&lines),
        })
    });
    if let (Err(_), Some(target), false) = (&done, target, was_there) {
        remove_half(engine, &target);
    }
    done
}

/// An installer that had to end may have copied only a part of the program. The next one
/// would then say that everything is there already.
fn remove_half(engine: Engine, target: &Path) {
    let is_file = target.symlink_metadata().is_ok_and(|it| it.is_file());
    let works = || {
        found::look(engine)
            .installed
            .is_some_and(|it| it.has_version())
    };
    if is_file && !works() {
        let _ = std::fs::remove_file(target);
    }
}

fn command(recipe: Recipe, system: System) -> Result<Command, Failure> {
    let (shell, arguments) = recipe.shell(system);
    let missing = |name: &str| Failure {
        problem: Problem::MissingTool,
        detail: Some(name.to_owned()),
    };
    let shell = if system == System::Windows {
        Found {
            program: system_folder().join(r"WindowsPowerShell\v1.0\powershell.exe"),
            path: env::var_os("PATH").unwrap_or_default(),
        }
    } else {
        program::find("curl").ok_or_else(|| missing("curl"))?;
        program::find(shell).ok_or_else(|| missing(shell))?
    };
    // It would read the settings of a project.
    let mut command = shell.command(&env::home_dir().unwrap_or_else(env::temp_dir));
    command.args(arguments);
    clean(&mut command);
    Ok(command)
}

/// Takes away what would lead the installer somewhere else than the panel says, or make it
/// ask something.
fn clean(command: &mut Command) {
    claude::forget_session(command);
    for (name, _) in env::vars_os() {
        let name = name.to_string_lossy();
        // `VERSION` is what the one of OpenCode installs.
        let is_known = ["VERSION", "NPM_CONFIG_REGISTRY", "npm_config_registry"];
        if is_known.contains(&&*name) || name.starts_with("CODEX_") && name != "CODEX_HOME" {
            command.env_remove(&*name);
        }
    }
    // From the documentation of the script of Codex.
    command.env("CODEX_NON_INTERACTIVE", "1");
    leave_image(command);
}

/// An AppImage sets variables for its own libraries, and other programs would load those.
pub fn leave_image(command: &mut Command) {
    let Some(image) = env::var_os("APPDIR").filter(|it| !it.is_empty()) else {
        return;
    };
    let image = image.to_string_lossy();
    for (name, value) in env::vars_os() {
        if name != "PATH" && value.to_string_lossy().contains(&*image) {
            command.env_remove(name);
        }
    }
}

/// Where Windows has its own programs. Not from the search path, where somebody could put
/// another one with the same name.
pub fn system_folder() -> PathBuf {
    let windows = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join("System32")
}

/// Waits until it is done, and returns the last lines that it has said.
fn run(
    mut command: Command,
    cancelled: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<VecDeque<String>, Failure> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(Problem::Cancelled.into());
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    stand_alone(&mut command);
    let mut child = command.spawn().map_err(|error| Failure {
        problem: Problem::InstallerFailed,
        detail: Some(error.to_string()),
    })?;
    *RUNNING.lock().unwrap() = Some(child.id());
    let result = follow(&mut child, cancelled, report);
    *RUNNING.lock().unwrap() = None;
    result
}

fn follow(
    child: &mut Child,
    cancelled: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<VecDeque<String>, Failure> {
    let (sender, said) = mpsc::channel();
    let stdout = child
        .stdout
        .take()
        .map(|it| Box::new(it) as Box<dyn Read + Send>);
    let stderr = child
        .stderr
        .take()
        .map(|it| Box::new(it) as Box<dyn Read + Send>);
    for stream in [stdout, stderr].into_iter().flatten() {
        let sender = sender.clone();
        thread::spawn(move || listen(stream, &sender));
    }
    drop(sender);

    let mut last = VecDeque::new();
    let mut hear = |said: Said| {
        if let Said::Line(line) = &said {
            last.push_back(line.clone());
            if last.len() > LAST_LINES {
                last.pop_front();
            }
        }
        report(match said {
            Said::Line(line) => Progress::Say { line },
            Said::Percent(percent) => Progress::Part { percent },
        });
    };
    let start = Instant::now();
    let status = loop {
        match said.recv_timeout(PULSE) {
            Ok(said) => hear(said),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(PULSE),
        }
        if let Some(status) = child.try_wait().map_err(Problem::from)? {
            break status;
        }
        let is_late = start.elapsed() > PATIENCE;
        if is_late || cancelled.load(Ordering::Relaxed) {
            end(child);
            let problem = if is_late {
                Problem::TookTooLong
            } else {
                Problem::Cancelled
            };
            return Err(problem.into());
        }
    };
    while let Ok(said) = said.recv_timeout(REST) {
        hear(said);
    }
    if status.success() {
        return Ok(last);
    }
    let detail = join(&last);
    Err(Failure {
        problem: explain(status.code(), detail.as_deref().unwrap_or_default()),
        detail,
    })
}

fn join(lines: &VecDeque<String>) -> Option<String> {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[derive(Debug, PartialEq, Eq)]
enum Said {
    Line(String),
    /// How much is downloaded.
    Percent(u8),
}

/// Reads until the end. A bar that is drawn again and again ends its lines with `\r`.
fn listen(mut stream: impl Read, sender: &mpsc::Sender<Said>) {
    let mut line = Vec::new();
    let mut before = None;
    let mut part = [0; 4096];
    let mut tell = |line: &mut Vec<u8>| {
        let said = read_line(&String::from_utf8_lossy(line));
        line.clear();
        if said.is_some() && said != before {
            before = said;
            // Fails when nobody listens any more.
            let _ = sender.send(match before.as_ref().expect("it was just set") {
                Said::Line(line) => Said::Line(line.clone()),
                Said::Percent(percent) => Said::Percent(*percent),
            });
        }
    };
    while let Ok(length @ 1..) = stream.read(&mut part) {
        for &byte in &part[..length] {
            match byte {
                b'\n' | b'\r' => tell(&mut line),
                // Nobody reads more of it.
                _ if line.len() < 4 * LONGEST_LINE => line.push(byte),
                _ => {}
            }
        }
    }
    tell(&mut line);
}

/// Without colors and what only looks nice in a terminal.
fn read_line(line: &str) -> Option<Said> {
    static CODES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\x1b(\[[0-?]*[ -/]*[@-~]|\][^\x07]*\x07|.)").unwrap());
    static BAR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[#=\-O\s]*(\d{1,3})(?:\.\d+)?%$").unwrap());
    let line = CODES.replace_all(line, "");
    let line: String = line.chars().filter(|char| !char.is_control()).collect();
    let line = line.trim();
    if let Some(bar) = BAR.captures(line) {
        let percent: u8 = bar[1].parse().ok()?;
        return Some(Said::Percent(percent.min(100)));
    }
    line.chars()
        .any(char::is_alphanumeric)
        .then(|| Said::Line(line.chars().take(LONGEST_LINE).collect()))
}

/// The scripts pass on the exit code of curl, or say it in their own words.
fn explain(code: Option<i32>, said: &str) -> Problem {
    let said = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if has(&["no space left", "not enough space", "permission denied"]) {
        return Problem::CannotWrite;
    }
    // The address, the connection, the time, the encryption, or the answer.
    let is_curl = matches!(code, Some(5 | 6 | 7 | 22 | 28 | 35 | 52 | 55 | 56 | 60));
    let words = [
        "could not resolve",
        "could not be resolved",
        "could not connect",
        "unable to connect",
        "failed to connect",
        "failed to download",
        "failed to fetch",
        "failed to get",
        "download failed",
    ];
    if is_curl || has(&words) {
        Problem::NoConnection
    } else {
        Problem::InstallerFailed
    }
}

/// In a group of its own, so that everything it starts can end with it. Without a terminal
/// it also cannot ask for a password there.
fn stand_alone(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: This is one call to the system, which is allowed between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    // `Found::command` has already seen to it that there is no window on Windows.
    #[cfg(not(unix))]
    let _ = command;
}

/// Ends the installer and everything that it has started.
fn end(child: &mut Child) {
    let id = child.id();
    end_group(id, false);
    let start = Instant::now();
    while start.elapsed() < GRACE && matches!(child.try_wait(), Ok(None)) {
        thread::sleep(Duration::from_millis(20));
    }
    // Also what has not listened.
    end_group(id, true);
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
fn end_group(id: u32, is_urgent: bool) {
    let signal = if is_urgent {
        libc::SIGKILL
    } else {
        libc::SIGTERM
    };
    if let Ok(id) = i32::try_from(id) {
        // SAFETY: This only sends a signal, to the group that `stand_alone` has made.
        unsafe { libc::kill(-id, signal) };
    }
}

#[cfg(windows)]
fn end_group(id: u32, is_urgent: bool) {
    // It has no way to ask politely, and once is enough.
    if !is_urgent {
        let taskkill = Found {
            program: system_folder().join("taskkill.exe"),
            path: env::var_os("PATH").unwrap_or_default(),
        };
        let mut command = taskkill.command(&env::temp_dir());
        command.args(["/PID", &id.to_string(), "/T", "/F"]);
        let _ = program::output(command, GRACE);
    }
}

/// Before the app exits.
pub fn stop() {
    if let Some(id) = RUNNING.lock().unwrap().take() {
        end_group(id, false);
        #[cfg(unix)]
        {
            thread::sleep(PULSE);
            end_group(id, true);
        }
    }
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
