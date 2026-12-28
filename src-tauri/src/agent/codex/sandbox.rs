//! What a bot may do, in the words of Codex.
//!
//! `codex exec` cannot ask the user. So nobody is asked here either: everything that needs
//! a question elsewhere is refused by the sandbox. It holds for every command and every
//! change of a file, whatever the model says. Where Codex has nothing that fits, this
//! takes the stricter one, see "Codex" in docs/roadmap.md.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    agent::claude::SECRETS,
    panel::{
        consent::PROTECTED,
        folder::{Access, Block},
    },
    team::Permissions,
};

/// The name of our own set of rules.
const PROFILE: &str = "nobebot";
/// Codex keeps these read-only wherever somebody may write. If they are not there, it puts
/// empty folders in their place, and may leave them behind.
const PLACEHOLDERS: [&str; 4] = [".git", ".agents", ".codex", ".aws"];
/// `is_secret` also takes these for secrets, but Claude Code cannot tell them from folders
/// with harmless files.
const MORE_SECRETS: [&str; 2] = ["secrets", "secret"];
/// Codex looks that deep for secrets on Linux. It wants a limit there.
const DEPTH: usize = 12;
/// How many files and folders we look at to find those that need protection.
const MAX_ENTRIES: usize = 50_000;
/// Big, and not written by the user.
const SKIPPED: [&str; 4] = ["node_modules", "target", ".venv", "vendor"];
/// Where the tools that a project needs are, inside the home folder. Nothing in there is
/// secret, unlike in the folders around them.
const TOOLS: [&str; 20] = [
    ".asdf",
    ".bun/bin",
    ".bun/install",
    ".cargo/bin",
    ".cargo/env",
    ".cargo/git",
    ".cargo/registry",
    ".deno/bin",
    ".local/bin",
    ".local/share/fnm",
    ".local/share/mise",
    ".local/share/pnpm",
    ".m2/repository",
    ".nvm/versions",
    ".pyenv",
    ".rbenv",
    ".rustup",
    ".volta",
    "go/bin",
    "go/pkg",
];

/// What the user has decided for now. The panel tells it with every message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rules {
    pub asks: bool,
    pub blocks: Vec<Block>,
    /// The folders of the skills that the bot may read, outside of the project.
    pub skills: Vec<PathBuf>,
}

impl Rules {
    /// Without a word of the panel, the strictest holds.
    pub fn read(meta: &Value) -> Self {
        let blocks = meta["nobebot"]["blocks"].as_array().into_iter().flatten();
        let block = |block: &Value| {
            Some(Block {
                folder: block["folder"].as_str()?.into(),
                // In doubt it is closed.
                access: serde_json::from_value(block["access"].clone()).ok()?,
            })
        };
        let skills = meta["nobebot"]["skills"].as_array().into_iter().flatten();
        Self {
            asks: meta["nobebot"]["asks"] != false,
            blocks: blocks.filter_map(block).collect(),
            skills: skills.filter_map(Value::as_str).map(Into::into).collect(),
        }
    }

    /// `None` if there is a folder whose name nobody could tell Codex.
    pub fn write(&self) -> Option<Value> {
        let blocks = self.blocks.iter().map(|block| {
            let folder = block.folder.to_str()?;
            Some(serde_json::json!({ "folder": folder, "access": block.access }))
        });
        let blocks: Vec<Value> = blocks.collect::<Option<_>>()?;
        // What cannot be named stays closed.
        let skills: Vec<&str> = self.skills.iter().filter_map(|it| it.to_str()).collect();
        Some(serde_json::json!({
            "nobebot": { "asks": self.asks, "blocks": blocks, "skills": skills },
        }))
    }
}

/// From the strictest to the least strict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reach {
    /// Not even the project.
    Nothing,
    Reads,
    /// Changes the project, without the network.
    Edits,
    Everything,
}

/// What Codex can do of this. It changes files with commands, so it cannot do one without
/// the other, and it cannot run commands that nobody sees the output of.
pub fn narrow(may: Permissions) -> Permissions {
    Permissions {
        read: may.read,
        edit: may.read && may.edit && may.run,
        run: may.read && may.run,
    }
}

fn reach(may: Permissions, rules: &Rules) -> Reach {
    let may = narrow(may);
    match (may.read, may.edit) {
        (false, _) => Reach::Nothing,
        (true, false) => Reach::Reads,
        (true, true) if rules.asks => Reach::Edits,
        (true, true) => Reach::Everything,
    }
}

/// The options that make Codex keep to the rules, for `-c`. `program` is Codex itself,
/// because it starts again inside of the sandbox.
pub fn settings(folder: &Path, may: Permissions, rules: &Rules, program: &Path) -> Vec<String> {
    let reach = reach(may, rules);
    let mut settings = vec!["approval_policy=\"never\"".to_owned()];
    // What is not there cannot be mounted. Somebody could only create it.
    let blocks: Vec<&Block> = rules
        .blocks
        .iter()
        .filter(|it| it.folder.exists())
        .collect();
    if reach == Reach::Everything && blocks.is_empty() {
        settings.push("default_permissions=\":danger-full-access\"".into());
        return settings;
    }
    let mut files = Entries::default();
    match reach {
        // Codex cannot take anything away from its full access. So this names all
        // places where somebody without the rights of an administrator writes.
        Reach::Everything => {
            files.add(":root", "read");
            for place in open_places() {
                files.add_path(&place, "write");
            }
        }
        _ => {
            files.add(":minimal", "read");
            files.add(":tmpdir", "write");
            for place in own_files(program) {
                files.add_path(&place, "read");
            }
        }
    }
    if matches!(reach, Reach::Reads | Reach::Edits) {
        let is_open = |skill: &&PathBuf| {
            let mut blocks = rules.blocks.iter();
            !blocks.any(|it| it.access == Access::Closed && skill.starts_with(&it.folder))
        };
        for skill in rules.skills.iter().filter(is_open) {
            files.add_path(skill, "read");
        }
    }
    if narrow(may).run && reach != Reach::Everything {
        for place in tools() {
            files.add_path(&place, "read");
        }
    }
    let mut inside = Entries::default();
    match reach {
        Reach::Nothing => {}
        Reach::Reads => inside.add(".", "read"),
        Reach::Edits => {
            inside.add(".", "write");
            for path in protected(folder) {
                inside.add_path(&path, "read");
            }
        }
        Reach::Everything => {
            inside.add(".", "write");
            for name in PLACEHOLDERS {
                inside.add(name, "write");
            }
        }
    }
    if matches!(reach, Reach::Reads | Reach::Edits) {
        for name in SECRETS.iter().chain(&MORE_SECRETS) {
            inside.add(&format!("**/{name}"), "deny");
        }
        // A worktree has its history somewhere else.
        if let Some(history) = history(folder) {
            files.add_path(&history, "read");
        }
    }
    for block in blocks {
        let access = match block.access {
            Access::ReadOnly if reach == Reach::Everything => "read",
            // Nobody writes there anyway.
            Access::ReadOnly => continue,
            _ => "deny",
        };
        files.add_path(&block.folder, access);
    }
    // What has no entry is not there for the commands. Codex itself could not even start in
    // a folder that is denied.
    if reach != Reach::Nothing {
        files.add_table(":workspace_roots", &inside);
    }
    settings.push(format!("default_permissions=\"{PROFILE}\""));
    settings.push(format!(
        "permissions.{PROFILE}={{filesystem={{glob_scan_max_depth={DEPTH},{}}},network={{enabled={}}}}}",
        files.0,
        reach == Reach::Everything,
    ));
    settings
}

/// Whether the bot has a folder for temporary files of its own, and sees no other.
pub fn has_own_temp(may: Permissions, rules: &Rules) -> bool {
    reach(may, rules) != Reach::Everything
}

/// The lines of a table in TOML.
#[derive(Default)]
struct Entries(String);

impl Entries {
    fn add(&mut self, name: &str, access: &str) {
        if !self.0.is_empty() {
            self.0.push(',');
        }
        self.0.push_str(&format!("{}=\"{access}\"", quote(name)));
    }

    fn add_table(&mut self, name: &str, entries: &Self) {
        self.0
            .push_str(&format!(",{}={{{}}}", quote(name), entries.0));
    }

    /// What has no name in Unicode stays closed.
    fn add_path(&mut self, path: &Path, access: &str) {
        if let Some(path) = path.to_str() {
            self.add(path, access);
        }
    }
}

/// A text for TOML, which has the same rules as JSON.
pub fn quote(text: &str) -> String {
    Value::from(text).to_string().replace('\u{7f}', "\\u007f")
}

fn open_places() -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = env::home_dir().into_iter().collect();
    places.push(env::temp_dir());
    if cfg!(unix) {
        places.extend(["/tmp", "/var/tmp"].map(PathBuf::from));
    }
    places.retain(|place| place.is_dir());
    places.sort();
    places.dedup();
    places
}

fn tools() -> Vec<PathBuf> {
    let home = env::home_dir().unwrap_or_default();
    let mut tools: Vec<PathBuf> = TOOLS.iter().map(|name| home.join(name)).collect();
    if cfg!(target_os = "macos") {
        tools.extend(["/opt/homebrew", "/usr/local"].map(PathBuf::from));
    }
    tools.retain(|tool| tool.is_absolute() && tool.exists());
    tools
}

/// Where Codex is, without showing more of the home folder than necessary.
fn own_files(program: &Path) -> Vec<PathBuf> {
    let Ok(real) = program.canonicalize() else {
        return vec![program.to_owned()];
    };
    let is_package = |folder: &&Path| {
        let above = folder.parent().and_then(Path::file_name);
        // Its installer keeps every version there, and npm puts it next to its parts.
        above.is_some_and(|name| name == "releases")
            || folder
                .file_name()
                .is_some_and(|name| name == "node_modules")
    };
    let package = real.ancestors().skip(1).find(is_package);
    vec![package.map_or_else(|| real.clone(), Path::to_owned)]
}

/// Files that make git and the engines run programs, or tell the bots what to do, relative
/// to the folder. New ones can only be noticed afterwards.
fn protected(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = 0;
    let mut open = vec![PathBuf::new()];
    while let Some(inner) = open.pop() {
        for entry in fs::read_dir(folder.join(&inner))
            .into_iter()
            .flatten()
            .flatten()
        {
            seen += 1;
            if seen > MAX_ENTRIES {
                return found;
            }
            let name = entry.file_name();
            let path = inner.join(&name);
            if PROTECTED
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
            {
                found.push(path);
            } else if entry.file_type().is_ok_and(|kind| kind.is_dir())
                && !SKIPPED.iter().any(|skipped| name == *skipped)
                && path.components().count() < DEPTH
            {
                open.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The git folder of the repository, if the folder is a worktree of it.
fn history(folder: &Path) -> Option<PathBuf> {
    let link = fs::read_to_string(folder.join(".git")).ok()?;
    let own = folder.join(link.strip_prefix("gitdir:")?.trim());
    let common = fs::read_to_string(own.join("commondir")).ok()?;
    let common = own.join(common.trim()).canonicalize().ok()?;
    common.join("HEAD").is_file().then_some(common)
}

/// The folders that Codex may leave behind, because they are not there before.
pub struct Placeholders(Vec<PathBuf>);

impl Placeholders {
    pub fn before(folder: &Path) -> Self {
        let paths = PLACEHOLDERS.iter().map(|name| folder.join(name));
        Self(paths.filter(|path| is_missing(path)).collect())
    }
}

impl Drop for Placeholders {
    fn drop(&mut self) {
        for path in &self.0 {
            // Fails if there is something in it, and then somebody wants it.
            let _ = fs::remove_dir(path);
        }
    }
}

fn is_missing(path: &Path) -> bool {
    let entry = path.symlink_metadata();
    entry.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn may(read: bool, edit: bool, run: bool) -> Permissions {
        Permissions { read, edit, run }
    }

    fn rules(asks: bool, blocks: &[(&Path, Access)]) -> Rules {
        let blocks = blocks.iter().map(|(folder, access)| Block {
            folder: folder.to_path_buf(),
            access: *access,
        });
        Rules {
            asks,
            blocks: blocks.collect(),
            skills: Vec::new(),
        }
    }

    #[test]
    fn full_access_only_if_the_user_never_wants_to_be_asked() {
        let temp = TempDir::new();
        for bits in 0..16 {
            let [read, edit, run, asks] = [1, 2, 4, 8].map(|bit| bits & bit != 0);
            let may = may(read, edit, run);
            let settings = settings(&temp.0, may, &rules(asks, &[]), Path::new("/codex"));
            let all = settings.join("\n");
            assert!(all.starts_with("approval_policy=\"never\"\n"), "{all}");
            let can_everything = read && edit && run;
            let is_full = all.contains(":danger-full-access");
            assert_eq!(is_full, can_everything && !asks, "{may:?} {asks}");
            if is_full {
                continue;
            }
            assert!(all.contains("network={enabled=false}"), "{all}");
            assert!(!all.contains(":root"), "{all}");
            assert_eq!(all.contains("\".\"=\"write\""), can_everything, "{all}");
            assert_eq!(all.contains(":workspace_roots"), read, "{all}");
            assert_eq!(all.contains("\"**/*.env\"=\"deny\""), read, "{all}");
        }
    }

    #[test]
    fn closed_folders_stay_closed_with_full_access() {
        let temp = TempDir::new();
        let [project, closed, kept] = ["project", "closed", "kept"].map(|name| {
            let path = temp.0.join(name);
            fs::create_dir(&path).unwrap();
            path
        });
        let gone = temp.0.join("gone");
        let rules = |asks| {
            rules(
                asks,
                &[
                    (&closed, Access::Closed),
                    (&kept, Access::ReadOnly),
                    (&gone, Access::Closed),
                ],
            )
        };
        let has = |all: &str, path: &Path, access: &str| {
            all.contains(&format!("{}=\"{access}\"", quote(path.to_str().unwrap())))
        };
        let program = Path::new("/codex");
        let all = settings(&project, may(true, true, true), &rules(false), program).join("\n");
        assert!(!all.contains(":danger-full-access"), "{all}");
        assert!(all.contains("\":root\"=\"read\"") && all.contains("network={enabled=true}"));
        assert!(
            has(&all, &closed, "deny") && has(&all, &kept, "read"),
            "{all}"
        );
        assert!(!all.contains("gone"), "{all}");
        assert!(all.contains("\".git\"=\"write\""), "{all}");

        let all = settings(&project, may(true, true, true), &rules(true), program).join("\n");
        assert!(has(&all, &closed, "deny") && !all.contains("kept"), "{all}");
    }

    #[test]
    fn skills_can_only_be_read() {
        let temp = TempDir::new();
        let closed = temp.0.join("closed");
        let skills = [temp.0.join("skills/1"), closed.join("2")];
        let mut rules = rules(true, &[(&closed, Access::Closed)]);
        rules.skills = skills.to_vec();
        for (may, is_open) in [
            (may(false, false, false), false),
            (may(true, false, false), true),
            (may(true, true, true), true),
        ] {
            let all = settings(&temp.0, may, &rules, Path::new("/codex")).join("\n");
            let has = |path: &Path| all.contains(&quote(path.to_str().unwrap()));
            let entry = format!("{}=\"read\"", quote(skills[0].to_str().unwrap()));
            assert_eq!(all.contains(&entry), is_open, "{all}");
            assert_eq!(has(&skills[0]), is_open, "{all}");
            assert!(!has(&skills[1]), "{all}");
        }
    }

    #[test]
    fn nobody_changes_what_tells_the_engines_what_to_do() {
        let temp = TempDir::new();
        fs::create_dir_all(temp.0.join("sub/deep")).unwrap();
        fs::create_dir_all(temp.0.join("node_modules/x")).unwrap();
        fs::create_dir(temp.0.join(".git")).unwrap();
        fs::create_dir(temp.0.join("sub/.husky")).unwrap();
        for name in [
            "AGENTS.md",
            "sub/deep/Claude.md",
            "node_modules/x/AGENTS.md",
            "a.md",
        ] {
            fs::write(temp.0.join(name), "").unwrap();
        }
        let expected = [".git", "AGENTS.md", "sub/.husky", "sub/deep/Claude.md"];
        let expected = expected.map(PathBuf::from);
        assert_eq!(protected(&temp.0), expected);
        let rules = rules(true, &[]);
        let all = settings(&temp.0, may(true, true, true), &rules, Path::new("/codex")).join("\n");
        assert!(all.contains("\"AGENTS.md\"=\"read\""), "{all}");
        // Codex would put an empty file there.
        assert!(!all.contains("GEMINI.md"), "{all}");
    }

    #[test]
    fn a_worktree_can_see_its_history() {
        let temp = TempDir::new();
        let git = temp.0.canonicalize().unwrap().join("repo/.git");
        let own = git.join("worktrees/card");
        let card = temp.0.join("card");
        fs::create_dir_all(&own).unwrap();
        fs::create_dir(&card).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(own.join("commondir"), "../..\n").unwrap();
        assert_eq!(history(&card), None);
        fs::write(card.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        assert_eq!(history(&card), Some(git));
    }

    #[test]
    fn the_panel_says_what_holds() {
        let here = env::temp_dir();
        let mut known = rules(false, &[(&here, Access::ReadOnly)]);
        known.skills.push(here.join("skill"));
        assert_eq!(Rules::read(&known.write().unwrap()), known);
        assert_eq!(Rules::read(&json!(null)), rules(true, &[]));
        let strange =
            json!({ "nobebot": { "asks": 0, "blocks": [{ "folder": "/x", "access": "?" }] } });
        assert_eq!(
            Rules::read(&strange),
            rules(true, &[(Path::new("/x"), Access::Closed)])
        );
    }

    #[test]
    fn leaves_no_empty_folders_behind() {
        let temp = TempDir::new();
        fs::create_dir(temp.0.join(".aws")).unwrap();
        let placeholders = Placeholders::before(&temp.0);
        for name in [".agents", ".codex"] {
            fs::create_dir(temp.0.join(name)).unwrap();
        }
        fs::write(temp.0.join(".codex/config.toml"), "").unwrap();
        drop(placeholders);
        assert!(!temp.0.join(".agents").exists());
        assert!(temp.0.join(".codex/config.toml").exists());
        assert!(temp.0.join(".aws").exists(), "it was there before");
    }

    #[test]
    fn writes_every_name_so_that_codex_can_read_it() {
        assert_eq!(quote("a \"b\"\\\n"), r#""a \"b\"\\\n""#);
        assert_eq!(quote("\u{7f}"), "\"\\u007f\"");
    }
}
