use super::*;
use crate::{
    agent::engine::Engine,
    install::recipe::{System, sign_in},
};

fn found(program: &str, path: &str) -> Found {
    Found {
        program: program.into(),
        path: path.into(),
    }
}

fn task(program: &Found, engine: Engine) -> Task<'_> {
    Task {
        program,
        arguments: sign_in(engine),
        language: Language::English,
    }
}

#[test]
fn the_command_stays_as_it_is() {
    let program = found("/home/a b/it's/codex", "/x y:/bin");
    let script = String::from_utf8(task(&program, Engine::Codex).script()).unwrap();
    assert!(script.contains("\nPATH='/x y:/bin'\n"));
    assert!(script.contains("\n'/home/a b/it'\\''s/codex' 'login'\n"));
    let script = |engine| {
        let program = found("/bin/x", "/bin");
        String::from_utf8(task(&program, engine).script()).unwrap()
    };
    // These ask how to sign in. Nothing decides that for the user.
    assert!(script(Engine::Claude).contains("\n'/bin/x'\n"));
    assert!(script(Engine::Antigravity).contains("\n'/bin/x'\n"));
    assert!(script(Engine::OpenCode).contains("\n'/bin/x' 'auth' 'login'\n"));
}

#[test]
fn nothing_of_what_happens_in_the_terminal_is_kept() {
    for engine in Engine::ALL {
        let program = found("/bin/x", "/bin");
        let task = task(&program, engine);
        let script = String::from_utf8(task.script()).unwrap();
        for text in [script.as_str(), &task.console()] {
            for word in ["tee", "script ", ">>", "| "] {
                assert!(!text.contains(word), "{engine:?}: {text}");
            }
        }
        assert!(!script.contains('>') && !script.contains('|'));
    }
}

#[test]
fn windows_gets_a_console_that_waits() {
    let program = found(r"C:\Users\a & b\100%\codex.cmd", "");
    let console = task(&program, Engine::Codex).console();
    assert_eq!(
        console,
        "/d /s /c \"\"%NOBEBOT_PROGRAM%\" login & echo. & echo You can close this window and go back to NobeBot. & pause >nul\""
    );
    for language in [Language::Polish, Language::English] {
        let task = Task {
            language,
            ..task(&program, Engine::Claude)
        };
        assert!(
            !task
                .farewell()
                .contains(['&', '|', '<', '>', '(', ')', '%', '^', '"', '\''])
        );
    }
}

#[test]
fn macos_opens_the_terminal_that_the_user_has_chosen() {
    let script = Path::new("/data/sign-in/1.command");
    assert_eq!(
        terminals(System::MacOs, OsStr::new(""), script),
        [("/usr/bin/open".into(), vec![script.into()])]
    );
}

#[cfg(unix)]
mod with_stand_ins {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn write(file: &Path, content: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn names(terminals: &[(PathBuf, Vec<OsString>)]) -> Vec<&str> {
        let names = terminals.iter();
        names
            .map(|(it, _)| it.file_name().unwrap().to_str().unwrap())
            .collect()
    }

    #[test]
    fn linux_takes_the_terminal_of_the_system_first() {
        let temp = TempDir::new();
        let script = Path::new("/data/sign-in/1.command");
        for name in ["xterm", "konsole", "x-terminal-emulator", "gnome-terminal"] {
            write(&temp.0.join(name), "");
        }
        let all = terminals(System::Linux, temp.0.as_os_str(), script);
        assert_eq!(
            names(&all),
            ["x-terminal-emulator", "gnome-terminal", "konsole", "xterm"]
        );
        assert_eq!(all[1].1, ["--", "/bin/sh", "/data/sign-in/1.command"]);
        assert_eq!(all[2].1, ["-e", "/bin/sh", "/data/sign-in/1.command"]);
        assert!(terminals(System::Linux, OsStr::new("/nowhere"), script).is_empty());
    }

    /// The way of Linux, also on macOS, where tests must not open a window.
    fn open(task: &Task, data: &Path) -> bool {
        task.open_script(System::Linux, data).is_ok()
    }

    #[test]
    fn runs_the_program_in_the_first_terminal_that_works() {
        let temp = TempDir::new();
        let (bin, data) = (temp.0.join("a bin"), temp.0.join("some data"));
        // The first one has no screen, and the second one leaves its work to somebody else.
        write(&bin.join("x-terminal-emulator"), "#!/bin/sh\nexit 1\n");
        write(
            &bin.join("gnome-terminal"),
            "#!/bin/sh\nshift\n\"$@\" >\"$0.out\" 2>&1 </dev/null &\n",
        );
        write(&bin.join("xterm"), "#!/bin/sh\ntouch \"$0.used\"\n");
        write(
            &bin.join("codex"),
            "#!/bin/sh\necho \"signs in with: $*\"\n",
        );
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let program = found(bin.join("codex").to_str().unwrap(), &path);
        assert!(open(&task(&program, Engine::Codex), &data));
        let output = bin.join("gnome-terminal.out");
        let start = Instant::now();
        let read = || fs::read_to_string(&output).unwrap_or_default();
        while !read().contains("go back") && start.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            read(),
            "signs in with: login\n\nYou can close this window and go back to NobeBot.\n"
        );
        assert!(!bin.join("xterm.used").exists(), "one window is enough");
        assert_eq!(fs::read_dir(data.join(FOLDER)).unwrap().count(), 0);
    }

    #[test]
    fn says_when_there_is_no_terminal() {
        let temp = TempDir::new();
        let (bin, data) = (temp.0.join("bin"), temp.0.join("data"));
        write(&bin.join("claude"), "");
        let program = found(bin.join("claude").to_str().unwrap(), bin.to_str().unwrap());
        assert!(!open(&task(&program, Engine::Claude), &data));
        write(&bin.join("xterm"), "#!/bin/sh\nexit 1\n");
        assert!(!open(&task(&program, Engine::Claude), &data));
        assert_eq!(fs::read_dir(data.join(FOLDER)).unwrap().count(), 0);
    }
}
