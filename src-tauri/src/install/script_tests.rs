use super::*;

#[test]
fn reads_what_installers_say() {
    let line = |text| read_line(text);
    let said = |text: &str| Some(Said::Line(text.to_owned()));
    assert_eq!(
        line("\x1b[0;2mInstalling \x1b[0mopencode"),
        said("Installing opencode")
    );
    assert_eq!(
        line("\u{280b} Downloading release package..."),
        said("\u{280b} Downloading release package...")
    );
    assert_eq!(line("######        25.7%"), Some(Said::Percent(25)));
    assert_eq!(line("#### 100.0%"), Some(Said::Percent(100)));
    for nothing in [
        "",
        "   ",
        "\x1b[?25l",
        "\u{2588}\u{2580}\u{2580}\u{2588} ▄",
        "####",
    ] {
        assert_eq!(line(nothing), None, "{nothing:?}");
    }
    assert_eq!(line(&"a".repeat(5000)), said(&"a".repeat(LONGEST_LINE)));

    let (sender, said) = mpsc::channel();
    let text: &[u8] = b"one\r\n\r## 10.1%\r## 10.9%\r### 20.0%\ntwo";
    listen(text, &sender);
    drop(sender);
    let line = |text: &str| Said::Line(text.to_owned());
    let all: Vec<Said> = said.iter().collect();
    assert_eq!(
        all,
        [
            line("one"),
            Said::Percent(10),
            Said::Percent(20),
            line("two")
        ]
    );
}

#[test]
fn explains_what_has_gone_wrong() {
    for (code, said, problem) in [
        (
            6,
            "curl: (6) Could not resolve host: claude.ai",
            Problem::NoConnection,
        ),
        (22, "", Problem::NoConnection),
        (
            1,
            "Fatal: Could not connect to the release server",
            Problem::NoConnection,
        ),
        // PowerShell.
        (
            1,
            "irm : The remote name could not be resolved: 'claude.ai'",
            Problem::NoConnection,
        ),
        (
            1,
            "Failed to get latest version: Unable to connect",
            Problem::NoConnection,
        ),
        (
            23,
            "tar: write error: No space left on device",
            Problem::CannotWrite,
        ),
        (
            1,
            "Write Error: Permission denied when attempting to write",
            Problem::CannotWrite,
        ),
        (1, "Checksum verification failed", Problem::InstallerFailed),
    ] {
        assert_eq!(explain(Some(code), said), problem, "{said}");
    }
    assert_eq!(explain(None, ""), Problem::InstallerFailed);
}

/// With stand-ins for the publishers. Bash is the same on Linux and macOS.
#[cfg(unix)]
mod with_stand_ins {
    use std::{fs, os::unix::fs::PermissionsExt};

    use super::*;
    use crate::{
        install::recipe::{self, Machine},
        panel::folder::tests::TempDir,
    };

    const INSIDE: &str = "NOBEBOT_TEST_INSIDE";

    fn write(file: &Path, content: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs a script as the shell of a recipe would.
    fn shell(script: &str) -> Command {
        let mut command = Command::new("bash");
        command.args(["-o", "pipefail", "-c", script]);
        command
    }

    fn go(command: Command) -> (Result<VecDeque<String>, Failure>, Vec<Progress>) {
        let seen = Mutex::new(Vec::new());
        let report = |progress| seen.lock().unwrap().push(progress);
        let result = run(command, &AtomicBool::new(false), &report);
        (result, seen.into_inner().unwrap())
    }

    /// Only one at a time, because the app also has only one.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn shows_how_far_it_is_and_why_it_ends() {
        let _one = ONE.lock().unwrap_or_else(|error| error.into_inner());
        let (result, seen) = go(shell(
            "echo Starting; printf '## 40.0%%\\r' >&2; sleep 0.3; echo Done",
        ));
        assert_eq!(result.unwrap().back().map(String::as_str), Some("Done"));
        let say = |line: &str| Progress::Say {
            line: line.to_owned(),
        };
        assert!(seen.contains(&say("Starting")) && seen.contains(&Progress::Part { percent: 40 }));
        assert_eq!(seen.last(), Some(&say("Done")));

        let failed = |script: &str| go(shell(script)).0.unwrap_err();
        // The download fails, and the shell after it has nothing to do.
        assert_eq!(failed("(exit 6) | bash").problem, Problem::NoConnection);
        let failure = failed("for i in 1 2 3 4 5 6 7 8; do echo line $i; done; exit 3");
        assert_eq!(failure.problem, Problem::InstallerFailed);
        assert_eq!(
            failure.detail.unwrap(),
            "line 3\nline 4\nline 5\nline 6\nline 7\nline 8"
        );
    }

    #[test]
    fn an_installer_cannot_ask_for_anything() {
        let _one = ONE.lock().unwrap_or_else(|error| error.into_inner());
        // Neither from what it reads nor from a terminal, so no password either.
        let (result, _) = go(shell(
            "read -r a; (: </dev/tty) 2>/dev/null && echo terminal; echo \"got [$a]\"",
        ));
        assert_eq!(result.unwrap(), ["got []"]);
    }

    #[test]
    fn cancelling_ends_everything_that_it_has_started() {
        let _one = ONE.lock().unwrap_or_else(|error| error.into_inner());
        let temp = TempDir::new();
        let (started, ended) = (temp.0.join("started"), temp.0.join("ended"));
        let (one, two) = (started.display(), ended.display());
        // The one inside does not listen.
        let command = shell(&format!(
            "bash -c 'trap \"\" TERM; echo $$ >{one}; sleep 5; touch {two}' & wait"
        ));
        let cancelled = AtomicBool::new(false);
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                while !fs::read_to_string(&started).is_ok_and(|it| it.ends_with('\n')) {
                    thread::sleep(Duration::from_millis(10));
                }
                cancelled.store(true, Ordering::Relaxed);
            });
            let failure = run(command, &cancelled, &|_| {}).unwrap_err();
            assert_eq!(failure, Problem::Cancelled.into());
        });
        assert!(start.elapsed() < Duration::from_secs(4));
        let id: i32 = fs::read_to_string(&started)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        thread::sleep(Duration::from_millis(100));
        // SAFETY: Without a signal, this only asks whether it is there.
        let is_there = unsafe { libc::kill(id, 0) } == 0;
        let state = fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
        assert!(!is_there || state.contains(") Z "), "it goes on: {state}");
        assert!(!ended.exists() && RUNNING.lock().unwrap().is_none());
    }

    /// What the stand-in for a program says and does.
    fn program(version: &str) -> String {
        format!("#!/bin/sh\necho '{version}'\n")
    }

    /// Runs `inside` again as a process of its own, because the home folder is the same for
    /// a whole process.
    fn in_a_home(scene: &str, curl: Option<&str>) -> TempDir {
        let temp = TempDir::new();
        let (home, bin) = (temp.0.join("home"), temp.0.join("bin"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&bin).unwrap();
        // Only what a script needs, so none of the real programs is there.
        for name in [
            "bash", "sh", "cat", "mkdir", "chmod", "sleep", "rm", "env", "sed",
        ] {
            let real = program::search(&[name], &env::var_os("PATH").unwrap(), None).unwrap();
            std::os::unix::fs::symlink(real, bin.join(name)).unwrap();
        }
        if let Some(curl) = curl {
            write(
                &bin.join("curl"),
                &format!("#!/bin/sh\necho \"$@\" >>\"$HOME/asked\"\n{curl}\n"),
            );
        }
        let name = "install::script::tests::with_stand_ins::inside";
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", name, "--ignored", "--nocapture"])
            .env_clear()
            .env("HOME", &home)
            .env("PATH", &bin)
            .env("VERSION", "0.0.1")
            .env("CODEX_INSTALL_DIR", "/nowhere")
            .env(INSIDE, scene)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{scene}: {text}{errors}"
        );
        temp
    }

    #[test]
    #[ignore = "`in_a_home` runs it"]
    fn inside() {
        let scene = env::var(INSIDE).expect("only `in_a_home` runs it");
        let install = |engine| {
            let machine = Machine::current().unwrap();
            let recipe = recipe::recipe(engine, System::CURRENT, machine).unwrap();
            super::install(engine, recipe, &AtomicBool::new(false), &|_| {})
        };
        match scene.as_str() {
            "works" => {
                for engine in Engine::ALL {
                    assert!(found::look(engine).installed.is_none(), "{engine:?}");
                    install(engine).unwrap();
                    // Its folder is not on the search path, and nothing was started again.
                    let target = engine.program().official().unwrap();
                    assert!(!crate::install::work::is_on_path(&target));
                    assert!(found::look(engine).installed.unwrap().has_version());
                    assert_eq!(engine.program().find().unwrap().program, target);
                }
            }
            "half" => {
                let failure = install(Engine::Antigravity).unwrap_err();
                assert_eq!(failure.problem, Problem::CannotWrite);
                let target = Engine::Antigravity.program().official().unwrap();
                assert!(!target.exists(), "the next installer would not do anything");
            }
            "nothing" => {
                let failure = install(Engine::Claude).unwrap_err();
                assert_eq!(failure.problem, Problem::DoesNotWork);
                assert_eq!(failure.detail.as_deref(), Some("Installation complete!"));
            }
            "offline" => {
                let failure = install(Engine::Codex).unwrap_err();
                assert_eq!(failure.problem, Problem::NoConnection);
            }
            "without curl" => {
                let failure = install(Engine::OpenCode).unwrap_err();
                assert_eq!(failure.problem, Problem::MissingTool);
                assert_eq!(failure.detail.as_deref(), Some("curl"));
            }
            other => panic!("there is no scene {other}"),
        }
    }

    #[test]
    fn installs_every_program_and_finds_it_at_once() {
        // Every publisher sends a script that puts a program where the real one does.
        let put = |folder: &str, name: &str, version: &str| {
            let program = program(version);
            format!(
                "mkdir -p \"$HOME/{folder}\"\ncat >\"$HOME/{folder}/{name}\" <<'END'\n{program}END\nchmod +x \"$HOME/{folder}/{name}\"\nenv | sed -n 's/^\\(VERSION\\|CODEX_.*\\)=/&/p' >>\"$HOME/variables\"\n"
            )
        };
        let curl = format!(
            "case \"$2\" in\n\
             https://claude.ai/install.sh) cat <<'SCRIPT'\n{}SCRIPT\n;;\n\
             https://chatgpt.com/codex/install.sh) cat <<'SCRIPT'\n{}SCRIPT\n;;\n\
             https://antigravity.google/cli/install.sh) cat <<'SCRIPT'\n{}SCRIPT\n;;\n\
             https://opencode.ai/v2/install) cat <<'SCRIPT'\n{}SCRIPT\n;;\n\
             *) exit 22;;\nesac",
            put(".local/bin", "claude", "2.1.400 (Claude Code)"),
            put(".local/bin", "codex", "codex-cli 0.181.0"),
            put(".local/bin", "agy", "1.5.0"),
            put(".opencode/bin", "opencode", "opencode v2.7.0"),
        );
        let temp = in_a_home("works", Some(&curl));
        let read = |name: &str| fs::read_to_string(temp.0.join("home").join(name)).unwrap();
        assert_eq!(read("asked").lines().count(), 4);
        // What would have led them somewhere else is gone.
        let variables = read("variables");
        assert!(
            variables.lines().all(|it| it == "CODEX_NON_INTERACTIVE=1"),
            "{variables}"
        );
    }

    #[test]
    fn the_user_can_try_again_after_a_problem() {
        let half = "echo 'mkdir -p ~/.local/bin; echo x >~/.local/bin/agy; chmod +x ~/.local/bin/agy; echo No space left on device >&2; exit 1'";
        in_a_home("half", Some(half));
        in_a_home("nothing", Some("echo 'echo Installation complete!'"));
        in_a_home(
            "offline",
            Some("echo 'curl: (6) Could not resolve host' >&2; exit 6"),
        );
        in_a_home("without curl", None);
    }

    /// Downloads more than a gigabyte. Never in the home folder of somebody:
    /// `HOME=$(mktemp -d) PATH=/usr/bin:/bin cargo test real_scripts -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the network and an empty home folder"]
    fn real_scripts() {
        for engine in Engine::ALL {
            let target = engine.program().official().unwrap();
            assert!(
                found::look(engine).installed.is_none(),
                "{engine:?} is there already"
            );
            let machine = Machine::current().unwrap();
            let recipe = recipe::recipe(engine, System::CURRENT, machine).unwrap();
            let start = Instant::now();
            let report = |progress| println!("{engine:?}: {progress:?}");
            super::install(engine, recipe, &AtomicBool::new(false), &report).unwrap();
            let look = found::look(engine);
            assert_eq!(engine.program().find().unwrap().program, target);
            println!("{look:?} after {:?}", start.elapsed());
        }
    }
}

/// Runs on Windows only, with the shell that is always there.
#[cfg(windows)]
#[test]
fn powershell_says_how_it_has_ended() {
    let run = |script: &'static str| {
        let recipe = Recipe {
            command: script,
            sources: &["example.com"],
            docs: "https://example.com",
        };
        let command = command(recipe, System::Windows).unwrap();
        super::run(command, &AtomicBool::new(false), &|_| {})
    };
    assert_eq!(run("'echo hello' | iex").unwrap(), ["hello"]);
    assert_eq!(
        run("'exit 3' | iex").unwrap_err().problem,
        Problem::InstallerFailed
    );
    let nobody = run("irm http://127.0.0.1:1/install.ps1 | iex").unwrap_err();
    assert_eq!(nobody.problem, Problem::NoConnection);
}
