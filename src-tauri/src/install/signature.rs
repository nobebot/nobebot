//! What Windows and macOS say about the signature of a program. Linux has nothing
//! like that. It comes on top of the checksum.

use std::path::Path;

use super::work::Problem;
use crate::agent::engine::Engine;

/// Who has to have signed it. `None` if nobody has promised that.
pub fn publisher(engine: Engine) -> Option<&'static str> {
    match engine {
        _ if cfg!(target_os = "linux") => None,
        Engine::Claude if cfg!(windows) => Some("Anthropic, PBC"),
        Engine::Claude => Some("Anthropic PBC"),
        Engine::Antigravity => Some("Google LLC"),
        // The app does not install Codex.
        Engine::OpenCode | Engine::Codex => None,
    }
}

pub fn check(engine: Engine, program: &Path) -> Result<(), Problem> {
    match publisher(engine) {
        Some(name) if !is_signed(program, name) => Err(Problem::WrongSignature),
        _ => Ok(()),
    }
}

#[cfg(target_os = "linux")]
fn is_signed(_: &Path, _: &str) -> bool {
    true
}

/// Reading a big program takes a while.
#[cfg(not(target_os = "linux"))]
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(120);

#[cfg(windows)]
fn is_signed(program: &Path, publisher: &str) -> bool {
    use std::{env, os::windows::process::CommandExt, path::PathBuf, process::Command};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Prints nothing if the signature is not valid.
    const SCRIPT: &str = "$s = Get-AuthenticodeSignature -LiteralPath $env:NOBEBOT_PROGRAM; \
        if ($s.Status -eq 'Valid') { \
        $s.SignerCertificate.GetNameInfo('SimpleName', $false) }";
    let system = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let mut command = Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("NOBEBOT_PROGRAM", program)
        // A newer PowerShell leaves its own modules there, which do not fit.
        .env_remove("PSModulePath")
        .creation_flags(CREATE_NO_WINDOW);
    let output = crate::agent::program::output(command, PATIENCE);
    output.is_some_and(|(_, text)| String::from_utf8_lossy(&text).trim() == publisher)
}

#[cfg(target_os = "macos")]
fn is_signed(program: &Path, publisher: &str) -> bool {
    let mut command = std::process::Command::new("/usr/bin/codesign");
    let rule = format!("=anchor apple generic and certificate leaf[subject.O] = \"{publisher}\"");
    command
        .args(["--verify", "--strict", "-R", &rule])
        .arg(program);
    crate::agent::program::output(command, PATIENCE).is_some_and(|(is_valid, _)| is_valid)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn asks_windows_who_has_signed_it() {
        let system = std::env::var_os("SystemRoot").unwrap();
        let program = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        assert!(is_signed(&program, "Microsoft Windows"));
        assert!(!is_signed(&program, "Google LLC"));
        // Nobody has signed the tests.
        let own = std::env::current_exe().unwrap();
        assert!(!is_signed(&own, "Microsoft Windows"));
    }
}
