//! Finding and running the programs of the agents.

use std::{
    env,
    ffi::{OsStr, OsString},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// How long a program may take to answer a question about its data.
const TIMEOUT: Duration = Duration::from_secs(20);

pub struct Program {
    pub names: &'static [&'static str],
    /// Where its official installer puts it.
    pub installer: Place,
}

/// A folder of the user.
pub enum Place {
    Home(&'static [&'static str]),
    /// Where Windows keeps programs of single users. Nowhere else.
    #[cfg_attr(not(windows), allow(dead_code))]
    LocalData(&'static [&'static str]),
}

impl Place {
    fn path(&self) -> Option<PathBuf> {
        let (base, inside) = match self {
            Self::Home(inside) => (env::home_dir(), inside),
            Self::LocalData(inside) => (env::var_os("LOCALAPPDATA").map(PathBuf::from), inside),
        };
        Some(base?.join(PathBuf::from_iter(*inside)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiError {
    NotInstalled,
    NotSignedIn,
    Failed,
}

/// Where a program is.
#[derive(Clone, Debug)]
pub struct Found {
    pub program: PathBuf,
    /// The search path that it was found with.
    pub path: OsString,
}

impl Found {
    pub fn command(&self, folder: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.current_dir(folder).env("PATH", &self.path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }
}

impl Program {
    /// `None` if it is not installed. May take a few seconds.
    pub fn command(&self, folder: &Path) -> Option<Command> {
        Some(self.find()?.command(folder))
    }

    /// Where its official installer puts it.
    pub fn official(&self) -> Option<PathBuf> {
        Some(self.installer.path()?.join(self.names[0]))
    }

    /// Runs it and returns what it prints. May take a few seconds.
    pub fn output(&self, folder: &Path, args: &[&str]) -> Result<Vec<u8>, ApiError> {
        let mut command = self.command(folder).ok_or(ApiError::NotInstalled)?;
        command.args(args);
        output(command, TIMEOUT)
            .filter(|(is_success, _)| *is_success)
            .map(|(_, output)| output)
            .ok_or(ApiError::Failed)
    }

    /// May take a few seconds.
    pub fn find(&self) -> Option<Found> {
        let path = env::var_os("PATH").unwrap_or_default();
        if let Some(program) = self.search(&path) {
            return Some(Found { program, path });
        }
        // Apps started from a menu do not see what the user's shell adds to
        // the path, for example Node.js version managers.
        let path = shell_path()?;
        self.search(&path).map(|program| Found { program, path })
    }

    fn search(&self, path: &OsStr) -> Option<PathBuf> {
        search(self.names, path, self.installer.path())
    }
}

/// Finds a program of the user by its name. May take a few seconds.
pub fn find(name: &str) -> Option<Found> {
    let names = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_owned()]
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let find = |path: OsString| {
        let program = search(&names, &path, None)?;
        Some(Found { program, path })
    };
    find(env::var_os("PATH").unwrap_or_default()).or_else(|| find(shell_path()?))
}

/// Looks for a program in the search path, and then in one more folder.
pub fn search(names: &[&str], path: &OsStr, last: Option<PathBuf>) -> Option<PathBuf> {
    env::split_paths(path)
        .chain(last)
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|program| is_executable(program))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The search path of the user's login shell.
#[cfg(unix)]
fn shell_path() -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt;

    // Startup files may print anything, so mark the line we want.
    const MARK: &[u8] = b"nobebot-path:";
    let mut shell = Command::new(env::var_os("SHELL")?);
    shell.args(["-ilc", "env | sed -n 's/^PATH=/nobebot-path:/p'"]);
    output(shell, Duration::from_secs(5))?
        .1
        .split(|&byte| byte == b'\n')
        .find_map(|line| line.strip_prefix(MARK))
        .map(|path| OsString::from_vec(path.to_vec()))
}

#[cfg(not(unix))]
fn shell_path() -> Option<OsString> {
    None
}

/// Runs a command and returns whether it succeeded, and what it printed.
pub fn output(command: Command, timeout: Duration) -> Option<(bool, Vec<u8>)> {
    let (status, output) = answer(command, timeout)?;
    Some((status.success(), output))
}

/// The same with its exit code, for programs that say something with it.
pub fn answer(mut command: Command, timeout: Duration) -> Option<(ExitStatus, Vec<u8>)> {
    let mut process = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = process.stdout.take()?;
    let (sender, output) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout.read_to_end(&mut output);
        let _ = sender.send(output);
    });
    let output = output.recv_timeout(timeout);
    if output.is_err() {
        let _ = process.kill();
    }
    let status = process.wait().ok()?;
    Some((status, output.ok()?))
}
