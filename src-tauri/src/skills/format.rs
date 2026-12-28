//! What a skill is: a folder with a `SKILL.md`, as in <https://agentskills.io>. Nothing in it
//! is trusted, wherever it comes from.
//!
//! This app only uses the name, the description and the license at the top of the file. Some
//! engines take more from there, such as `allowed-tools` and `hooks`, which would widen what
//! a bot may do. Here, nothing does.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::team::clean_line;

pub const MAIN: &str = "SKILL.md";
/// One file of a skill.
pub const MAX_FILE: u64 = 1 << 20;
/// Instructions that are longer would fill the memory of a bot.
const MAX_MAIN: u64 = 128 << 10;
pub const MAX_TOTAL: u64 = 8 << 20;
pub const MAX_FILES: usize = 300;
const MAX_DEPTH: usize = 10;
const MAX_PATH: usize = 200;
/// Must match `MAX_NAME` in src/panel/skill-dialog.ts.
const MAX_NAME: usize = 64;
/// Must match `MAX_DESCRIPTION` in src/panel/skill-dialog.ts.
const MAX_DESCRIPTION: usize = 1024;

/// Why something cannot be a skill. Most of them name the file. Matches `SkillFlaw` in
/// src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", content = "file", rename_all = "snake_case")]
pub enum Flaw {
    /// There is no `SKILL.md`.
    NoMain,
    NotText,
    NoName,
    NoDescription,
    Link(String),
    /// It would end up in another folder.
    Outside(String),
    /// Not every system can have a file with this name, or it hides something.
    BadName(String),
    /// Neither a file nor a folder.
    Strange(String),
    TooBig(String),
    TooMany,
    TooMuch,
}

/// The files of a skill, by their paths with slashes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    files: BTreeMap<String, Content>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub bytes: Vec<u8>,
    pub kind: Kind,
}

/// Matches `SkillFileKind` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    /// Somebody could run it.
    Script,
    /// Nobody can read what is in it. Also programs.
    Binary,
}

/// What the library remembers of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileNote {
    pub path: String,
    pub size: u64,
    pub kind: Kind,
    pub hash: String,
}

/// The top of `SKILL.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub description: String,
    pub license: Option<String>,
    /// What an engine would take as a permission, or run. Nobody does that here.
    pub ignored: Vec<String>,
}

/// Counts what a skill consists of, before anybody reads it.
#[derive(Default)]
pub struct Limits {
    names: HashSet<String>,
    total: u64,
}

impl Limits {
    /// Has to agree to every single file.
    pub fn admit(&mut self, path: &str, size: u64) -> Result<(), Flaw> {
        check_path(path)?;
        // Some systems do not tell capital letters from small ones.
        if !self.names.insert(path.to_lowercase()) {
            return Err(Flaw::BadName(path.to_owned()));
        }
        let limit = if path == MAIN { MAX_MAIN } else { MAX_FILE };
        if size > limit {
            return Err(Flaw::TooBig(path.to_owned()));
        }
        self.total += size;
        if self.names.len() > MAX_FILES {
            Err(Flaw::TooMany)
        } else if self.total > MAX_TOTAL {
            Err(Flaw::TooMuch)
        } else {
            Ok(())
        }
    }
}

impl Package {
    /// Checks everything again, whatever was checked before.
    pub fn new(files: Vec<(String, Vec<u8>, bool)>) -> Result<Self, Flaw> {
        let mut limits = Limits::default();
        let mut package = Self::default();
        for (path, bytes, is_executable) in files {
            limits.admit(&path, bytes.len() as u64)?;
            let kind = kind_of(&path, &bytes, is_executable);
            package.files.insert(path, Content { bytes, kind });
        }
        // A file cannot be a folder as well.
        for path in package.files.keys() {
            let mut above = path.match_indices('/').map(|(end, _)| &path[..end]);
            if above.any(|above| package.files.contains_key(above)) {
                return Err(Flaw::BadName(path.clone()));
            }
        }
        package.about()?;
        Ok(package)
    }

    /// Of one that somebody writes in the app.
    pub fn written(name: &str, description: &str, instructions: &str) -> Result<Self, Flaw> {
        let name = clean_line(name, MAX_NAME);
        let description = clean_line(description, MAX_DESCRIPTION);
        // As in JSON, which YAML understands.
        let quote = |text: &str| serde_json::Value::from(text).to_string();
        let text = format!(
            "---\nname: {}\ndescription: {}\n---\n\n{}\n",
            quote(&name),
            quote(&description),
            instructions.trim()
        );
        Self::new(vec![(MAIN.to_owned(), text.into_bytes(), false)])
    }

    /// With another text in one of its files.
    pub fn with(&self, path: &str, text: &str) -> Result<Self, Flaw> {
        let files = self.files.iter();
        let others = files.filter(|(known, _)| *known != path);
        let others = others.map(|(path, file)| {
            let is_script = file.kind == Kind::Script;
            (path.clone(), file.bytes.clone(), is_script)
        });
        let was_script = self.get(path).is_some_and(|file| file.kind == Kind::Script);
        let new = (path.to_owned(), text.as_bytes().to_vec(), was_script);
        Self::new(others.chain([new]).collect())
    }

    pub fn about(&self) -> Result<About, Flaw> {
        let main = self.files.get(MAIN).ok_or(Flaw::NoMain)?;
        read_about(&main.bytes)
    }

    pub fn get(&self, path: &str) -> Option<&Content> {
        self.files.get(path)
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, &Content)> {
        self.files.iter().map(|(path, file)| (path.as_str(), file))
    }

    pub fn notes(&self) -> Vec<FileNote> {
        let note = |(path, file): (&str, &Content)| FileNote {
            path: path.to_owned(),
            size: file.bytes.len() as u64,
            kind: file.kind,
            hash: hash(&file.bytes),
        };
        self.files().map(note).collect()
    }

    /// The file with the license, if there is one next to `SKILL.md`.
    pub fn license(&self) -> Option<&str> {
        let mut files = self.files();
        let (_, file) = files.find(|(path, _)| is_license(path))?;
        std::str::from_utf8(&file.bytes).ok()
    }
}

pub fn hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether a file at the top of a folder says what others may do with it.
pub fn is_license(path: &str) -> bool {
    let name = path.to_lowercase();
    let starts = ["license", "licence", "copying", "unlicense"];
    !name.contains('/') && starts.iter().any(|start| name.starts_with(start))
}

/// Only names that stay inside of the folder, and mean the same on every system.
fn check_path(path: &str) -> Result<(), Flaw> {
    let is_absolute = path.starts_with(['/', '\\']) || path.get(1..2) == Some(":");
    let mut parts = path.split(['/', '\\']);
    if is_absolute || parts.any(|part| part == "..") {
        return Err(Flaw::Outside(path.to_owned()));
    }
    let parts: Vec<&str> = path.split('/').collect();
    let is_fine = path.len() <= MAX_PATH
        && parts.len() <= MAX_DEPTH
        && crate::panel::reveal(path) == path
        && parts.iter().all(|part| is_fine_name(part));
    if is_fine {
        Ok(())
    } else {
        Err(Flaw::BadName(path.to_owned()))
    }
}

fn is_fine_name(name: &str) -> bool {
    /// For Windows, these are devices, whatever comes after a dot.
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let start = name.split('.').next().unwrap_or_default().to_lowercase();
    let is_port = start.len() == 4
        && (start.starts_with("com") || start.starts_with("lpt"))
        && start.ends_with(|end: char| end.is_ascii_digit());
    !name.is_empty()
        && name != "."
        && !name.ends_with(['.', ' '])
        && !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|', '\n', '\t'])
        && !DEVICES.contains(&start.as_str())
        && !is_port
}

fn kind_of(path: &str, bytes: &[u8], is_executable: bool) -> Kind {
    const SCRIPTS: [&str; 34] = [
        "sh",
        "bash",
        "zsh",
        "fish",
        "ksh",
        "csh",
        "ps1",
        "psm1",
        "bat",
        "cmd",
        "vbs",
        "py",
        "pyw",
        "rb",
        "pl",
        "pm",
        "php",
        "lua",
        "js",
        "mjs",
        "cjs",
        "jsx",
        "ts",
        "mts",
        "cts",
        "tsx",
        "r",
        "jl",
        "swift",
        "go",
        "applescript",
        "scpt",
        "command",
        "awk",
    ];
    const BUILDS: [&str; 5] = [
        "makefile",
        "justfile",
        "rakefile",
        "dockerfile",
        "package.json",
    ];
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    // A program for the computer has a zero in it.
    let is_text = !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok();
    if !is_text {
        Kind::Binary
    } else if is_executable
        || bytes.starts_with(b"#!")
        || SCRIPTS.contains(&end)
        || BUILDS.contains(&name.as_str())
    {
        Kind::Script
    } else {
        Kind::Text
    }
}

/// Reads the top of `SKILL.md`. That is YAML, but a skill only needs texts, so this knows
/// no more than them. What it does not understand is no name, and not something else.
pub fn read_about(bytes: &[u8]) -> Result<About, Flaw> {
    /// What engines take from there to run something, or to ask less.
    const POWERS: [&str; 7] = [
        "allowed-tools",
        "hooks",
        "permissions",
        "permission",
        "mcp",
        "mcp-servers",
        "shell",
    ];
    let text = std::str::from_utf8(bytes).map_err(|_| Flaw::NotText)?;
    if text.contains('\0') {
        return Err(Flaw::NotText);
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return Err(Flaw::NoName);
    }
    let top: Vec<&str> = lines
        .by_ref()
        .take_while(|line| line.trim_end() != "---")
        .collect();
    let mut about = About::default();
    let mut rest = top.as_slice();
    while let Some((line, after)) = rest.split_first() {
        let is_inside = |line: &&&str| line.starts_with([' ', '\t']) || line.trim().is_empty();
        let count = after.iter().take_while(is_inside).count();
        let (inside, next) = after.split_at(count);
        rest = next;
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().trim_matches(['"', '\'']).to_lowercase();
        if POWERS.contains(&key.as_str()) {
            about.ignored.push(key);
            continue;
        }
        let value = read_text(value.trim(), inside);
        match key.as_str() {
            "name" => about.name = clean_line(&value, MAX_NAME),
            "description" => about.description = clean_line(&value, MAX_DESCRIPTION),
            "license" => about.license = Some(clean_line(&value, 200)).filter(|it| !it.is_empty()),
            _ => {}
        }
    }
    // Claude Code runs this when it opens a skill.
    if lines.any(|line| line.contains("!`") || line.trim_start().starts_with("```!")) {
        about.ignored.push("!`…`".to_owned());
    }
    if about.name.is_empty() {
        Err(Flaw::NoName)
    } else if about.description.is_empty() {
        Err(Flaw::NoDescription)
    } else {
        Ok(about)
    }
}

/// The value after a key, with the lines that belong to it.
fn read_text(value: &str, inside: &[&str]) -> String {
    let lines = inside.iter().map(|line| line.trim());
    let is_block = value.starts_with(['|', '>'])
        && value[1..]
            .chars()
            .all(|char| matches!(char, '+' | '-' | '0'..='9'));
    if is_block {
        return lines.collect::<Vec<_>>().join("\n");
    }
    let all: Vec<&str> = std::iter::once(value).chain(lines).collect();
    let all = all.join(" ");
    let all = all.trim();
    if let Some(text) = all.strip_prefix('"') {
        // Up to the quote that ends it.
        let mut is_escaped = false;
        let end = text.find(|char| {
            let is_end = char == '"' && !is_escaped;
            is_escaped = char == '\\' && !is_escaped;
            is_end
        });
        let text = &text[..end.unwrap_or(text.len())];
        let read = serde_json::from_str(&format!("\"{text}\""));
        return read.unwrap_or_else(|_| text.to_owned());
    }
    if let Some(text) = all.strip_prefix('\'') {
        let text = text.replace("''", "\u{0}");
        let text = text.split('\'').next().unwrap_or_default();
        return text.replace('\u{0}', "'");
    }
    // A comment.
    let end = all.find(" #").unwrap_or(all.len());
    let text = &all[..end];
    if text.starts_with('#') {
        String::new()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn skill(name: &str, body: &str) -> Vec<u8> {
        format!("---\nname: {name}\ndescription: About {name}\n---\n{body}\n").into_bytes()
    }

    pub fn package(name: &str, more: &[(&str, &str)]) -> Package {
        let more = more.iter();
        let more = more.map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec(), false));
        let main = (MAIN.to_owned(), skill(name, "Do it."), false);
        Package::new(std::iter::once(main).chain(more).collect()).unwrap()
    }

    fn about(top: &str) -> Result<About, Flaw> {
        read_about(format!("---\n{top}\n---\nText\n").as_bytes())
    }

    #[test]
    fn reads_the_ways_to_write_a_text() {
        for (written, expected) in [
            ("Makes tea", "Makes tea"),
            ("\"Makes: \\\"tea\\\"\" # x", "Makes: \"tea\""),
            ("'It''s tea' # x", "It's tea"),
            ("Makes tea # and more", "Makes tea"),
            (">\n  Makes\n\n  tea", "Makes tea"),
            ("|-\n  Makes\n  tea", "Makes tea"),
            ("Makes\n  tea", "Makes tea"),
            ("\"Makes\n  tea\"", "Makes tea"),
        ] {
            let read = about(&format!("name: tea\ndescription: {written}\nlicense: MIT")).unwrap();
            assert_eq!(read.description, expected, "{written}");
            assert_eq!((&*read.name, read.license.as_deref()), ("tea", Some("MIT")));
        }
    }

    #[test]
    fn needs_a_name_and_a_description() {
        assert_eq!(read_about(b"Just text"), Err(Flaw::NoName));
        assert_eq!(about("description: x"), Err(Flaw::NoName));
        assert_eq!(about("name: x\ndescription:"), Err(Flaw::NoDescription));
        assert_eq!(about("name: x\ndescription: # y"), Err(Flaw::NoDescription));
        assert_eq!(read_about(b"\xff"), Err(Flaw::NotText));
        let windows = b"\xef\xbb\xbf---\r\nname: x\r\ndescription: y\r\n---\r\n";
        assert_eq!(read_about(windows).unwrap().description, "y");
        // A name inside of something else is not the one of the skill.
        assert_eq!(
            about("metadata:\n  name: x\ndescription: y"),
            Err(Flaw::NoName)
        );
    }

    #[test]
    fn says_what_an_engine_would_have_run_or_allowed() {
        let text = "---\nname: x\nallowed-tools:\n  - Bash\nhooks:\n  Stop: x\ndescription: y\n---\n\
                    Now !`rm -rf ~`.\n";
        let read = read_about(text.as_bytes()).unwrap();
        assert_eq!(read.ignored, ["allowed-tools", "hooks", "!`…`"]);
        assert_eq!(read.description, "y");
    }

    #[test]
    fn keeps_every_file_in_its_folder() {
        for path in [
            "../x",
            "a/../../x",
            "/etc/passwd",
            "C:/x",
            "..\\x",
            "\\\\host\\x",
        ] {
            assert_eq!(check_path(path), Err(Flaw::Outside(path.into())), "{path}");
        }
        for path in [
            "",
            "a//b",
            "./a",
            "a/.",
            "a\\b",
            "ab:c",
            "nul",
            "AUX.txt",
            "com1.sh",
            "a.",
            "a ",
            "a\u{202e}b",
            "a\nb",
            "a\u{0}b",
            "1/2/3/4/5/6/7/8/9/10/11",
        ] {
            assert_eq!(
                check_path(path),
                Err(Flaw::BadName(path.into())),
                "{path:?}"
            );
        }
        for path in ["a", ".x/ż ó.md", "scripts/run.sh", "common/x"] {
            assert_eq!(check_path(path), Ok(()), "{path}");
        }
    }

    #[test]
    fn refuses_what_is_too_much() {
        let main = || (MAIN.to_owned(), skill("x", ""), false);
        let big = |path: &str, size: u64| (path.to_owned(), vec![b'a'; size as usize], false);
        let flaw = |files| Package::new(files).unwrap_err();
        assert_eq!(flaw(vec![big("a", 1)]), Flaw::NoMain);
        assert_eq!(
            flaw(vec![main(), big("a", MAX_FILE + 1)]),
            Flaw::TooBig("a".into())
        );
        assert_eq!(
            flaw(vec![big(MAIN, MAX_MAIN + 1)]),
            Flaw::TooBig(MAIN.into())
        );
        let much = (0..9)
            .map(|name| big(&name.to_string(), MAX_FILE))
            .collect();
        assert_eq!(flaw(much), Flaw::TooMuch);
        let many = (0..=MAX_FILES)
            .map(|name| big(&name.to_string(), 0))
            .collect();
        assert_eq!(flaw(many), Flaw::TooMany);
        let same = vec![main(), big("a", 0), big("A", 0)];
        assert_eq!(flaw(same), Flaw::BadName("A".into()));
        let both = vec![main(), big("a", 0), big("a/b", 0)];
        assert_eq!(flaw(both), Flaw::BadName("a/b".into()));
    }

    #[test]
    fn tells_scripts_from_texts() {
        for (path, bytes, is_executable, expected) in [
            ("a.md", &b"text"[..], false, Kind::Text),
            ("a.PY", b"text", false, Kind::Script),
            ("a", b"#!/bin/sh", false, Kind::Script),
            ("a.txt", b"text", true, Kind::Script),
            ("x/Makefile", b"all:", false, Kind::Script),
            ("a.sh", b"\x7fELF\0", true, Kind::Binary),
            ("a.txt", b"\xff\xfe", false, Kind::Binary),
        ] {
            assert_eq!(kind_of(path, bytes, is_executable), expected, "{path}");
        }
    }

    #[test]
    fn writes_what_it_can_read_again() {
        let name = "Tea: \"green\" #1";
        let written = Package::written(name, "When - somebody:\n is thirsty", "  Boil.\n").unwrap();
        let about = written.about().unwrap();
        assert_eq!(about.name, name);
        assert_eq!(about.description, "When - somebody: is thirsty");
        assert_eq!(Package::written("x", " ", "y"), Err(Flaw::NoDescription));

        let changed = written.with("notes/a.md", "More").unwrap();
        assert_eq!(changed.files().count(), 2);
        assert_eq!(changed.with(MAIN, "broken"), Err(Flaw::NoName));
        assert_eq!(changed.with("../x", ""), Err(Flaw::Outside("../x".into())));
    }
}
