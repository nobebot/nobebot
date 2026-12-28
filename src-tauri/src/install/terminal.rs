//! Opens the terminal of the system with the command for signing in. The program asks there
//! for everything on its own: this app does not see what the user types or what comes back.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;

use super::{recipe::System, script};
use crate::{
    agent::{
        claude,
        program::{self, Found},
    },
    settings::Language,
};

/// Inside the data folder of the app.
const FOLDER: &str = "sign-in";
/// How long a terminal may take until it runs something.
const PATIENCE: Duration = Duration::from_secs(10);
/// The variable for the program on Windows, because its name is not a part of the command
/// then.
const PROGRAM: &str = "NOBEBOT_PROGRAM";

/// What Linux may have, and what comes before the command there. The first two are what the
/// user or the system has chosen.
const TERMINALS: [(&str, &[&str]); 14] = [
    ("xdg-terminal-exec", &[]),
    ("x-terminal-emulator", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("kgx", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("ghostty", &["-e"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("wezterm", &["start", "--"]),
    ("xterm", &["-e"]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoTerminal {
    /// The program is not there any more.
    NotInstalled,
    /// The user has to open one.
    NoTerminal,
}

/// A command of a program, see `recipe::sign_in`.
pub struct Task<'a> {
    pub program: &'a Found,
    pub arguments: &'static [&'static str],
    pub language: Language,
}

impl Task<'_> {
    /// What there is to read when the command is done. No signs that a shell knows.
    fn farewell(&self) -> &'static str {
        match self.language {
            Language::Polish => "Możesz zamknąć to okno i wrócić do NobeBota.",
            Language::English => "You can close this window and go back to NobeBot.",
        }
    }

    /// Returns as soon as it runs. `data` is the folder of the app.
    pub fn open(&self, data: &Path) -> Result<(), NoTerminal> {
        let opened = match System::CURRENT {
            System::Windows => self.open_console(),
            system => self.open_script(system, data),
        };
        opened.map_err(|error| {
            eprintln!("could not open a terminal: {error}");
            NoTerminal::NoTerminal
        })
    }

    fn open_script(&self, system: System, data: &Path) -> io::Result<()> {
        let script = write_script(&data.join(FOLDER), &self.script())?;
        let path = &self.program.path;
        let has_opened = terminals(system, path, &script)
            .into_iter()
            .any(|(terminal, arguments)| start(&terminal, &arguments, path, &script));
        // It is gone if a terminal has run it.
        let _ = fs::remove_file(&script);
        has_opened
            .then_some(())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "there is none that works here"))
    }

    /// A terminal does not always pass on the variables, and each one splits its command in
    /// another way. So all of it is in a file, which removes itself.
    fn script(&self) -> Vec<u8> {
        let mut script = b"#!/bin/sh\nrm -f -- \"$0\"\ncd\nPATH=".to_vec();
        script.extend(quote(&self.program.path));
        script.extend(b"\nexport PATH\n");
        script.extend(quote(self.program.program.as_os_str()));
        for argument in self.arguments {
            script.push(b' ');
            script.extend(quote(OsStr::new(argument)));
        }
        script.extend(b"\nprintf '\\n%s\\n' ");
        script.extend(quote(OsStr::new(self.farewell())));
        script.extend(b"\nread -r _\n");
        script
    }

    /// What `cmd.exe` gets.
    fn console(&self) -> String {
        let mut command = format!("\"%{PROGRAM}%\"");
        for argument in self.arguments {
            command.push(' ');
            command.push_str(argument);
        }
        let farewell = self.farewell();
        format!("/d /s /c \"{command} & echo. & echo {farewell} & pause >nul\"")
    }

    #[cfg(windows)]
    fn open_console(&self) -> io::Result<()> {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

        let mut command = Command::new(script::system_folder().join("cmd.exe"));
        command
            .raw_arg(self.console())
            .env(PROGRAM, &self.program.program)
            .env("PATH", &self.program.path)
            .current_dir(env::home_dir().unwrap_or_else(env::temp_dir))
            .creation_flags(CREATE_NEW_CONSOLE);
        claude::forget_session(&mut command);
        command.spawn().map(drop)
    }

    #[cfg(not(windows))]
    fn open_console(&self) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, self.console()))
    }
}

/// Everything between these signs is only text for the shell.
fn quote(text: &OsStr) -> Vec<u8> {
    let mut quoted = vec![b'\''];
    for &byte in text.as_encoded_bytes() {
        match byte {
            b'\'' => quoted.extend(br"'\''"),
            _ => quoted.push(byte),
        }
    }
    quoted.push(b'\'');
    quoted
}

/// Only this user may read and run it.
fn write_script(folder: &Path, content: &[u8]) -> io::Result<PathBuf> {
    // One that was never run may still be there.
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    fs::create_dir_all(folder)?;
    let id = getrandom::u64().unwrap_or_default();
    // macOS opens files with this ending in the terminal that the user has chosen.
    let script = folder.join(format!("{id:016x}.command"));
    fs::write(&script, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    }
    Ok(script)
}

/// All that are there, the best one first.
fn terminals(system: System, path: &OsStr, script: &Path) -> Vec<(PathBuf, Vec<OsString>)> {
    if system == System::MacOs {
        return vec![("/usr/bin/open".into(), vec![script.into()])];
    }
    let found = TERMINALS.iter().filter_map(|(name, before)| {
        let terminal = program::search(&[name], path, None)?;
        let before = before.iter().map(OsString::from);
        let command = ["/bin/sh".into(), script.into()];
        Some((terminal, before.chain(command).collect()))
    });
    found.collect()
}

/// Whether the terminal has run the script. Some of them stay, and some only tell another
/// process to open a window.
fn start(terminal: &Path, arguments: &[OsString], path: &OsStr, script: &Path) -> bool {
    let mut command = Command::new(terminal);
    command
        .args(arguments)
        .env("PATH", path)
        .current_dir(env::home_dir().unwrap_or_else(env::temp_dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    claude::forget_session(&mut command);
    script::leave_image(&mut command);
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let start = Instant::now();
    let mut has_failed = false;
    while script.exists() && !has_failed && start.elapsed() < PATIENCE {
        thread::sleep(Duration::from_millis(50));
        has_failed = matches!(child.try_wait(), Ok(Some(status)) if !status.success());
    }
    let has_run = !script.exists();
    // Somebody has to wait for it, or it stays in the list of processes.
    thread::spawn(move || {
        if !has_run {
            let _ = child.kill();
        }
        let _ = child.wait();
    });
    has_run
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
