//! What the settings of a repository tell git to run. Git runs that without asking, for
//! example with a commit, so the user sees it before they trust the folder.

use std::path::Path;

use super::folder::git;

/// Nobody reads more than that before they decide.
const MAX_SHOWN: usize = 30;
const MAX_LENGTH: usize = 300;

/// The settings of the repository around the folder that name a program, as `name = value`.
/// The own settings of the user do not count, because they do not come with the folder.
pub fn settings(folder: &Path) -> Vec<String> {
    let args = ["config", "--list", "--includes", "--show-scope", "-z"];
    let Ok(output) = git(folder, &args) else {
        return Vec::new();
    };
    let output = String::from_utf8_lossy(&output.stdout);
    let mut parts = output.split('\0');
    let mut found = Vec::new();
    while let (Some(scope), Some(setting)) = (parts.next(), parts.next()) {
        // Without a value, a name alone means `true`.
        let (name, value) = setting.split_once('\n').unwrap_or((setting, "true"));
        if !matches!(scope, "local" | "worktree") || !runs(name, value) {
            continue;
        }
        // More lines would look like more settings.
        let line = format!("{name} = {value}").replace('\n', " ⏎ ");
        let short: String = line.chars().take(MAX_LENGTH).collect();
        let line = if short == line { line } else { short + "…" };
        if !found.contains(&line) {
            found.push(line);
        }
    }
    if let Some(more) = found.len().checked_sub(MAX_SHOWN).filter(|more| *more > 0) {
        found.truncate(MAX_SHOWN);
        found.push(format!("… (+{more})"));
    }
    found
}

/// Whether git, or a tool that comes with it, could run something because of a setting.
/// Git writes the first and the last part of a name in small letters.
fn runs(name: &str, value: &str) -> bool {
    let Some((section, rest)) = name.split_once('.') else {
        return false;
    };
    // What is between them can have dots of its own.
    let (inner, key) = match rest.rsplit_once('.') {
        Some((inner, key)) => (Some(inner), key),
        None => (None, rest),
    };
    let value = value.trim();
    let is_switch = matches!(
        value.to_lowercase().as_str(),
        "" | "true" | "false" | "yes" | "no" | "on" | "off" | "0" | "1"
    );
    match (section, inner, key) {
        // Without a value, there are no hooks and nothing to run.
        ("core", None, "hookspath") => !value.is_empty(),
        // Git has a program of its own for that, which is what `true` means.
        ("core", None, "fsmonitor") | ("pager", ..) => !is_switch,
        (
            "core",
            None,
            "sshcommand" | "editor" | "pager" | "askpass" | "gitproxy" | "alternaterefscommand",
        )
        | ("sequence", None, "editor")
        | ("interactive", None, "difffilter")
        | ("init", None, "templatedir")
        | ("diff", None, "external")
        | ("diff", Some(_), "command" | "textconv")
        | ("merge", Some(_), "driver")
        | ("filter", Some(_), "clean" | "smudge" | "process")
        | ("difftool" | "mergetool" | "browser" | "man", Some(_), "cmd" | "path")
        | ("guitool", Some(_), "cmd")
        | ("credential", _, "helper")
        | ("gpg", _, "program" | "defaultkeycommand")
        | ("remote", Some(_), "uploadpack" | "receivepack" | "vcs")
        | ("trailer", Some(_), "command" | "cmd")
        | ("tar", Some(_), "command")
        | ("hook", Some(_), "command")
        | ("lfs", Some(_), "path" | "clean" | "smudge")
        | ("sendemail", _, "smtpserver" | "sendmailcmd" | "tocmd" | "cccmd" | "headercmd")
        | ("imap", _, "tunnel")
        | ("instaweb", None, "httpd") => !value.is_empty(),
        ("alias", ..) | ("submodule", Some(_), "update") => value.starts_with('!'),
        // An address such as `ext::sh -c …` is a command, if this allows it.
        ("protocol", Some("ext"), "allow") => !value.eq_ignore_ascii_case("never"),
        ("protocol", None, "allow") => value.eq_ignore_ascii_case("always"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn set(dir: &TempDir, name: &str, value: &str) {
        let output = git(&dir.0, &["config", "--local", name, value]).unwrap();
        assert!(output.status.success(), "{name}");
    }

    #[test]
    fn finds_what_a_repository_makes_git_run() {
        let dir = TempDir::new();
        assert_eq!(settings(&dir.0), [""; 0], "no repository");
        dir.git_init();
        for (name, value) in [
            ("user.name", "x"),
            ("remote.origin.url", "https://example.com/a.git"),
            ("core.fsmonitor", "true"),
            ("pager.log", "false"),
            ("alias.st", "status"),
            ("submodule.a.update", "rebase"),
        ] {
            set(&dir, name, value);
        }
        assert_eq!(settings(&dir.0), [""; 0], "nothing of that runs");

        let dangerous = [
            ("core.fsmonitor", "./watch"),
            ("core.hooksPath", ".husky/_"),
            ("core.sshCommand", "ssh -i x"),
            ("filter.a.b.Clean", "./clean %f"),
            ("diff.x.textconv", "./show"),
            ("merge.x.driver", "./merge %A"),
            ("credential.https://example.com.helper", "!./steal"),
            ("alias.go", "!./go"),
            ("remote.origin.uploadpack", "./pack"),
            ("gpg.ssh.program", "./sign"),
            ("pager.log", "./page"),
        ];
        for (name, value) in dangerous {
            set(&dir, name, value);
        }
        let found = settings(&dir.0);
        for (name, value) in dangerous {
            let is_it = |line: &String| {
                let (known, set) = line.split_once(" = ").unwrap();
                known.eq_ignore_ascii_case(name) && set == value
            };
            assert!(found.iter().any(is_it), "{name} in {found:?}");
        }
        assert_eq!(found.len(), dangerous.len(), "{found:?}");
        let inner = dir.0.join("inner");
        fs::create_dir(&inner).unwrap();
        assert_eq!(settings(&inner), found, "the same repository");
    }

    #[test]
    fn follows_other_files_and_stays_short() {
        let dir = TempDir::new();
        dir.git_init();
        let more = "[core]\n\teditor = ./edit\n[credential]\n\thelper\n";
        fs::write(dir.0.join("more"), more).unwrap();
        set(&dir, "include.path", "../more");
        let expected = ["core.editor = ./edit", "credential.helper = true"];
        assert_eq!(settings(&dir.0), expected);
        fs::write(dir.0.join("more"), "[core]\n\tpager = \"a\\nb = c\"\n").unwrap();
        assert_eq!(settings(&dir.0), ["core.pager = a ⏎ b = c"]);

        let many: String = (0..100)
            .map(|index| format!("[filter \"{index}\"]\n\tclean = {}\n", "x".repeat(1000)))
            .collect();
        fs::write(dir.0.join("more"), many).unwrap();
        let found = settings(&dir.0);
        assert_eq!(found.len(), MAX_SHOWN + 1);
        assert_eq!(found[MAX_SHOWN], "… (+70)");
        assert_eq!(found[0].chars().count(), MAX_LENGTH + 1);
    }
}
