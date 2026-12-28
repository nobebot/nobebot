//! What a bot may do without asking the user.
//!
//! Fixed rules, no model. A command only passes if every part of it, every
//! option included, is on a list. Whatever is not understood is a question for
//! the user, so a mistake here should at worst cost a click.
//!
//! If the user never wants to be asked, everything passes instead. Then only what is
//! known to be forbidden is refused, and no list of commands can be complete.

use std::{
    env, fs,
    path::{Component, Path, PathBuf, is_separator},
};

use super::{
    changes::{self, Snapshot, is_secret},
    chat::reveal,
    folder::{Access, Block},
};
use crate::{
    agent::test_command,
    skills::{Body, Kit},
    team::Permissions,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Ask,
    /// The switches of the bot or a closed folder forbid it. No answer of the user
    /// could change that.
    Refuse,
}

/// Where something would happen.
pub struct Scene<'a> {
    /// False if the user never wants to be asked.
    pub asks: bool,
    pub may: Permissions,
    /// The folder that the user has chosen.
    pub folder: &'a Path,
    /// The folder before the team began to work.
    pub before: Option<&'a Snapshot>,
    /// What the user has closed, wherever it is.
    pub blocks: &'a [Block],
    pub shelf: &'a Shelf,
}

/// The skills, as far as this bot has to do with them.
#[derive(Debug, Default)]
pub struct Shelf {
    /// Where those of all bots are. No bot changes anything there.
    library: Option<PathBuf>,
    /// The folders that this bot may open, and what they are called.
    skills: Vec<(PathBuf, String)>,
}

impl Shelf {
    pub fn new(library: Option<&Path>, kit: &Kit) -> Self {
        let skills = kit.skills.iter().filter_map(|skill| match &skill.body {
            Body::Folder(folder) => Some((normal(folder), skill.name.clone())),
            Body::Text(_) => None,
        });
        Self {
            library: library.map(normal),
            skills: skills.collect(),
        }
    }

    /// The name of the skill, and the path in it.
    pub fn find(&self, path: &Path) -> Option<(&str, PathBuf)> {
        let real = resolve(path)?;
        self.skills.iter().find_map(|(folder, name)| {
            let inner = real.strip_prefix(folder).ok()?;
            Some((name.as_str(), inner.to_owned()))
        })
    }
}

/// What a part of a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    /// Shows something that is not in the files.
    Nothing,
    Reads,
    /// Creates files or moves them, and overwrites nothing.
    Creates,
    /// Runs what the project defines, such as its tests.
    Runs {
        /// It is known to change the sources, like a formatter.
        edits: bool,
    },
}

impl Scene<'_> {
    /// Whether these are all files of the skills that the user has given to this bot. It
    /// opens them without a question, like those of the project, if it may read at all.
    pub fn opens_skills(&self, paths: &[PathBuf]) -> bool {
        let is_open = |path: &PathBuf| {
            let found = self.shelf.find(path);
            found.is_some_and(|(_, inner)| !has_secret_name(&inner) && !is_secret(path))
        };
        self.may.read
            && !paths.is_empty()
            && paths.iter().all(is_open)
            && !self.is_blocked(paths, false)
    }

    /// Whether somebody wants to change a skill. Only the user does that, because it
    /// would tell other bots what to do.
    pub fn changes_skills(&self, paths: &[PathBuf]) -> bool {
        let library = self.shelf.library.as_deref();
        let is_in = |library| {
            let mut paths = paths.iter();
            paths.any(|path| normal(&self.folder.join(path)).starts_with(library))
        };
        library.is_some_and(is_in)
    }

    /// `place` is where the command would run, if that is known.
    pub fn command(&self, command: &str, place: Option<&Path>) -> Verdict {
        if self.gets_into_a_block(command, place) {
            return Verdict::Refuse;
        }
        if !self.asks {
            let is_forbidden =
                !self.may.edit && changes_files(command) || !self.may.read && shows_files(command);
            return if is_forbidden {
                Verdict::Refuse
            } else {
                Verdict::Pass
            };
        }
        let is_fine = place.is_some_and(|place| {
            let effects = self.effects(command, place);
            effects.is_some_and(|effects| self.allows(&effects))
        });
        if is_fine { Verdict::Pass } else { Verdict::Ask }
    }

    /// A program that calls other tools. OpenCode only shows the program, so every text in
    /// it could be a command.
    pub fn code(&self, code: &str) -> Verdict {
        let mut texts = texts_in(code).into_iter();
        if texts.any(|text| self.command(&text, None) == Verdict::Refuse) {
            return Verdict::Refuse;
        }
        self.other()
    }

    /// Changing files. Whoever may edit does not ask, except for files that make
    /// git and the engines run programs or tell the bots what to do, those with secrets,
    /// and other folders. Deleting is always a question.
    pub fn edit(&self, paths: &[PathBuf], deletes: bool) -> Verdict {
        if self.is_blocked(paths, true) {
            return Verdict::Refuse;
        }
        let Ok(root) = self.folder.canonicalize() else {
            return self.other();
        };
        let is_ordinary = |path: &PathBuf| {
            let real = resolve(path);
            let inner = real
                .as_deref()
                .and_then(|real| real.strip_prefix(&root).ok());
            inner.is_some_and(|inner| {
                !is_protected(inner)
                    && !has_secret_name(inner)
                    && !is_secret(path)
                    && !inner.as_os_str().is_empty()
            })
        };
        if !deletes && paths.iter().all(is_ordinary) {
            Verdict::Pass
        } else {
            self.other()
        }
    }

    /// Looking for a text in files. The engines ask about it, because the result shows
    /// what is in the files.
    pub fn search(&self, paths: &[PathBuf]) -> Verdict {
        if self.is_blocked(paths, false) {
            return Verdict::Refuse;
        }
        let here = [self.folder.to_owned()];
        let paths = if paths.is_empty() { &here } else { paths };
        let Ok(root) = self.folder.canonicalize() else {
            return self.other();
        };
        let is_fine = |path: &PathBuf| {
            let real = resolve(path).filter(|real| real.starts_with(&root));
            real.is_some_and(|real| {
                let inner = real.strip_prefix(&root).unwrap_or(&real);
                let is_open = !has_secret_name(inner) && !is_protected(inner);
                is_open && !(real.is_dir() && changes::shows_secrets(&real))
            })
        };
        if self.may.read && paths.iter().all(is_fine) {
            Verdict::Pass
        } else {
            self.other()
        }
    }

    /// Showing files. The engines ask about more than necessary, because they only know
    /// the beginning or the end of a name.
    pub fn read(&self, paths: &[PathBuf]) -> Verdict {
        let Ok(root) = self.folder.canonicalize() else {
            return self.other();
        };
        let is_ordinary = |path: &PathBuf| {
            let is_inside = resolve(path).is_some_and(|real| real.starts_with(&root));
            is_inside && !self.is_sensitive(path, false)
        };
        if self.is_blocked(paths, false) {
            Verdict::Refuse
        } else if self.may.read && !paths.is_empty() && paths.iter().all(is_ordinary) {
            Verdict::Pass
        } else {
            self.other()
        }
    }

    /// Whether a file in the folder is one that nobody should touch without a question.
    pub fn is_sensitive(&self, path: &Path, changes: bool) -> bool {
        let Ok(root) = self.folder.canonicalize() else {
            return false;
        };
        let real = resolve(path);
        let inner = real
            .as_deref()
            .and_then(|real| real.strip_prefix(&root).ok());
        inner.is_some_and(|inner| {
            has_secret_name(inner) || is_secret(path) || changes && is_protected(inner)
        })
    }

    /// Whether one of the paths is in a folder that the user has closed for this.
    pub fn is_blocked(&self, paths: &[PathBuf], changes: bool) -> bool {
        paths.iter().any(|path| {
            let path = normal(&self.folder.join(path));
            let mut blocks = self.blocks.iter();
            blocks.any(|block| {
                path.starts_with(&block.folder) && (changes || block.access == Access::Closed)
            })
        })
    }

    /// Anything but a command. The engines only ask about what is special.
    pub fn other(&self) -> Verdict {
        if self.asks {
            Verdict::Ask
        } else {
            Verdict::Pass
        }
    }

    /// Whether a command names a folder that the user has closed. This is no wall: a
    /// program can put together a path in ways that nobody can see.
    fn gets_into_a_block(&self, command: &str, place: Option<&Path>) -> bool {
        /// Every folder that is named could be the one where the next part runs.
        const MAX_PLACES: usize = 16;
        if self.blocks.is_empty() {
            return false;
        }
        let only_reads = only_reads(command);
        let may_move = !self.asks && changes_files(command);
        let mut places = vec![place.unwrap_or(self.folder).to_owned()];
        for word in places_in(command) {
            // The shell puts names there that nobody knows here.
            let glob = word.find(['*', '?', '[']);
            let start = glob.map_or(&*word, |glob| {
                let start = &word[..glob];
                start.rfind(is_separator).map_or("", |end| &start[..=end])
            });
            for place in places.clone() {
                let path = normal(&place.join(start));
                let is_hit = |block: &Block| {
                    let is_closed = block.access == Access::Closed || !only_reads;
                    let is_in = path.starts_with(&block.folder);
                    let is_around = block.folder.starts_with(&path);
                    is_closed && (is_in || is_around && glob.is_some())
                        // Moving or deleting takes along what is inside.
                        || is_around && may_move
                };
                if self.blocks.iter().any(is_hit) {
                    return true;
                }
                if places.len() < MAX_PLACES && !places.contains(&path) && path.is_dir() {
                    places.push(path);
                }
            }
        }
        // It runs there, so it does not have to name it.
        !only_reads && self.is_blocked(&places[..1], true) || self.is_blocked(&places[..1], false)
    }

    /// Whether the user can allow exactly this command for good. Not if the same words
    /// can do something else tomorrow, or if it is one of those things that they want to
    /// decide about every time.
    pub fn may_remember(&self, command: &str, place: &Path) -> bool {
        let (Ok(root), Ok(place)) = (self.folder.canonicalize(), place.canonicalize()) else {
            return false;
        };
        let desk = Desk {
            root: &root,
            place: &place,
            folder: self.folder,
            before: self.before,
        };
        let is_harmless = |word: &Word| {
            // For example `--file=.env`.
            let values = word.text.split(['=', ':', ',']);
            let mut texts = values.chain([word.text.as_str()]);
            !word.text.contains("://")
                && desk.is_harmless_glob(word)
                && texts.all(|text| {
                    // It may only be a word, but then it is a name in the project.
                    let path = desk.inside(text);
                    let inner = path
                        .as_deref()
                        .and_then(|path| path.strip_prefix(&root).ok());
                    inner.is_some_and(|inner| !is_protected(inner))
                })
        };
        can_be_remembered(command)
            && split(command)
                .is_some_and(|parts| parts.iter().all(|part| part.words.iter().all(is_harmless)))
    }

    /// Whether a command that the user has allowed for good is still the same.
    /// It is not if the team has changed what it runs.
    pub fn is_as_allowed(&self, command: &str, place: &Path) -> bool {
        let (Ok(root), Ok(place)) = (self.folder.canonicalize(), place.canonicalize()) else {
            return false;
        };
        if !self.may_remember(command, &place) || !place.starts_with(&root) {
            return false;
        }
        let mut place = place;
        split(command).unwrap_or_default().iter().all(|part| {
            let desk = Desk {
                root: &root,
                place: &place,
                folder: self.folder,
                before: self.before,
            };
            let is_fine = match part.words[0].text.as_str() {
                "git" => desk.is_in_own_repository(),
                name => Tool::of(name).is_none_or(|tool| desk.is_unchanged(tool)),
            };
            if part.words[0].text == "cd"
                && let Some(target) = part.words.get(1)
                && let Some(target) = desk.inside(&target.text)
            {
                place = target;
            }
            is_fine
        })
    }

    fn allows(&self, effects: &[Effect]) -> bool {
        // What the first part creates was not there when the others were checked.
        let creates = effects.contains(&Effect::Creates);
        effects.iter().all(|effect| match effect {
            Effect::Nothing => true,
            Effect::Reads => self.may.read && !creates,
            Effect::Creates => self.may.edit,
            Effect::Runs { edits } => !creates && (self.may.edit || !edits),
        })
    }

    /// What all parts of a command do, or `None` if that is not clear.
    fn effects(&self, command: &str, place: &Path) -> Option<Vec<Effect>> {
        let root = self.folder.canonicalize().ok()?;
        let mut place = place.canonicalize().ok()?;
        if !place.starts_with(&root) {
            return None;
        }
        let parts = split(command)?;
        let mut effects = Vec::new();
        for (index, part) in parts.iter().enumerate() {
            let desk = Desk {
                root: &root,
                place: &place,
                folder: self.folder,
                before: self.before,
            };
            let (name, args) = part.words.split_first()?;
            if name.is_glob || !is_plain_name(&name.text) || is_shadowed(&name.text, &place) {
                return None;
            }
            if !args.iter().all(|word| desk.is_harmless_glob(word)) {
                return None;
            }
            if name.text == "cd" {
                // Anywhere else, the others could end up in another folder.
                let [target] = args else { return None };
                if index > 0 || parts.len() > 1 && part.operator != "&&" {
                    return None;
                }
                let is_option = target.text.starts_with('-') || target.text.is_empty();
                let target = desk.inside(&target.text).filter(|path| path.is_dir());
                place = target.filter(|_| !is_option)?;
                effects.push(Effect::Nothing);
                continue;
            }
            effects.push(desk.effect(&name.text, args)?);
        }
        Some(effects)
    }
}

/// Everything between quotes in a program.
fn texts_in(code: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let mut chars = code.chars();
    while let Some(quote) = chars.find(|char| matches!(char, '\'' | '"' | '`')) {
        let mut text = String::new();
        while let Some(char) = chars.next().filter(|char| *char != quote) {
            text.push(if char == '\\' {
                chars.next().unwrap_or(char)
            } else {
                char
            });
        }
        texts.push(text);
    }
    texts
}

/// Whether every program in it does the same tomorrow, and nothing that is hard to undo.
fn can_be_remembered(command: &str) -> bool {
    const NEVER: &[&str] = &[
        // Run whatever they are given.
        "sh",
        "bash",
        "zsh",
        "dash",
        "fish",
        "ksh",
        "csh",
        "tcsh",
        "pwsh",
        "powershell",
        "cmd",
        "node",
        "deno",
        "bun",
        "bunx",
        "npx",
        "pnpx",
        "ruby",
        "perl",
        "php",
        "lua",
        "osascript",
        "command",
        "builtin",
        "env",
        "exec",
        "eval",
        "source",
        ".",
        "nohup",
        "xargs",
        "time",
        "timeout",
        "nice",
        "watch",
        "setsid",
        "find",
        "awk",
        "gawk",
        "sed",
        // With the rights of somebody else.
        "sudo",
        "doas",
        "su",
        "pkexec",
        "runas",
        // Delete or overwrite.
        "rm",
        "rmdir",
        "del",
        "erase",
        "rd",
        "unlink",
        "shred",
        "dd",
        "mkfs",
        "truncate",
        // Reach other computers.
        "ssh",
        "scp",
        "sftp",
        "rsync",
        "curl",
        "wget",
        "docker",
        "podman",
        "kubectl",
        "gh",
        "glab",
        "nc",
        "ncat",
        "netcat",
        "telnet",
        "ftp",
    ];
    // The others can throw away work, or reach other computers.
    const GIT: &[&str] = &[
        "add", "commit", "status", "diff", "log", "show", "blame", "ls-files",
    ];
    // Of package managers. Everybody could see the result.
    const PUBLIC: &[&str] = &["publish", "unpublish", "login", "upload"];
    split(command).is_some_and(|parts| {
        parts.iter().all(|part| {
            let name = part.words[0].text.to_lowercase();
            let name = name.trim_end_matches(".exe");
            let is_python = name.starts_with("python") || name.starts_with("pypy") || name == "py";
            let is_known = || {
                let command = part.words.get(1).map(|word| word.text.as_str());
                name != "git" || command.is_some_and(|command| GIT.contains(&command))
            };
            let is_public = part.words[1..]
                .iter()
                .any(|word| PUBLIC.contains(&word.text.as_str()));
            is_plain_name(name) && !is_python && !NEVER.contains(&name) && !is_public && is_known()
        })
    })
}

// The command line.

struct Part {
    /// At least one.
    words: Vec<Word>,
    /// What follows it. Empty for the last one.
    operator: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
struct Word {
    text: String,
    /// The shell replaces it with the names of files.
    is_glob: bool,
}

/// Splits a command line into words, or gives up if a shell could understand
/// anything in it differently.
fn split(command: &str) -> Option<Vec<Part>> {
    let command = command.trim();
    if reveal(command) != command || command.contains(['\n', '`', '$']) {
        return None;
    }
    // PowerShell and cmd have rules of their own.
    let is_simple = |c: char| c.is_ascii_alphanumeric() || " ._/:=-".contains(c);
    if cfg!(windows) && !command.chars().all(is_simple) {
        return None;
    }
    let mut parts = Vec::new();
    let mut words: Vec<Word> = Vec::new();
    let mut word: Option<Word> = None;
    let mut chars = command.chars().peekable();
    while let Some(char) = chars.next() {
        let is_start = word.is_none();
        let operator = match char {
            ' ' | '\t' => {
                words.extend(word.take());
                continue;
            }
            '&' if chars.next_if_eq(&'&').is_some() => "&&",
            '|' if chars.next_if_eq(&'|').is_some() => "||",
            '|' => "|",
            ';' if chars.peek() != Some(&';') => ";",
            _ => "",
        };
        if !operator.is_empty() {
            words.extend(word.take());
            let words = std::mem::take(&mut words);
            if words.is_empty() {
                return None;
            }
            parts.push(Part { words, operator });
            continue;
        }
        let word = word.get_or_insert_with(|| Word {
            text: String::new(),
            is_glob: false,
        });
        match char {
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    char => word.text.push(char),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '!' => return None,
                    // Before anything else, it stays what it is.
                    '\\' if matches!(chars.peek(), Some('"' | '\\') | None) => return None,
                    char => word.text.push(char),
                }
            },
            '&' | ';' | '<' | '>' | '(' | ')' | '{' | '}' | '\\' | '!' => return None,
            '#' | '=' if is_start => return None,
            // The home folder, also after these.
            '~' if is_start || word.text.ends_with(['=', ':']) => return None,
            '*' | '?' | '[' => {
                word.is_glob = true;
                word.text.push(char);
            }
            char => word.text.push(char),
        }
    }
    words.extend(word);
    if words.is_empty() {
        return None;
    }
    parts.push(Part {
        words,
        operator: "",
    });
    Some(parts)
}

/// Not a path, and no variable that is set for the command.
fn is_plain_name(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-+".contains(c);
    !name.is_empty() && name.chars().all(is_plain)
}

/// Windows also looks for programs in the folder itself.
fn is_shadowed(name: &str, place: &Path) -> bool {
    const ENDS: [&str; 5] = ["exe", "com", "bat", "cmd", "ps1"];
    cfg!(windows)
        && ENDS
            .iter()
            .any(|end| place.join(format!("{name}.{end}")).exists())
}

/// The options that a program may have.
#[derive(Default)]
struct Options {
    /// Single letters.
    flags: &'static str,
    /// Single letters that need a value.
    values: &'static str,
    /// Without the dashes. They may have a value after `=`.
    long: &'static [&'static str],
    /// These always have a value.
    long_values: &'static [&'static str],
    /// A number is an option, as in `head -5`.
    has_numbers: bool,
}

struct Parsed<'a> {
    options: Vec<(&'a str, Option<&'a str>)>,
    rest: Vec<&'a str>,
}

impl Parsed<'_> {
    fn has(&self, names: &[&str]) -> bool {
        self.options.iter().any(|(name, _)| names.contains(name))
    }

    fn all(&self, names: &[&str]) -> impl Iterator<Item = &str> {
        let options = self.options.iter();
        let found = options.filter(|(name, _)| names.contains(name));
        found.filter_map(|(_, value)| *value)
    }
}

impl Options {
    /// `None` if there is an option that is not known.
    fn parse<'a>(&self, args: &'a [Word]) -> Option<Parsed<'a>> {
        let mut parsed = Parsed {
            options: Vec::new(),
            rest: Vec::new(),
        };
        let mut args = args.iter().map(|word| word.text.as_str());
        while let Some(arg) = args.next() {
            if arg == "--" {
                parsed.rest.extend(args.by_ref());
            } else if let Some(long) = arg.strip_prefix("--") {
                let (name, value) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (long, None),
                };
                if self.long_values.contains(&name) {
                    let value = value.or_else(|| args.next())?;
                    parsed.options.push((name, Some(value)));
                } else if self.long.contains(&name) {
                    parsed.options.push((name, value));
                } else {
                    return None;
                }
            } else if let Some(short) = arg.strip_prefix('-').filter(|short| !short.is_empty()) {
                if self.has_numbers && short.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                for (index, char) in short.char_indices() {
                    let end = index + char.len_utf8();
                    let name = &short[index..end];
                    if self.flags.contains(char) {
                        parsed.options.push((name, None));
                    } else if self.values.contains(char) {
                        let value = Some(&short[end..]).filter(|value| !value.is_empty());
                        let value = value.or_else(|| args.next())?;
                        parsed.options.push((name, Some(value)));
                        break;
                    } else {
                        return None;
                    }
                }
            } else {
                parsed.rest.push(arg);
            }
        }
        Some(parsed)
    }
}

/// Where a part of a command runs.
struct Desk<'a> {
    /// The chosen folder, without links.
    root: &'a Path,
    place: &'a Path,
    folder: &'a Path,
    before: Option<&'a Snapshot>,
}

/// What git and the engines use to run programs, and what tells the bots how to work. Our
/// bots with Claude Code do not read theirs, but the user may work with it in the same
/// folder. Then what other tools run by themselves, for example when the user makes a commit
/// or opens the folder in an editor. `.envrc` counts as a secret, see `is_secret`.
pub const PROTECTED: [&str; 38] = [
    ".git",
    ".opencode",
    ".agents",
    ".agent",
    "_agents",
    "_agent",
    ".gemini",
    "opencode.json",
    "opencode.jsonc",
    ".claude",
    ".mcp.json",
    ".codex",
    ".cursor",
    ".cursorrules",
    "agents.md",
    "claude.md",
    "claude.local.md",
    "gemini.md",
    ".husky",
    ".githooks",
    ".lefthook",
    "lefthook.yml",
    "lefthook.yaml",
    ".lefthook.yml",
    ".lefthook.yaml",
    ".pre-commit-config.yaml",
    ".vscode",
    ".idea",
    ".zed",
    ".devcontainer",
    ".devcontainer.json",
    ".exrc",
    ".nvimrc",
    ".nvim.lua",
    ".dir-locals.el",
    ".mise",
    ".mise.toml",
    "mise.toml",
];

impl Desk<'_> {
    /// The real path, if it is in the project and no secret.
    fn inside(&self, path: &str) -> Option<PathBuf> {
        let real = resolve(&self.place.join(path))?;
        let inner = real.strip_prefix(self.root).ok()?;
        let is_fine = |part: Component| {
            let name = part.as_os_str();
            !name.eq_ignore_ascii_case(".git") && !is_secret(Path::new(name))
        };
        // The name of a link says something as well.
        let is_open = inner.components().all(is_fine) && !is_secret(Path::new(path));
        is_open.then_some(real)
    }

    fn are_inside(&self, paths: &[&str]) -> bool {
        paths.iter().all(|path| self.inside(path).is_some())
    }

    /// Whether whatever takes its place is as harmless as other names.
    fn is_harmless_glob(&self, word: &Word) -> bool {
        // Then a file would need the name of the whole option.
        if !word.is_glob || word.text.starts_with('-') {
            return true;
        }
        let (folder, name) = match word.text.rsplit_once('/') {
            Some((folder, name)) => (format!("{folder}/"), name),
            None => (String::new(), word.text.as_str()),
        };
        if folder.contains(['*', '?', '[']) || name.starts_with('.') {
            return false;
        }
        let entries = self
            .inside(&folder)
            .and_then(|path| fs::read_dir(path).ok());
        entries.is_some_and(|mut entries| {
            entries.all(|entry| {
                entry.is_ok_and(|entry| {
                    let name = entry.file_name();
                    // A pattern leaves these out, unless it begins with a dot.
                    if name.to_string_lossy().starts_with('.') {
                        return true;
                    }
                    let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
                    let is_option = folder.is_empty() && name.to_string_lossy().starts_with('-');
                    !is_link && !is_option && !is_secret(Path::new(&name))
                })
            })
        })
    }

    /// Whether a program can read everything there.
    fn has_no_secrets(&self, path: &str, is_hidden_read: bool) -> bool {
        self.inside(path)
            .is_some_and(|path| !path.is_dir() || !changes::has_secrets(&path, is_hidden_read))
    }

    fn effect(&self, name: &str, args: &[Word]) -> Option<Effect> {
        if is_version(name, args) {
            let is_pinned = |file| self.place.ancestors().any(|dir| dir.join(file).exists());
            let is_rust = matches!(name, "cargo" | "rustc" | "rustfmt");
            // It can name any program to be used instead.
            let is_changed = is_rust
                && ["rust-toolchain", "rust-toolchain.toml"]
                    .iter()
                    .any(is_pinned);
            return (!is_changed).then_some(Effect::Nothing);
        }
        // These do something else if there is more than one name, or were not
        // looked at closely enough.
        let is_exact = matches!(
            name,
            "uniq" | "diff" | "grep" | "egrep" | "fgrep" | "rg" | "mkdir" | "touch" | "cp" | "mv"
        );
        let mut patterns = args.iter().filter(|word| word.is_glob);
        if is_exact && patterns.any(|word| !word.text.starts_with('-')) {
            return None;
        }
        self.show(name, args)
            .or_else(|| self.create(name, args))
            .or_else(|| self.develop(name, args))
    }

    /// Programs that only show something.
    fn show(&self, name: &str, args: &[Word]) -> Option<Effect> {
        let files = |options: Options| {
            let parsed = options.parse(args)?;
            self.are_inside(&parsed.rest).then_some(parsed)
        };
        match name {
            "echo" => return Some(Effect::Nothing),
            "pwd" => {
                let options = Options {
                    flags: "LP",
                    ..Options::default()
                };
                let parsed = options.parse(args)?;
                return parsed.rest.is_empty().then_some(Effect::Nothing);
            }
            "ls" => files(Options {
                flags: "1aAlhtSrRdFigpnGkmcusUvXBNQxCo",
                long: &[
                    "all",
                    "almost-all",
                    "color",
                    "directory",
                    "group-directories-first",
                    "human-readable",
                    "recursive",
                    "reverse",
                    "sort",
                    "time",
                    "time-style",
                    "full-time",
                    "size",
                ],
                ..Options::default()
            })?,
            "cat" => files(Options {
                flags: "nbsAETvetu",
                long: &["number", "number-nonblank", "squeeze-blank", "show-all"],
                ..Options::default()
            })?,
            // Not `tail -f`, which never ends.
            "head" | "tail" => files(Options {
                flags: "qvz",
                values: "nc",
                long: &["quiet", "silent", "verbose"],
                long_values: &["lines", "bytes"],
                has_numbers: true,
            })?,
            "wc" => files(Options {
                flags: "lwcmL",
                long: &["lines", "words", "bytes", "chars", "max-line-length"],
                ..Options::default()
            })?,
            "stat" => files(Options {
                flags: "t",
                values: "c",
                long: &["terse"],
                long_values: &["format", "printf"],
                ..Options::default()
            })?,
            "du" => files(Options {
                flags: "shackmbx0",
                values: "d",
                long: &[
                    "summarize",
                    "human-readable",
                    "all",
                    "total",
                    "apparent-size",
                ],
                long_values: &["max-depth"],
                ..Options::default()
            })?,
            "cut" => files(Options {
                flags: "sn",
                values: "dfcb",
                long: &["complement", "only-delimited"],
                long_values: &[
                    "delimiter",
                    "fields",
                    "characters",
                    "bytes",
                    "output-delimiter",
                ],
                ..Options::default()
            })?,
            "sort" => files(Options {
                flags: "nrufhVbgsdicCRMz",
                values: "kt",
                long: &[
                    "numeric-sort",
                    "reverse",
                    "unique",
                    "human-numeric-sort",
                    "version-sort",
                    "ignore-case",
                    "general-numeric-sort",
                    "stable",
                    "check",
                ],
                long_values: &["key", "field-separator"],
                ..Options::default()
            })?,
            // The second file would be overwritten.
            "uniq" => files(Options {
                flags: "cduiz",
                values: "fsw",
                long: &["count", "repeated", "unique", "ignore-case"],
                long_values: &["skip-fields", "skip-chars", "check-chars"],
                ..Options::default()
            })
            .filter(|parsed| parsed.rest.len() <= 1)?,
            "tree" => files(Options {
                flags: "adfhspCDtrFiAnQ",
                values: "LIP",
                long: &["dirsfirst", "noreport", "gitignore", "prune", "du"],
                ..Options::default()
            })?,
            "diff" => {
                let parsed = files(Options {
                    flags: "urqwbBiNysaptdE",
                    values: "UW",
                    long: &[
                        "brief",
                        "unified",
                        "recursive",
                        "side-by-side",
                        "new-file",
                        "ignore-case",
                        "ignore-all-space",
                        "ignore-space-change",
                        "ignore-blank-lines",
                        "report-identical-files",
                        "color",
                        "minimal",
                        "text",
                    ],
                    ..Options::default()
                })?;
                let has_no_secrets = parsed
                    .rest
                    .iter()
                    .all(|path| self.has_no_secrets(path, true));
                (parsed.rest.len() == 2 && has_no_secrets).then_some(parsed)?
            }
            "grep" | "egrep" | "fgrep" => return self.grep(args),
            "rg" => return self.ripgrep(args),
            "find" => return self.find(args),
            "git" => return self.git(args),
            _ => return None,
        };
        Some(Effect::Reads)
    }

    fn grep(&self, args: &[Word]) -> Option<Effect> {
        let parsed = Options {
            flags: "nirHhlLcovwxEFGPsqabzI",
            values: "eABCm",
            long: &[
                "line-number",
                "ignore-case",
                "recursive",
                "with-filename",
                "no-filename",
                "files-with-matches",
                "files-without-match",
                "count",
                "only-matching",
                "invert-match",
                "word-regexp",
                "line-regexp",
                "extended-regexp",
                "fixed-strings",
                "basic-regexp",
                "perl-regexp",
                "no-messages",
                "quiet",
                "text",
                "color",
                "colour",
            ],
            long_values: &[
                "regexp",
                "max-count",
                "context",
                "after-context",
                "before-context",
                "include",
                "exclude",
                "exclude-dir",
            ],
            has_numbers: true,
        }
        .parse(args)?;
        let has_pattern = parsed.has(&["e", "regexp"]);
        let files = &parsed.rest[usize::from(!has_pattern).min(parsed.rest.len())..];
        if !parsed.has(&["r", "recursive"]) {
            return self.are_inside(files).then_some(Effect::Reads);
        }
        let skips_git = parsed.all(&["exclude-dir"]).any(|name| name == ".git");
        self.can_search(files, true, |path| skips_git || !path.join(".git").exists())
    }

    fn ripgrep(&self, args: &[Word]) -> Option<Effect> {
        let parsed = Options {
            flags: "nilcwvFSsoUNHIxpq0P",
            values: "egtTABCmMjdr",
            long: &[
                "line-number",
                "no-line-number",
                "ignore-case",
                "smart-case",
                "case-sensitive",
                "files-with-matches",
                "files-without-match",
                "files",
                "count",
                "count-matches",
                "word-regexp",
                "fixed-strings",
                "only-matching",
                "invert-match",
                "multiline",
                "heading",
                "no-heading",
                "with-filename",
                "no-filename",
                "column",
                "pcre2",
                "json",
                "quiet",
                "pretty",
                "stats",
                "trim",
                "vimgrep",
            ],
            long_values: &[
                "regexp",
                "glob",
                "iglob",
                "type",
                "type-not",
                "max-count",
                "max-columns",
                "max-depth",
                "context",
                "after-context",
                "before-context",
                "color",
                "sort",
                "sortr",
                "threads",
                "replace",
            ],
            has_numbers: false,
        }
        .parse(args)?;
        // It leaves out hidden files, unless a pattern matches them.
        let mut globs = parsed.all(&["g", "glob", "iglob"]);
        let is_harmless = |glob: &str| {
            let end = glob.rsplit_once('.').map(|(_, end)| end);
            let has_end = end.is_some_and(|end| {
                !end.is_empty()
                    && end
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "{},".contains(c))
                    && !end.contains("git")
            });
            let is_hidden = glob.split('/').any(|part| part.starts_with('.'));
            glob.starts_with('!') || has_end && !is_hidden
        };
        if !globs.all(is_harmless) {
            return None;
        }
        let has_pattern = parsed.has(&["e", "regexp", "files"]);
        let files = &parsed.rest[usize::from(!has_pattern).min(parsed.rest.len())..];
        self.can_search(files, false, |_| true)
    }

    /// For programs that read everything in a folder.
    fn can_search(
        &self,
        paths: &[&str],
        is_hidden_read: bool,
        is_fine: impl Fn(&Path) -> bool,
    ) -> Option<Effect> {
        let here = ["."];
        let paths = if paths.is_empty() { &here } else { paths };
        paths
            .iter()
            .all(|path| {
                self.has_no_secrets(path, is_hidden_read) && is_fine(&self.place.join(path))
            })
            .then_some(Effect::Reads)
    }

    fn find(&self, args: &[Word]) -> Option<Effect> {
        const ALONE: [&str; 13] = [
            "-print", "-print0", "-empty", "-prune", "-a", "-and", "-o", "-or", "-not", "-ls",
            "-depth", "-xdev", "-mount",
        ];
        const WITH_VALUE: [&str; 15] = [
            "-name",
            "-iname",
            "-type",
            "-maxdepth",
            "-mindepth",
            "-path",
            "-ipath",
            "-wholename",
            "-size",
            "-mtime",
            "-mmin",
            "-ctime",
            "-perm",
            "-regex",
            "-iregex",
        ];
        let mut args = args.iter().map(|word| word.text.as_str()).peekable();
        while let Some(path) = args.next_if(|arg| !arg.starts_with('-')) {
            self.inside(path)?;
        }
        while let Some(arg) = args.next() {
            if WITH_VALUE.contains(&arg) {
                args.next()?;
            } else if !ALONE.contains(&arg) {
                return None;
            }
        }
        Some(Effect::Reads)
    }

    /// Whether git works with the repository of the project here. Without one, it would
    /// show what is above the folder. A folder with a file `HEAD` and a few others is a
    /// repository as well, with settings that name programs for git to run, and a bot
    /// writes such files without a question.
    fn is_in_own_repository(&self) -> bool {
        let mut folders = self.place.ancestors();
        self.root.join(".git").exists()
            && folders
                .by_ref()
                .take_while(|folder| folder.starts_with(self.root))
                // Also a link that leads nowhere.
                .all(|folder| folder.join("HEAD").symlink_metadata().is_err())
    }

    fn git(&self, args: &[Word]) -> Option<Effect> {
        if !self.is_in_own_repository() {
            return None;
        }
        let args = match args {
            [first, rest @ ..] if first.text == "--no-pager" => rest,
            args => args,
        };
        let (command, args) = args.split_first()?;
        let history = Options {
            flags: "puswbiMCzqcm",
            values: "nUSG",
            long: &[
                "stat",
                "shortstat",
                "numstat",
                "summary",
                "name-only",
                "name-status",
                "patch",
                "no-patch",
                "oneline",
                "graph",
                "all",
                "branches",
                "tags",
                "remotes",
                "cached",
                "staged",
                "color",
                "no-color",
                "word-diff",
                "color-words",
                "abbrev",
                "abbrev-commit",
                "decorate",
                "no-decorate",
                "pretty",
                "format",
                "merges",
                "no-merges",
                "first-parent",
                "reverse",
                "follow",
                "diff-filter",
                "unified",
                "ignore-all-space",
                "ignore-space-change",
                "ignore-blank-lines",
                "ignore-space-at-eol",
                "check",
                "relative",
                "exit-code",
                "quiet",
                "minimal",
                "patience",
                "histogram",
                "find-renames",
                "no-renames",
                "date",
                "merge-base",
                "no-prefix",
            ],
            long_values: &[
                "since",
                "until",
                "after",
                "before",
                "author",
                "committer",
                "grep",
                "max-count",
                "skip",
            ],
            has_numbers: true,
        };
        match command.text.as_str() {
            "diff" | "log" | "show" => {
                let parsed = history.parse(args)?;
                self.can_show_history(&parsed.rest)
            }
            "blame" => {
                let options = Options {
                    flags: "wslefnMCctp",
                    values: "L",
                    long: &["show-email", "show-name", "show-number", "date", "abbrev"],
                    ..Options::default()
                };
                self.can_show_history(&options.parse(args)?.rest)
            }
            "status" => {
                let is_untracked =
                    |word: &&Word| !matches!(word.text.as_str(), "-uno" | "-uall" | "-unormal");
                let args: Vec<&str> = args
                    .iter()
                    .filter(is_untracked)
                    .map(|word| word.text.as_str())
                    .collect();
                let known = [
                    "-s",
                    "-b",
                    "-sb",
                    "-u",
                    "-v",
                    "-z",
                    "--short",
                    "--branch",
                    "--long",
                    "--porcelain",
                    "--porcelain=v1",
                    "--porcelain=v2",
                    "--ignored",
                    "--untracked-files",
                    "--untracked-files=no",
                    "--untracked-files=all",
                    "--untracked-files=normal",
                    "--show-stash",
                    "--ahead-behind",
                    "--",
                ];
                let is_fine = |arg: &&str| {
                    known.contains(arg) || !arg.starts_with('-') && self.inside(arg).is_some()
                };
                args.iter().all(is_fine).then_some(Effect::Reads)
            }
            "ls-files" => {
                let options = Options {
                    flags: "cdmosuvzt",
                    long: &[
                        "cached",
                        "deleted",
                        "modified",
                        "others",
                        "stage",
                        "exclude-standard",
                        "ignored",
                        "directory",
                        "full-name",
                    ],
                    ..Options::default()
                };
                let parsed = options.parse(args)?;
                self.are_inside(&parsed.rest).then_some(Effect::Reads)
            }
            "branch" => {
                let options = Options {
                    flags: "arv",
                    long: &[
                        "all",
                        "remotes",
                        "verbose",
                        "list",
                        "show-current",
                        "color",
                        "no-color",
                    ],
                    ..Options::default()
                };
                // With a name, it creates a branch.
                let parsed = options.parse(args)?;
                let only_lists = parsed.rest.is_empty() || parsed.has(&["list"]);
                only_lists.then_some(Effect::Reads)
            }
            _ => None,
        }
    }

    /// `rest` are files, and names of commits, which look the same.
    fn can_show_history(&self, rest: &[&str]) -> Option<Effect> {
        let is_fine = |arg: &&str| {
            let path = arg.rsplit_once(':').map_or(*arg, |(_, path)| path);
            self.inside(path).is_some() && self.inside(arg).is_some()
        };
        let is_fine = rest.iter().all(is_fine) && !changes::has_secrets_in_git(self.root);
        is_fine.then_some(Effect::Reads)
    }

    // What does more than showing something.

    fn create(&self, name: &str, args: &[Word]) -> Option<Effect> {
        let flags = match name {
            "mkdir" => "pv",
            "touch" => "",
            "cp" => "rRapvn",
            "mv" => "vn",
            _ => return None,
        };
        let options = Options {
            flags,
            ..Options::default()
        };
        let paths = options.parse(args)?.rest;
        let is_fine = match (name, paths.as_slice()) {
            ("mkdir" | "touch", [_, ..]) => paths.iter().all(|path| self.can_create(path)),
            ("cp" | "mv", [from, to]) => {
                let source = self.inside(from)?;
                let is_link = self.place.join(from).is_symlink();
                let target = self.inside(to)?;
                let target = if target.is_dir() {
                    target.join(source.file_name()?)
                } else {
                    target
                };
                source.exists()
                    && source != self.root
                    && !is_link
                    && !is_protected(source.strip_prefix(self.root).ok()?)
                    && !target.exists()
                    && !target.is_symlink()
                    && self.can_create(target.to_str()?)
            }
            _ => false,
        };
        is_fine.then_some(Effect::Creates)
    }

    fn can_create(&self, path: &str) -> bool {
        let Some(path) = self.inside(path) else {
            return false;
        };
        let inner = path.strip_prefix(self.root).unwrap_or(&path);
        !is_protected(inner) && !Tool::ALL.iter().any(|tool| tool.is_defined_by(inner))
    }

    /// Tests, builds and checks.
    fn develop(&self, name: &str, args: &[Word]) -> Option<Effect> {
        let (name, args) = match name {
            // It would download what is not there.
            "npx" => {
                let args = match args {
                    [first, rest @ ..] if first.text == "--no-install" || first.text == "--no" => {
                        rest
                    }
                    args => args,
                };
                let (tool, args) = args.split_first()?;
                let is_there = |folder: &Path| {
                    let program = folder.join("node_modules").join(".bin").join(&tool.text);
                    folder.starts_with(self.root) && program.exists()
                };
                let is_known = matches!(tool.text.as_str(), "tsc" | "eslint" | "prettier");
                if !is_known || !self.place.ancestors().any(is_there) {
                    return None;
                }
                (tool.text.as_str(), args)
            }
            name => (name, args),
        };
        let (tool, edits) = match name {
            "npm" | "pnpm" | "yarn" => (Tool::Node, script(name, args)?),
            "make" => {
                let is_jobs = |arg: &str| {
                    let jobs = arg.strip_prefix("-j");
                    jobs.is_some_and(|jobs| jobs.bytes().all(|b| b.is_ascii_digit()))
                };
                let args = args.iter().map(|word| word.text.as_str());
                let targets: Vec<&str> = args.filter(|arg| !is_jobs(arg) && *arg != "-s").collect();
                matches!(targets[..], ["test" | "build"]).then_some((Tool::Make, false))?
            }
            "cargo" => (Tool::Cargo, cargo(args)?),
            "go" => {
                let (command, args) = args.split_first()?;
                let is_known = matches!(command.text.as_str(), "test" | "build" | "vet");
                (is_known && self.go(args)).then_some((Tool::Go, false))?
            }
            "pytest" => {
                let options = Options {
                    flags: "vqxsl",
                    values: "kmr",
                    long: &["verbose", "quiet", "exitfirst", "lf", "ff", "last-failed"],
                    long_values: &["tb", "maxfail", "durations"],
                    ..Options::default()
                };
                let parsed = options.parse(args)?;
                let mut files = parsed.rest.iter();
                files
                    .all(|file| {
                        // It would read more options from there.
                        !file.starts_with('@')
                            && self
                                .inside(file.split("::").next().unwrap_or(file))
                                .is_some()
                    })
                    .then_some((Tool::Pytest, false))?
            }
            "tsc" => {
                let options = Options {
                    values: "p",
                    flags: "b",
                    long: &["noEmit", "pretty", "build", "strict", "skipLibCheck"],
                    long_values: &["project"],
                    ..Options::default()
                };
                let parsed = options.parse(args)?;
                let configs: Vec<&str> = parsed.all(&["p", "project"]).collect();
                // Another name for the settings would not be noticed when the team
                // changes them, and they say where to write.
                let is_project = |path: &&str| {
                    self.inside(path)
                        .is_some_and(|path| path.is_dir() || Tool::TypeScript.is_defined_by(&path))
                };
                let builds = parsed.has(&["b", "build"]);
                let is_source = |path: &&str| {
                    // It would read more options from there.
                    !path.starts_with('@') && (!builds || is_project(path))
                };
                let is_fine = self.are_inside(&parsed.rest)
                    && parsed.rest.iter().all(is_source)
                    && configs.iter().all(is_project);
                is_fine.then_some((Tool::TypeScript, false))?
            }
            "eslint" => {
                let options = Options {
                    long: &["fix", "quiet"],
                    long_values: &["max-warnings", "ext"],
                    ..Options::default()
                };
                let parsed = options.parse(args)?;
                let is_fine = self.are_inside(&parsed.rest);
                is_fine.then_some((Tool::EsLint, parsed.has(&["fix"])))?
            }
            "prettier" => {
                let options = Options {
                    flags: "cwlu",
                    long: &["check", "write", "list-different", "ignore-unknown"],
                    ..Options::default()
                };
                let parsed = options.parse(args)?;
                let is_fine = self.are_inside(&parsed.rest);
                is_fine.then_some((Tool::Prettier, parsed.has(&["w", "write"])))?
            }
            _ => return None,
        };
        // The team could have written there what to run instead.
        self.is_unchanged(tool).then_some(Effect::Runs { edits })
    }

    fn go(&self, args: &[Word]) -> bool {
        const ALONE: [&str; 6] = ["-v", "-race", "-cover", "-short", "-failfast", "-json"];
        const WITH_VALUE: [&str; 4] = ["-run", "-count", "-timeout", "-bench"];
        let mut args = args.iter().map(|word| word.text.as_str());
        while let Some(arg) = args.next() {
            let name = arg.split_once('=').map_or(arg, |(name, _)| name);
            let is_fine = if WITH_VALUE.contains(&name) {
                name != arg || args.next().is_some()
            } else {
                ALONE.contains(&arg) || !arg.starts_with('-') && self.inside(arg).is_some()
            };
            if !is_fine {
                return false;
            }
        }
        true
    }

    /// Whether the files that define what a tool does are as they were before
    /// the team began to work.
    fn is_unchanged(&self, tool: Tool) -> bool {
        let Some(before) = self.before else {
            return false;
        };
        let is_it = |path: &Path| tool.is_defined_by(path);
        // Git may ignore some of them, so look at those that count here.
        let is_known = |folder: &Path| {
            let Ok(entries) = fs::read_dir(folder) else {
                return false;
            };
            entries.flatten().all(|entry| {
                let path = entry.path();
                let inner = path.strip_prefix(self.root).unwrap_or(&path);
                !is_it(inner) || before.knows(inner)
            })
        };
        let mut folders = self.place.ancestors();
        folders
            .by_ref()
            .take_while(|folder| folder.starts_with(self.root))
            .all(is_known)
            && !before.has_changed(self.folder, is_it)
    }
}

/// `path` is relative to the folder.
fn is_protected(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str();
        PROTECTED
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
    })
}

/// Whether a file, or a folder around it, probably contains passwords or keys. `path` is
/// relative to the folder.
fn has_secret_name(path: &Path) -> bool {
    path.iter().any(|name| is_secret(Path::new(name)))
}

/// Where a path leads, even if nothing is there.
fn normal(path: &Path) -> PathBuf {
    if let Some(real) = resolve(path) {
        return real;
    }
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            part => normal.push(part),
        }
        // From here on, `..` leads somewhere else.
        if let Ok(real) = normal.canonicalize() {
            normal = real;
        }
    }
    normal
}

/// The path without links and `..`. What does not exist yet keeps its name.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    if let Ok(real) = path.canonicalize() {
        return Some(real);
    }
    // A link that leads nowhere can still be written through.
    if path.is_symlink() {
        return None;
    }
    let name = path.file_name()?;
    // Without this, `..` behind something that does not exist would count.
    if !matches!(path.components().next_back(), Some(Component::Normal(_))) {
        return None;
    }
    Some(resolve(path.parent()?)?.join(name))
}

fn is_version(name: &str, args: &[Word]) -> bool {
    let [arg] = args else {
        return false;
    };
    // Not pnpm and yarn, because a project can bring its own.
    let short = match name {
        "node" | "npm" | "deno" | "bun" | "tsc" | "php" | "make" => "-v",
        "python" | "python3" | "pip" | "pip3" | "cargo" | "rustc" | "rustup" => "-V",
        "go" => return arg.text == "version",
        "git" | "gcc" | "g++" | "clang" | "cmake" | "java" | "javac" | "ruby" | "rustfmt"
        | "composer" | "docker" => "--version",
        _ => return false,
    };
    arg.text == "--version" || arg.text == short
}

/// A script of a project in JavaScript. Tells whether it changes the sources.
fn script(program: &str, args: &[Word]) -> Option<bool> {
    let mut args = args
        .iter()
        .map(|word| word.text.as_str())
        .filter(|arg| !matches!(*arg, "--silent" | "-s" | "--if-present"));
    let name = match args.next()? {
        "run" => args.next()?,
        "test" => "test",
        // Only these know the scripts as commands of their own.
        name if program != "npm" => name,
        _ => return None,
    };
    let is_known = matches!(
        name,
        "test" | "build" | "lint" | "check" | "typecheck" | "format"
    );
    // Nobody knows what the script would do with more.
    (is_known && args.next().is_none()).then_some(name == "format")
}

/// Tells whether it changes the sources.
fn cargo(args: &[Word]) -> Option<bool> {
    let (command, args) = args.split_first()?;
    let command = command.text.as_str();
    if !matches!(command, "test" | "build" | "check" | "clippy" | "fmt") {
        return None;
    }
    let end = args.iter().position(|word| word.text == "--");
    let (args, more) = args.split_at(end.unwrap_or(args.len()));
    let options = Options {
        flags: "qvr",
        values: "pFj",
        long: &[
            "release",
            "all",
            "workspace",
            "all-targets",
            "all-features",
            "no-default-features",
            "locked",
            "offline",
            "frozen",
            "lib",
            "bins",
            "tests",
            "examples",
            "doc",
            "quiet",
            "verbose",
            "check",
            "no-run",
            "no-fail-fast",
        ],
        long_values: &[
            "package", "test", "bin", "example", "features", "jobs", "exclude",
        ],
        ..Options::default()
    };
    let parsed = options.parse(args)?;
    // Names of tests.
    let is_name = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_:-".contains(c))
    };
    let mut more = more.iter().skip(1).map(|word| word.text.as_str());
    let only_checks = parsed.has(&["check"]) || more.clone().any(|arg| arg == "--check");
    let is_fine = match command {
        "fmt" => parsed.rest.is_empty() && more.all(|arg| arg == "--check"),
        "clippy" => {
            // For example `-D warnings`.
            parsed.rest.is_empty()
                && more.all(|arg| {
                    matches!(arg, "-D" | "-W" | "-A") || is_name(arg) && !arg.starts_with('-')
                })
        }
        "test" => {
            let known = [
                "--nocapture",
                "--ignored",
                "--include-ignored",
                "--exact",
                "--list",
            ];
            parsed.rest.iter().all(|arg| is_name(arg))
                && more.all(|arg| known.contains(&arg) || is_name(arg) && !arg.starts_with('-'))
        }
        _ => parsed.rest.is_empty() && more.next().is_none(),
    };
    is_fine.then_some(command == "fmt" && !only_checks)
}

/// Runs what a project says.
#[derive(Clone, Copy, Debug)]
enum Tool {
    Node,
    Cargo,
    Go,
    Make,
    Pytest,
    TypeScript,
    EsLint,
    Prettier,
}

impl Tool {
    const ALL: [Self; 8] = [
        Self::Node,
        Self::Cargo,
        Self::Go,
        Self::Make,
        Self::Pytest,
        Self::TypeScript,
        Self::EsLint,
        Self::Prettier,
    ];

    fn of(program: &str) -> Option<Self> {
        Some(match program {
            "npm" | "pnpm" | "yarn" => Self::Node,
            "cargo" => Self::Cargo,
            "go" => Self::Go,
            "make" => Self::Make,
            "pytest" => Self::Pytest,
            "tsc" => Self::TypeScript,
            "eslint" => Self::EsLint,
            "prettier" => Self::Prettier,
            _ => return None,
        })
    }

    /// Whether this file says what the tool runs. The code that it then runs may
    /// well be from the team.
    fn is_defined_by(self, path: &Path) -> bool {
        let Some(name) = path.file_name() else {
            return false;
        };
        let name = name.to_string_lossy().to_lowercase();
        let is_in = |folder: &str| {
            let parent = path.parent().and_then(Path::file_name);
            parent.is_some_and(|parent| parent.eq_ignore_ascii_case(folder))
        };
        let starts = |starts: &[&str]| starts.iter().any(|start| name.starts_with(start));
        match self {
            Self::Node => {
                matches!(name.as_str(), "package.json" | "pnpm-workspace.yaml")
                    || starts(&[".npmrc", ".yarnrc", ".pnpmfile"])
            }
            Self::Cargo => {
                name == "cargo.toml"
                    || starts(&["rust-toolchain"])
                    || is_in(".cargo") && starts(&["config"])
            }
            Self::Go => matches!(name.as_str(), "go.mod" | "go.work"),
            Self::Make => {
                matches!(name.as_str(), "makefile" | "gnumakefile") || name.ends_with(".mk")
            }
            Self::Pytest => matches!(
                name.as_str(),
                "pytest.ini" | ".pytest.ini" | "pyproject.toml" | "setup.cfg" | "tox.ini"
            ),
            Self::TypeScript => name.starts_with("tsconfig") && name.ends_with(".json"),
            // Both also read their settings from there.
            Self::EsLint => name == "package.json" || starts(&["eslint.config.", ".eslintrc"]),
            Self::Prettier => {
                name == "package.json" || starts(&["prettier.config.", ".prettierrc"])
            }
        }
    }
}

// For what is refused without a question. There, only what is known to be forbidden counts.

/// Everything in a command that could be a path.
fn places_in(command: &str) -> Vec<String> {
    let words = test_command::simple_commands(command).into_iter().flatten();
    let is_end = |c: char| c.is_whitespace() || "'\"`=;,&|()<>{}".contains(c);
    // On Windows, a colon can also belong to the path, as in `D:\docs`.
    let whole = command.split(is_end);
    let rough = whole.chain(command.split(move |c: char| c == ':' || is_end(c)));
    let mut places: Vec<String> = Vec::new();
    let home = env::home_dir().map(|home| home.display().to_string());
    for word in words.chain(rough.map(str::to_owned)) {
        let mut place = word;
        if let Some(home) = &home {
            for name in ["$HOME", "${HOME}", "%USERPROFILE%", "$env:USERPROFILE"] {
                place = place.replace(name, home);
            }
            let inner = place.strip_prefix('~');
            if inner.is_some_and(|inner| inner.is_empty() || inner.starts_with(is_separator)) {
                place.replace_range(..1, home);
            }
        }
        if !place.is_empty() && !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

/// Whether it does nothing but showing files, as far as that is known.
fn only_reads(command: &str) -> bool {
    const READERS: &[&str] = &[
        "cat", "head", "tail", "less", "more", "ls", "grep", "egrep", "fgrep", "rg", "wc", "diff",
        "stat", "file", "cut", "du", "cd", "pwd", "echo",
    ];
    let programs = programs(command);
    !redirects(command)
        && !command.contains(['`', '$'])
        && !programs.is_empty()
        && programs
            .iter()
            .all(|words| READERS.contains(&words[0].as_str()))
}

fn changes_files(command: &str) -> bool {
    if commands_in(command)
        .iter()
        .any(|inner| changes_files(inner))
    {
        return true;
    }
    const WRITERS: &[&str] = &[
        "rm",
        "rmdir",
        "mv",
        "cp",
        "touch",
        "mkdir",
        "ln",
        "tee",
        "dd",
        "truncate",
        "install",
        "chmod",
        "chown",
        "shred",
        "unlink",
        "patch",
        "del",
        "erase",
        "copy",
        "move",
        "ren",
        "rename",
        "set-content",
        "add-content",
        "out-file",
        "new-item",
        "remove-item",
        "move-item",
        "copy-item",
    ];
    const GIT: &[&str] = &[
        "checkout",
        "restore",
        "reset",
        "clean",
        "apply",
        "am",
        "merge",
        "pull",
        "rebase",
        "stash",
        "switch",
        "rm",
        "mv",
        "cherry-pick",
        "revert",
    ];
    redirects(command)
        || programs(command).iter().any(|words| {
            let has = |start: &str| words[1..].iter().any(|word| word.starts_with(start));
            match words[0].as_str() {
                "sed" | "perl" => has("-i") || has("--in-place"),
                "git" => words[1..].iter().any(|word| GIT.contains(&word.as_str())),
                "find" => has("-delete") || has("-exec") || has("-fprint"),
                name => WRITERS.contains(&name),
            }
        })
}

fn shows_files(command: &str) -> bool {
    if commands_in(command).iter().any(|inner| shows_files(inner)) {
        return true;
    }
    const READERS: &[&str] = &[
        "cat",
        "head",
        "tail",
        "less",
        "more",
        "ls",
        "tree",
        "find",
        "grep",
        "egrep",
        "fgrep",
        "rg",
        "sed",
        "awk",
        "sort",
        "uniq",
        "cut",
        "diff",
        "wc",
        "strings",
        "xxd",
        "od",
        "hexdump",
        "git",
        "type",
        "dir",
        "get-content",
        "get-childitem",
        "select-string",
        "bat",
        "jq",
    ];
    programs(command)
        .iter()
        .any(|words| READERS.contains(&words[0].as_str()))
}

/// Whether the output goes to a file.
fn redirects(command: &str) -> bool {
    let mut quote = None;
    let chars: Vec<char> = command.chars().collect();
    for (index, &char) in chars.iter().enumerate() {
        match (quote, char) {
            (Some(open), char) if char == open => quote = None,
            (None, '\'' | '"') => quote = Some(char),
            (None, '>') => {
                let rest: String = chars[index + 1..].iter().collect();
                let target = rest.trim_start_matches(['>', '|']).trim_start();
                if !target.starts_with('&') && !target.starts_with("/dev/null") {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// The simple commands in a command line, without what only starts them.
/// What a shell in a command runs, as in `sh -c "rm x"`.
fn commands_in(command: &str) -> Vec<String> {
    const SHELLS: &[&str] = &[
        "sh",
        "bash",
        "zsh",
        "dash",
        "fish",
        "ksh",
        "eval",
        "cmd",
        "powershell",
        "pwsh",
    ];
    let shells = programs(command)
        .into_iter()
        .filter(|words| SHELLS.contains(&words[0].as_str()));
    // One word has no arguments, so it is a file or an option.
    let inner = shells.flat_map(|words| words.into_iter().skip(1));
    inner
        .filter(|word| word.contains(char::is_whitespace))
        .collect()
}

fn programs(command: &str) -> Vec<Vec<String>> {
    const STARTERS: &[&str] = &[
        "sudo", "doas", "env", "command", "builtin", "exec", "time", "nice", "nohup", "xargs",
        "timeout", "setsid", "then", "do", "else", "!", "{",
    ];
    let name = |word: &str| {
        let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
        name.trim_end_matches(".exe").to_lowercase()
    };
    let parts = test_command::simple_commands(command).into_iter();
    let parts = parts.filter_map(|mut words| {
        let mut is_started = false;
        let first = words.iter().position(|word| {
            if STARTERS.contains(&name(word).as_str()) {
                is_started = true;
                return false;
            }
            // Options and values of the starter, and variables.
            let is_number = word.starts_with(|c: char| c.is_ascii_digit());
            !(word.contains('=') || is_started && (word.starts_with('-') || is_number))
        })?;
        words.drain(..first);
        words[0] = name(&words[0]);
        Some(words)
    });
    parts.collect()
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod tests;
