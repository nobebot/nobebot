//! What has changed in the folder since the team began to work.
//!
//! The engines do not tell: commands report no files, and neither do all tools
//! that write. So the app remembers the folder before the first message, and
//! compares. The copy is only in memory, and files with secrets are never read.
//! What of it the bots have done is in `undo`.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, Metadata, Permissions},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use similar::{ChangeTag, TextDiff};

use super::{chat::reveal, folder};

/// Bigger files are watched, but not remembered.
const MAX_FILE: u64 = 512 * 1024;
/// How much text is remembered in total.
const MAX_TEXT: u64 = 64 * 1024 * 1024;
/// How much of everything else. Without a copy, it can only be compared.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// The clock of some file systems is this coarse, so a file can change again
/// without looking newer.
const CLOCK: Duration = Duration::from_millis(100);
const MAX_FILES: usize = 20_000;
/// After this, the rest of the folder is left out.
const MAX_TIME: Duration = Duration::from_secs(10);
/// How long to look for secrets before a command, or for the files of a project.
const SEARCH_TIME: Duration = Duration::from_secs(1);
/// How many lines the panel shows of one file.
const MAX_LINES: usize = 2_000;
/// How long to look for the best way to show the difference.
const DIFF_TIME: Duration = Duration::from_millis(500);
/// How many lines around a change are shown.
const CONTEXT: usize = 3;
/// These are made by tools and can be huge. Only used without git, which knows
/// better what belongs to the project.
const MADE_BY_TOOLS: [&str; 12] = [
    "node_modules",
    "target",
    "venv",
    ".venv",
    "__pycache__",
    ".cache",
    ".next",
    ".gradle",
    ".mypy_cache",
    ".pytest_cache",
    ".tox",
    ".turbo",
];

/// The folder as it was at some time.
#[derive(Clone, Debug)]
pub struct Snapshot {
    files: BTreeMap<PathBuf, File>,
    /// What was there, but is not in `files`: ignored by git, made by tools, or
    /// no regular file.
    left_out: BTreeSet<PathBuf>,
    /// The paths of `files` in small letters. Windows and macOS do not tell
    /// `a.txt` from `A.txt`, so a file with a new name can be an old one.
    names: HashSet<String>,
    taken: SystemTime,
    /// The folder is too big, so some files are missing.
    is_partial: bool,
}

#[derive(Clone, Debug)]
pub struct File {
    modified: Option<SystemTime>,
    size: u64,
    content: Content,
    permissions: Permissions,
}

#[derive(Clone, Debug)]
enum Content {
    Text(Arc<str>),
    Binary {
        hash: [u8; 32],
        /// Missing if there was no room for a copy.
        bytes: Option<Arc<[u8]>>,
    },
    TooBig,
    Secret,
    /// For example because the user may not read it.
    Unreadable,
}

/// Why there is no copy of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCopy {
    TooBig,
    Secret,
    Unreadable,
}

impl File {
    /// `None` if there is no regular file. Links are not followed.
    pub fn look(folder: &Path, path: &Path) -> Option<Self> {
        let metadata = regular_file(&folder.join(path))?;
        let content = read(folder, path, metadata.len());
        Some(Self::new(&metadata, content))
    }

    fn new(metadata: &Metadata, content: Content) -> Self {
        Self {
            modified: metadata.modified().ok(),
            size: metadata.len(),
            content,
            permissions: metadata.permissions(),
        }
    }

    /// Whether nothing was written in between. Compares the content, if it is
    /// known.
    pub fn is_same(&self, other: &Self) -> bool {
        match (&self.content, &other.content) {
            (Content::Text(one), Content::Text(other)) => one == other,
            (Content::Binary { hash: one, .. }, Content::Binary { hash: other, .. }) => {
                one == other
            }
            _ => self.looks_same(other),
        }
    }

    fn looks_same(&self, other: &Self) -> bool {
        self.size == other.size && self.modified.is_some() && self.modified == other.modified
    }

    /// What was in it.
    pub fn copy(&self) -> Result<&[u8], NoCopy> {
        match &self.content {
            Content::Text(text) => Ok(text.as_bytes()),
            Content::Binary { bytes, .. } => bytes.as_deref().ok_or(NoCopy::TooBig),
            Content::TooBig => Err(NoCopy::TooBig),
            Content::Secret => Err(NoCopy::Secret),
            Content::Unreadable => Err(NoCopy::Unreadable),
        }
    }

    pub fn permissions(&self) -> &Permissions {
        &self.permissions
    }
}

/// The same for files that may not be there.
pub fn is_same(one: Option<&File>, other: Option<&File>) -> bool {
    match (one, other) {
        (None, None) => true,
        (Some(one), Some(other)) => one.is_same(other),
        _ => false,
    }
}

/// A file that is not as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Relative to the folder.
    pub path: PathBuf,
    pub kind: ChangeKind,
    pub lines: Lines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Changed,
    Removed,
}

/// How many lines have changed, or why nobody knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lines {
    Counted { added: usize, removed: usize },
    Binary,
    TooBig,
    Secret,
    Unreadable,
}

/// What the panel shows of one file.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Diff {
    pub hunks: Vec<Vec<Line>>,
    /// There is more than the panel shows.
    pub is_cut: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub kind: LineKind,
    /// Its number, counted from 1. A removed line has the one that it had.
    pub number: usize,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

impl Snapshot {
    /// Remembers everything in the folder. May take a few seconds.
    pub fn take(folder: &Path) -> Self {
        Self {
            files: BTreeMap::new(),
            left_out: BTreeSet::new(),
            names: HashSet::new(),
            taken: SystemTime::UNIX_EPOCH,
            is_partial: false,
        }
        .refresh(folder)
    }

    /// The folder as it is now. Only reads what looks different.
    pub fn refresh(&self, folder: &Path) -> Self {
        let taken = SystemTime::now();
        let end = Instant::now() + MAX_TIME;
        let mut listing = list(folder, end);
        // Somebody may have told git to ignore them since.
        listing.paths.extend(self.files.keys().cloned());
        listing.paths.sort();
        listing.paths.dedup();
        let (mut text_room, mut byte_room) = (MAX_TEXT, MAX_BYTES);
        let mut files = BTreeMap::new();
        for path in listing.paths {
            let Some(metadata) = regular_file(&folder.join(&path)) else {
                if folder.join(&path).symlink_metadata().is_ok() {
                    listing.left_out.insert(path);
                }
                continue;
            };
            let mut file = File::new(&metadata, Content::TooBig);
            let is_settled = |known: &&File| {
                let modified = known.modified.map(|time| time + CLOCK);
                known.looks_same(&file) && modified.is_some_and(|time| time < self.taken)
            };
            if let Some(known) = self.files.get(&path).filter(is_settled) {
                file.content = known.content.clone();
            } else if Instant::now() > end {
                listing.is_partial = true;
            } else {
                file.content = read(folder, &path, metadata.len());
            }
            let room = match &file.content {
                Content::Text(_) => Some(&mut text_room),
                Content::Binary { bytes: Some(_), .. } => Some(&mut byte_room),
                _ => None,
            };
            if let Some(room) = room {
                match (room.checked_sub(file.size), &mut file.content) {
                    (Some(rest), _) => *room = rest,
                    (None, Content::Binary { bytes, .. }) => *bytes = None,
                    (None, content) => *content = Content::TooBig,
                }
            }
            files.insert(path, file);
        }
        Self {
            names: files.keys().map(|path| small(path)).collect(),
            files,
            left_out: listing.left_out,
            taken,
            is_partial: listing.is_partial,
        }
    }

    pub fn is_partial(&self) -> bool {
        self.is_partial
    }

    pub fn get(&self, path: &Path) -> Option<&File> {
        self.files.get(path)
    }

    /// Whether the file was there.
    pub fn knows(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    fn left_out(&self, path: &Path) -> bool {
        path.ancestors().any(|place| self.left_out.contains(place))
    }

    /// Whether there was certainly nothing.
    pub fn was_absent(&self, path: &Path) -> bool {
        !self.is_partial && !self.names.contains(&small(path)) && !self.left_out(path)
    }

    /// Whether one of these files is different now.
    pub fn has_changed(&self, folder: &Path, is_it: impl Fn(&Path) -> bool) -> bool {
        let now = list(folder, Instant::now() + MAX_TIME);
        let paths = now.paths.iter().chain(self.files.keys());
        let mut paths = paths.filter(|path| is_it(path));
        // It is not known whether the others have changed.
        self.is_partial
            || now.is_partial
            || paths.any(|path| !is_same(self.get(path), File::look(folder, path).as_ref()))
    }

    /// The files that are different in the other one.
    pub fn differences<'a>(&'a self, now: &'a Self) -> impl Iterator<Item = &'a Path> {
        let paths: BTreeSet<&PathBuf> = self.files.keys().chain(now.files.keys()).collect();
        let paths = paths.into_iter().map(PathBuf::as_path);
        paths.filter(|path| !is_same(self.get(path), now.get(path)))
    }

    /// What is different in the other one, for the user.
    pub fn compare(&self, now: &Self) -> Vec<Change> {
        let changes = self.differences(now);
        changes
            .filter_map(|path| self.change(path, now.get(path)))
            .collect()
    }

    fn change(&self, path: &Path, now: Option<&File>) -> Option<Change> {
        let before = self.get(path);
        let kind = match (before, now) {
            (None, None) => return None,
            (None, Some(now)) => {
                // It may have been there before, but was left out.
                let is_new = now.modified.is_some_and(|time| time >= self.taken);
                let is_known = self.knows(path) || self.left_out(path);
                if is_known || self.is_partial && !is_new {
                    return None;
                }
                ChangeKind::Added
            }
            (Some(_), None) => ChangeKind::Removed,
            (Some(_), Some(_)) => ChangeKind::Changed,
        };
        let content = |file: Option<&'_ File>| file.map(|file| file.content.clone());
        let lines = match texts(content(before).as_ref(), content(now).as_ref()) {
            Ok((before, now)) => count(before, now),
            Err(why) => why,
        };
        Some(Change {
            path: path.to_owned(),
            kind,
            lines,
        })
    }

    /// The lines of one file that are different now. `None` if there is nothing
    /// to show, such as for a secret.
    pub fn diff(&self, folder: &Path, path: &Path) -> Option<Diff> {
        let before = self.files.get(path).map(|file| &file.content);
        let now = regular_file(&folder.join(path));
        let now = now.map(|metadata| read(folder, path, metadata.len()));
        let (before, now) = texts(before, now.as_ref()).ok()?;
        Some(show(before, now))
    }
}

/// Both versions as text. A file that is not there is empty.
fn texts<'a>(
    before: Option<&'a Content>,
    now: Option<&'a Content>,
) -> Result<(&'a str, &'a str), Lines> {
    let text = |content: Option<&'a Content>| match content {
        None => Ok(""),
        Some(Content::Text(text)) => Ok(&**text),
        Some(Content::Binary { .. }) => Err(Lines::Binary),
        Some(Content::TooBig) => Err(Lines::TooBig),
        Some(Content::Secret) => Err(Lines::Secret),
        Some(Content::Unreadable) => Err(Lines::Unreadable),
    };
    Ok((text(before)?, text(now)?))
}

fn compare<'a>(before: &'a str, now: &'a str) -> TextDiff<'a, 'a, str> {
    TextDiff::configure()
        .timeout(DIFF_TIME)
        .diff_lines(before, now)
}

/// What the user gets to see of the difference.
fn show(before: &str, now: &str) -> Diff {
    let diff = compare(before, now);
    let mut left = MAX_LINES;
    let mut is_cut = false;
    let mut hunks = Vec::new();
    for group in diff.grouped_ops(CONTEXT) {
        let mut lines = Vec::new();
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            if left == 0 {
                is_cut = true;
                break;
            }
            left -= 1;
            let (kind, index) = match change.tag() {
                ChangeTag::Equal => (LineKind::Same, change.new_index()),
                ChangeTag::Insert => (LineKind::Added, change.new_index()),
                ChangeTag::Delete => (LineKind::Removed, change.old_index()),
            };
            lines.push(Line {
                kind,
                number: index.map_or(0, |index| index + 1),
                text: reveal(change.value().trim_end_matches(['\n', '\r'])),
            });
        }
        if !lines.is_empty() {
            hunks.push(lines);
        }
    }
    Diff { hunks, is_cut }
}

fn count(before: &str, now: &str) -> Lines {
    let (mut added, mut removed) = (0, 0);
    for change in compare(before, now).iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    Lines::Counted { added, removed }
}

/// The lines that are different in two versions of a file. `None` if there is nothing to
/// show, for example because one of them is no text.
pub fn compare_versions(before: Option<Vec<u8>>, now: Option<Vec<u8>>) -> Option<Diff> {
    let content = |bytes: Vec<u8>| {
        if bytes.len() as u64 > MAX_FILE {
            Content::TooBig
        } else {
            Content::of(bytes)
        }
    };
    let (before, now) = (before.map(content), now.map(content));
    let (before, now) = texts(before.as_ref(), now.as_ref()).ok()?;
    Some(show(before, now))
}

/// Links are not followed, because they may lead out of the folder.
fn regular_file(path: &Path) -> Option<Metadata> {
    fs::symlink_metadata(path).ok().filter(Metadata::is_file)
}

fn read(folder: &Path, path: &Path, size: u64) -> Content {
    if is_secret(path) {
        return Content::Secret;
    }
    if size > MAX_FILE {
        return Content::TooBig;
    }
    let Ok(bytes) = fs::read(folder.join(path)) else {
        return Content::Unreadable;
    };
    Content::of(bytes)
}

impl Content {
    fn of(bytes: Vec<u8>) -> Self {
        match std::str::from_utf8(&bytes) {
            Ok(text) if !text.contains('\0') => Self::Text(text.into()),
            _ => Self::Binary {
                hash: Sha256::digest(&bytes).into(),
                bytes: Some(bytes.into()),
            },
        }
    }
}

/// Whether tools have probably made or downloaded it.
pub fn is_made_by_tools(path: &Path) -> bool {
    path.iter()
        .any(|name| MADE_BY_TOOLS.iter().any(|tool| name == *tool))
}

/// Whether a file probably contains passwords or keys.
pub fn is_secret(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy().to_lowercase();
    let is_example = [".example", ".sample", ".template"]
        .iter()
        .any(|end| name.ends_with(end));
    let ends = [
        ".env",
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".kdbx",
    ];
    let starts = [".env.", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    let names = [
        ".envrc",
        ".netrc",
        "_netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        ".pgpass",
        ".htpasswd",
    ];
    let stem = name.split('.').find(|part| !part.is_empty());
    !is_example
        && (ends.iter().any(|end| name.ends_with(end))
            || starts.iter().any(|start| name.starts_with(start))
            || names.contains(&name.as_str())
            || matches!(stem, Some("credentials" | "secrets" | "secret")))
}

/// Whether a program that reads everything in the folder would find a secret.
/// What tools have downloaded or made does not count.
pub fn has_secrets(folder: &Path, is_hidden_read: bool) -> bool {
    let end = Instant::now() + SEARCH_TIME;
    let (paths, _) = walk(folder, end);
    let is_partial = paths.len() > MAX_FILES || Instant::now() > end;
    let is_hidden = |path: &Path| {
        path.iter()
            .any(|name| name.to_string_lossy().starts_with('.'))
    };
    let is_found = |path: &PathBuf| {
        let is_read = is_hidden_read || !is_hidden(path);
        is_read && path.iter().any(|name| is_secret(Path::new(name)))
    };
    is_partial || paths.iter().any(is_found)
}

/// Whether a search that keeps to `.gitignore` would find a secret.
pub fn shows_secrets(folder: &Path) -> bool {
    if !folder::has_git(folder) {
        return has_secrets(folder, true);
    }
    let kinds = ["--cached", "--others"];
    let args = ["ls-files", "-z", "--exclude-standard", kinds[0], kinds[1]];
    folder::git(folder, &args).map_or(true, |output| {
        let paths = output.stdout.split(|byte| *byte == 0);
        let mut paths = paths.filter_map(path_from);
        let is_found = |path: PathBuf| path.iter().any(|name| is_secret(Path::new(name)));
        !output.status.success() || paths.any(is_found)
    })
}

/// Whether git would show one, because somebody has added it.
pub fn has_secrets_in_git(folder: &Path) -> bool {
    let output = folder::git(folder, &["ls-files", "-z", "--cached"]);
    output.map_or(true, |output| {
        let paths = output.stdout.split(|byte| *byte == 0);
        let mut paths = paths.filter_map(path_from);
        !output.status.success() || paths.any(|path| is_secret(&path))
    })
}

fn small(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// The files of the project, relative to the folder. There may be more in a huge one.
pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    list(folder, Instant::now() + SEARCH_TIME).paths
}

/// What is in the folder. All paths are relative to it.
struct Listing {
    /// All files that belong to the project. Some may be links or folders.
    paths: Vec<PathBuf>,
    left_out: BTreeSet<PathBuf>,
    is_partial: bool,
}

fn list(folder: &Path, end: Instant) -> Listing {
    let (mut paths, left_out) = list_with_git(folder).unwrap_or_else(|| walk(folder, end));
    paths.sort();
    paths.dedup();
    let is_partial = paths.len() > MAX_FILES || Instant::now() > end;
    paths.truncate(MAX_FILES);
    Listing {
        paths,
        left_out: left_out.into_iter().collect(),
        is_partial,
    }
}

/// The files of the project, and what does not belong to it.
fn list_with_git(folder: &Path) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    if !folder::has_git(folder) {
        return None;
    }
    let list = |args: &[&str]| {
        let args = [&["ls-files", "-z", "--exclude-standard"], args].concat();
        let output = folder::git(folder, &args).ok()?;
        let paths = output.stdout;
        let paths = paths.split(|byte| *byte == 0).filter(|p| !p.is_empty());
        let paths: Vec<PathBuf> = paths.filter_map(path_from).collect();
        output.status.success().then_some(paths)
    };
    let mut paths = list(&["--cached", "--others"])?;
    // Secrets are usually ignored, but the user wants to know about them.
    let ignored = list(&["--others", "--ignored", "--directory"])?;
    let (secrets, ignored) = ignored.into_iter().partition(|path| is_secret(path));
    paths.extend::<Vec<_>>(secrets);
    Some((paths, ignored))
}

#[cfg(unix)]
fn path_from(bytes: &[u8]) -> Option<PathBuf> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    Some(OsStr::from_bytes(bytes).into())
}

#[cfg(not(unix))]
fn path_from(bytes: &[u8]) -> Option<PathBuf> {
    // With the separator of the system, like those from the snapshot.
    let path = std::str::from_utf8(bytes).ok()?;
    Some(Path::new(path).components().collect())
}

/// The same without git.
fn walk(folder: &Path, end: Instant) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut paths = Vec::new();
    let mut left_out = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(inside) = folders.pop() {
        let Ok(entries) = fs::read_dir(folder.join(&inside)) else {
            continue;
        };
        for entry in entries.flatten() {
            // One more, to notice that there are too many.
            if paths.len() > MAX_FILES || Instant::now() > end {
                return (paths, left_out);
            }
            let name = entry.file_name();
            let path = inside.join(&name);
            // This does not follow links either.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if name == ".git" || MADE_BY_TOOLS.iter().any(|tool| name == *tool) {
                        left_out.push(path);
                    } else {
                        folders.push(path);
                    }
                }
                Ok(kind) if kind.is_file() => paths.push(path),
                _ => left_out.push(path),
            }
        }
    }
    (paths, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn write(dir: &TempDir, path: &str, content: impl AsRef<[u8]>) {
        let path = dir.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn changes(snapshot: &Snapshot, dir: &TempDir) -> Vec<(String, ChangeKind, Lines)> {
        let changes = snapshot.compare(&snapshot.refresh(&dir.0)).into_iter();
        changes
            .map(|change| {
                let path = change.path.to_str().unwrap().replace('\\', "/");
                (path, change.kind, change.lines)
            })
            .collect()
    }

    fn counted(added: usize, removed: usize) -> Lines {
        Lines::Counted { added, removed }
    }

    #[test]
    fn finds_what_changed_with_and_without_git() {
        for with_git in [true, false] {
            let dir = TempDir::new();
            if with_git {
                dir.git_init();
                write(&dir, ".gitignore", "node_modules/\n");
            }
            write(&dir, "src/a.txt", "one\ntwo\nthree\n");
            write(&dir, "gone.txt", "x\n");
            write(&dir, "same.txt", "same\n");
            write(&dir, "picture.png", [0, 1, 2]);
            write(&dir, "node_modules/x.js", "1");
            let snapshot = Snapshot::take(&dir.0);
            assert_eq!(changes(&snapshot, &dir), []);

            write(&dir, "src/a.txt", "one\n2\nthree\nfour\n");
            write(&dir, "new file.txt", "a\nb\n");
            write(&dir, "same.txt", "same\n");
            write(&dir, "picture.png", [0, 1, 2, 3]);
            write(&dir, "node_modules/x.js", "changed");
            fs::remove_file(dir.0.join("gone.txt")).unwrap();
            assert_eq!(
                changes(&snapshot, &dir),
                [
                    ("gone.txt".into(), ChangeKind::Removed, counted(0, 1)),
                    ("new file.txt".into(), ChangeKind::Added, counted(2, 0)),
                    ("picture.png".into(), ChangeKind::Changed, Lines::Binary),
                    ("src/a.txt".into(), ChangeKind::Changed, counted(2, 1)),
                ],
                "with git: {with_git}"
            );
        }
    }

    #[test]
    fn shows_the_lines_around_a_change() {
        let dir = TempDir::new();
        let text = |changed: &str| {
            let lines = (1..=20).map(|n| {
                if n == 10 {
                    changed.into()
                } else {
                    n.to_string()
                }
            });
            lines.map(|line| line + "\n").collect::<String>()
        };
        write(&dir, "a", text("ten"));
        let snapshot = Snapshot::take(&dir.0);
        write(&dir, "a", text("t\u{202e}en"));
        let diff = snapshot.diff(&dir.0, Path::new("a")).unwrap();
        assert_eq!((diff.hunks.len(), diff.is_cut), (1, false));
        let lines: Vec<_> = diff.hunks[0]
            .iter()
            .map(|line| (line.kind, line.number, line.text.as_str()))
            .collect();
        assert_eq!(lines.len(), 8);
        assert_eq!(lines[0], (LineKind::Same, 7, "7"));
        assert_eq!(lines[3], (LineKind::Removed, 10, "ten"));
        assert_eq!(lines[4], (LineKind::Added, 10, "t<U+202E>en"));

        write(&dir, "a", "x\n".repeat(MAX_LINES + 100));
        assert!(snapshot.diff(&dir.0, Path::new("a")).unwrap().is_cut);
    }

    #[test]
    fn never_reads_secrets() {
        let dir = TempDir::new();
        dir.git_init();
        write(&dir, ".gitignore", ".env\n");
        write(&dir, ".env", "KEY=1");
        write(&dir, "server.key", "abc");
        let snapshot = Snapshot::take(&dir.0);
        assert!(!format!("{snapshot:?}").contains("KEY=1"));
        write(&dir, ".env", "KEY=234");
        write(&dir, "config/.env.local", "KEY=5");
        let found = changes(&snapshot, &dir);
        assert_eq!(
            found,
            [
                (".env".into(), ChangeKind::Changed, Lines::Secret),
                ("config/.env.local".into(), ChangeKind::Added, Lines::Secret),
            ]
        );
        assert_eq!(snapshot.diff(&dir.0, Path::new(".env")), None);

        for name in ["prod.env", "ID_RSA", "credentials.json", "secrets.yml"] {
            assert!(is_secret(Path::new(name)), "{name}");
        }
        for name in [".env.example", "keyboard.rs", "secretary.md", "env.ts"] {
            assert!(!is_secret(Path::new(name)), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_links_out_of_the_folder() {
        use std::os::unix::fs::symlink;
        for with_git in [true, false] {
            let (dir, outside) = (TempDir::new(), TempDir::new());
            if with_git {
                dir.git_init();
            }
            write(&outside, "private.txt", "private");
            write(&dir, "a.txt", "a\n");
            let snapshot = Snapshot::take(&dir.0);
            symlink(&outside.0, dir.0.join("folder")).unwrap();
            fs::remove_file(dir.0.join("a.txt")).unwrap();
            symlink(outside.0.join("private.txt"), dir.0.join("a.txt")).unwrap();
            let found = changes(&snapshot, &dir);
            assert_eq!(
                found,
                [("a.txt".into(), ChangeKind::Removed, counted(0, 1))]
            );
            let diff = snapshot.diff(&dir.0, Path::new("a.txt")).unwrap();
            assert!(!format!("{diff:?}").contains("private"));
        }
    }

    #[test]
    fn a_file_that_is_too_big_has_no_preview() {
        let dir = TempDir::new();
        let size = usize::try_from(MAX_FILE).unwrap() + 1;
        write(&dir, "big.txt", "x".repeat(size));
        let snapshot = Snapshot::take(&dir.0);
        write(&dir, "big.txt", "x".repeat(size + 1));
        let expected = ("big.txt".into(), ChangeKind::Changed, Lines::TooBig);
        assert_eq!(changes(&snapshot, &dir), [expected]);
        assert_eq!(snapshot.diff(&dir.0, Path::new("big.txt")), None);
    }

    /// Otherwise, taking back what the bots did could delete them.
    #[test]
    fn does_not_take_old_files_for_new_ones() {
        let dir = TempDir::new();
        dir.git_init();
        write(&dir, ".gitignore", "build/\n*.log\n");
        write(&dir, "build/out.txt", "x");
        write(&dir, "a.log", "x");
        let before = Snapshot::take(&dir.0);
        fs::remove_file(dir.0.join(".gitignore")).unwrap();
        write(&dir, "new.txt", "x");
        for path in ["build/out.txt", "a.log"] {
            assert!(!before.was_absent(Path::new(path)), "{path}");
        }
        assert!(before.was_absent(Path::new("new.txt")));
        let found = changes(&before, &dir);
        let paths: Vec<&str> = found.iter().map(|(path, ..)| path.as_str()).collect();
        assert_eq!(paths, [".gitignore", "new.txt"]);
    }

    #[test]
    fn a_file_that_git_ignores_now_is_not_gone() {
        let dir = TempDir::new();
        dir.git_init();
        write(&dir, "a.txt", "x");
        let before = Snapshot::take(&dir.0);
        write(&dir, ".gitignore", "a.txt\n");
        let found = changes(&before, &dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, ".gitignore");
    }

    #[test]
    fn notices_a_quick_change_of_the_same_size() {
        let dir = TempDir::new();
        write(&dir, "a.txt", "one");
        let before = Snapshot::take(&dir.0);
        write(&dir, "a.txt", "two");
        assert_eq!(changes(&before, &dir).len(), 1);
    }
}
