//! The tests of a project: which there are, and how they went. The app only looks for
//! them. Whether they may run is a question for the user, or for the mode that they
//! have chosen, see `Chat::may_test`.

use std::{
    fs,
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    agent::program,
    panel::{chat::reveal, secrets::redact},
};

/// Something is probably stuck.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
const PAUSE: Duration = Duration::from_millis(100);
/// How much of the output the user gets to see. The end says how it went.
const MAX_OUTPUT: usize = 8_000;

/// The commands for the tests of the project in this folder.
pub fn find(folder: &Path) -> Vec<String> {
    let has = |name: &str| folder.join(name).is_file();
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    let mut commands = Vec::new();
    if has_script(&read("package.json")) {
        let manager = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else if has("bun.lock") || has("bun.lockb") {
            // `bun test` would be something else.
            "bun run"
        } else {
            "npm"
        };
        commands.push(format!("{manager} test"));
    }
    if has("Cargo.toml") {
        commands.push("cargo test".into());
    }
    if has("go.mod") {
        commands.push("go test ./...".into());
    }
    let is_pytest = has("pytest.ini")
        || has("conftest.py")
        || read("pyproject.toml").contains("pytest")
        || ["setup.cfg", "tox.ini"]
            .iter()
            .any(|name| read(name).contains("pytest"))
        || has_python_tests(folder);
    if is_pytest {
        commands.push("pytest".into());
    }
    if has("pom.xml") {
        commands.push("mvn test".into());
    }
    if has_dotnet(folder) {
        commands.push("dotnet test".into());
    }
    // Usually only another name for the others.
    if commands.is_empty()
        && ["Makefile", "makefile"]
            .iter()
            .any(|name| has_target(&read(name)))
    {
        commands.push("make test".into());
    }
    commands
}

/// `npm init` writes a script that only fails.
fn has_script(package: &str) -> bool {
    let package: Value = serde_json::from_str(package).unwrap_or_default();
    let script = package["scripts"]["test"].as_str().unwrap_or_default();
    !script.trim().is_empty() && !script.contains("no test specified")
}

fn has_python_tests(folder: &Path) -> bool {
    [folder.to_owned(), folder.join("tests")]
        .iter()
        .any(|folder| {
            names(folder).any(|name| {
                name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py"))
            })
        })
}

fn has_dotnet(folder: &Path) -> bool {
    names(folder).any(|name| name.ends_with(".sln") || name.ends_with(".csproj"))
}

fn names(folder: &Path) -> impl Iterator<Item = String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name().to_string_lossy().into_owned())
}

fn has_target(makefile: &str) -> bool {
    makefile
        .lines()
        .any(|line| line.starts_with("test:") && !line.starts_with("test:="))
}

/// How the tests went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    Failed,
    /// The program for the tests is not there.
    NotInstalled,
    TooSlow,
    Cancelled,
}

#[derive(Debug)]
pub struct Outcome {
    pub verdict: Verdict,
    /// The end of what they have printed.
    pub output: String,
}

/// Runs the commands one after the other, until one of them fails. The user can switch
/// `is_cancelled` on.
pub fn run(folder: &Path, commands: &[String], is_cancelled: &AtomicBool) -> Outcome {
    let end = Instant::now() + PATIENCE;
    let mut output = String::new();
    let mut verdict = Verdict::Passed;
    for command in commands {
        output.push_str(&format!("$ {command}\n"));
        let (how, printed) = run_one(folder, command, is_cancelled, end);
        output.push_str(&printed);
        verdict = how;
        if verdict != Verdict::Passed {
            break;
        }
    }
    let output = tail(&redact(&reveal(&without_colors(&output))));
    Outcome { verdict, output }
}

fn run_one(
    folder: &Path,
    command: &str,
    is_cancelled: &AtomicBool,
    end: Instant,
) -> (Verdict, String) {
    let mut words = command.split(' ');
    let name = words.next().unwrap_or_default();
    let Some(found) = program::find(name) else {
        return (Verdict::NotInstalled, String::new());
    };
    let mut command = found.command(folder);
    command
        .args(words)
        // Otherwise some of them wait for changes and never end.
        .env("CI", "true")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut process = match command.spawn() {
        Ok(process) => process,
        Err(error) => return (Verdict::Failed, error.to_string()),
    };
    let printed = Arc::new(Mutex::new(Vec::new()));
    let readers = [
        process.stdout.take().map(|pipe| collect(pipe, &printed)),
        process.stderr.take().map(|pipe| collect(pipe, &printed)),
    ];
    let verdict = loop {
        match process.try_wait() {
            Ok(Some(status)) if status.success() => break Verdict::Passed,
            Ok(Some(_)) | Err(_) => break Verdict::Failed,
            Ok(None) if is_cancelled.load(Ordering::Relaxed) => break Verdict::Cancelled,
            Ok(None) if Instant::now() > end => break Verdict::TooSlow,
            Ok(None) => thread::sleep(PAUSE),
        }
    };
    // Also what it has left behind, which would keep the pipes open.
    kill(&mut process);
    for reader in readers.into_iter().flatten() {
        let _ = reader.join();
    }
    let printed = String::from_utf8_lossy(&printed.lock().unwrap()).into_owned();
    (verdict, printed)
}

/// Keeps the last part of what comes out.
fn collect(
    mut pipe: impl Read + Send + 'static,
    printed: &Arc<Mutex<Vec<u8>>>,
) -> thread::JoinHandle<()> {
    let printed = printed.clone();
    thread::spawn(move || {
        let mut part = [0; 4096];
        while let Ok(size @ 1..) = pipe.read(&mut part) {
            let mut printed = printed.lock().unwrap();
            printed.extend_from_slice(&part[..size]);
            let extra = printed.len().saturating_sub(8 * MAX_OUTPUT);
            printed.drain(..extra);
        }
    })
}

/// Ends the process and everything that it has started.
fn kill(process: &mut Child) {
    let id = process.id();
    let mut command;
    if cfg!(windows) {
        command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &id.to_string()]);
    } else {
        command = Command::new("kill");
        // The whole group.
        command.args(["-KILL", "--", &format!("-{id}")]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // Fails if everybody is gone already.
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = process.kill();
    let _ = process.wait();
}

/// Not everybody listens to `NO_COLOR`.
fn without_colors(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        if char == '\u{1b}' && chars.next_if_eq(&'[').is_some() {
            // Until the letter that says what it is about.
            for char in chars.by_ref() {
                if ('@'..='~').contains(&char) {
                    break;
                }
            }
        } else if char != '\r' {
            result.push(char);
        }
    }
    result
}

fn tail(text: &str) -> String {
    let text = text.trim_end();
    let extra = text.chars().count().saturating_sub(MAX_OUTPUT);
    if extra == 0 {
        return text.to_owned();
    }
    let rest: String = text.chars().skip(extra).collect();
    // Not from the middle of a line.
    let rest = rest.split_once('\n').map_or(&*rest, |(_, rest)| rest);
    format!("…\n{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        let dir = TempDir::new();
        for (name, content) in files {
            let file = dir.0.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        find(&dir.0)
    }

    #[test]
    fn finds_the_tests_of_a_project() {
        let package = r#"{ "scripts": { "test": "vitest run" } }"#;
        assert_eq!(found(&[("package.json", package)]), ["npm test"]);
        assert_eq!(
            found(&[("package.json", package), ("pnpm-lock.yaml", "")]),
            ["pnpm test"]
        );
        assert_eq!(
            found(&[("package.json", package), ("Cargo.toml", "")]),
            ["npm test", "cargo test"]
        );
        assert_eq!(found(&[("tests/test_a.py", "")]), ["pytest"]);
        assert_eq!(found(&[("Makefile", "all:\n\ntest: all\n")]), ["make test"]);
        assert_eq!(
            found(&[("go.mod", ""), ("Makefile", "test:\n")]),
            ["go test ./..."]
        );
    }

    #[test]
    fn says_when_there_are_none() {
        let empty = r#"{ "scripts": { "test": "echo \"Error: no test specified\" && exit 1" } }"#;
        assert!(found(&[("package.json", empty)]).is_empty());
        assert!(found(&[("package.json", "{ broken"), ("Makefile", "build:\n")]).is_empty());
        assert!(found(&[("README.md", "")]).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn runs_until_something_fails() {
        let dir = TempDir::new();
        let run = |commands: &[&str]| {
            let commands: Vec<String> = commands.iter().map(ToString::to_string).collect();
            super::run(&dir.0, &commands, &AtomicBool::new(false))
        };
        let outcome = run(&["echo one", "echo two"]);
        assert_eq!(outcome.verdict, Verdict::Passed);
        assert_eq!(outcome.output, "$ echo one\none\n$ echo two\ntwo");
        let outcome = run(&["false", "echo two"]);
        assert_eq!(outcome.verdict, Verdict::Failed);
        assert_eq!(outcome.output, "$ false");
        assert_eq!(
            run(&["nobebot-no-such-program"]).verdict,
            Verdict::NotInstalled
        );
    }

    #[cfg(unix)]
    #[test]
    fn ends_everything_when_the_user_stops_it() {
        let dir = TempDir::new();
        // The shell waits for a program of its own.
        fs::write(dir.0.join("slow.sh"), "sleep 60\necho done\n").unwrap();
        let is_cancelled = Arc::new(AtomicBool::new(false));
        let stop = is_cancelled.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            stop.store(true, Ordering::Relaxed);
        });
        let begin = Instant::now();
        let outcome = run(&dir.0, &["sh slow.sh".into()], &is_cancelled);
        assert_eq!(outcome.verdict, Verdict::Cancelled);
        assert!(begin.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn shows_the_end_without_colors() {
        assert_eq!(without_colors("\u{1b}[31mred\u{1b}[0m\r\n"), "red\n");
        let long = "line\n".repeat(MAX_OUTPUT);
        let end = tail(&long);
        assert!(end.starts_with("…\nline\n"));
        assert!(end.chars().count() <= MAX_OUTPUT + 2);
    }
}
