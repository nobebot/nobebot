//! What the board does with git. Every card has a branch and a worktree of its own, so
//! the folder of the user stays as it is until they accept the work.
//!
//! Nothing here pushes, forces a branch to another place, or runs a hook. The branch of
//! the user only ever moves forward to a commit that has it as an ancestor, and git
//! itself refuses if that would touch a file with changes that are not committed.

pub mod history;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    files,
    panel::{
        changes::{Change, ChangeKind, Diff, Lines, compare_versions, is_made_by_tools, is_secret},
        chat::reveal,
        folder::has_git,
    },
};

/// Two of these at the same time could get in each other's way.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// How much of the title becomes a part of the name of the branch.
const MAX_SLUG: usize = 40;
/// A bot does not need more of them to know what the user has done.
const MAX_TITLES: usize = 10;
/// Windows may still hold on to a file of a program that has just ended.
const MOMENT: Duration = Duration::from_millis(400);
/// How often to look at files that somebody may be changing.
const DRAFTS: u32 = 3;
/// The panel would not show a bigger file anyway.
const MAX_COPY: u64 = 4 * 1024 * 1024;

/// Where a card is worked on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub branch: String,
    /// The branch of the user that it comes from and goes back to.
    pub base: String,
    /// The worktree.
    pub place: PathBuf,
    /// The part of it that belongs to the folder of the board.
    pub folder: PathBuf,
    /// The root of the repository of the user.
    pub origin: PathBuf,
    /// The changes of the card are those between these two commits.
    pub from: String,
    pub head: String,
}

/// Why something was not possible. Names match those in `board.problems` in
/// src/panel/text.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The folder is not in a repository.
    NoGit,
    /// There is a repository, but nothing in it to start from.
    NoCommit,
    /// The user has no branch checked out.
    NoBranch,
    /// Git does not know who the user is.
    NoIdentity,
    /// The folder is new, so there is nothing of it in the last commit.
    NotCommitted,
    /// The bot has left the branch of the card.
    WrongBranch,
    /// A merge that somebody has begun in the worktree is not finished.
    Unmerged,
    /// The branch where the work should go is gone.
    NoBase,
    /// Changes of the user that are not committed are in the way.
    LocalChanges,
    /// The worktree is gone.
    NoPlace,
    /// The user has closed the folder for changes.
    ReadOnly,
    /// The user has closed the folder.
    NoAccess,
    Git,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub problem: Problem,
    /// What git has said.
    pub detail: String,
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        let detail = String::new();
        Self { problem, detail }
    }
}

type Result<T> = std::result::Result<T, Failure>;

/// How much a card has changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// What a card has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    /// Different whenever something in the files is.
    pub version: String,
    pub files: Vec<Change>,
    /// Where the branch of the user has changed the same in the meantime, as far as git can
    /// tell without touching anything. Nothing if it cannot, as before version 2.38.
    pub conflicts: Option<Vec<String>>,
}

/// The card and the branch of the user have changed the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The commit of the user that is being brought in.
    pub with: String,
    /// Where somebody has to put both together.
    pub files: Vec<String>,
    /// What the user has done there in the meantime, as the titles of the commits.
    pub theirs: Vec<String>,
}

/// How far a card has got when somebody has worked on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caught {
    /// It has everything that is on the branch of the user.
    Up(Finished),
    /// The merge is open in the worktree, with both versions in the files.
    Conflict(Conflict),
}

/// The state of a card after somebody has worked on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub from: String,
    pub head: String,
    pub size: Size,
    /// Files that look like secrets, so they are not in the commit.
    pub left_out: Vec<String>,
}

/// How it went when the user has accepted a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Accepted {
    /// The branch of the user has it now. What it has got is between these two commits.
    Merged { from: String, head: String },
    /// Something was changed in the worktree since the tests.
    Changed,
    /// The branch of the user has moved on, and is now a part of this one. That is
    /// something new, so it has to be tested.
    Updated,
    /// Both have changed the same. Nothing has happened, not even in the worktree.
    Conflict(Vec<String>),
}

/// A program that git has run.
struct Ran {
    is_success: bool,
    output: Vec<u8>,
    detail: String,
}

impl Ran {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).trim_end().to_owned()
    }

    fn failure(self) -> Failure {
        let is_about_identity = [
            "Please tell me who you are",
            "auto-detection is disabled",
            "empty ident name",
        ];
        let is_it = is_about_identity
            .iter()
            .any(|text| self.detail.contains(text));
        Failure {
            problem: if is_it {
                Problem::NoIdentity
            } else {
                Problem::Git
            },
            detail: self.detail,
        }
    }
}

fn try_git(folder: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Ran> {
    try_git_in(folder, args, input, None)
}

/// With a draft, it takes the place of the index, and new objects go there as well.
fn try_git_in(
    folder: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    draft: Option<&Draft>,
) -> Result<Ran> {
    let failed = |error: std::io::Error| Failure {
        problem: Problem::Git,
        detail: error.to_string(),
    };
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(folder)
        // Names of files are not patterns.
        .arg("--literal-pathspecs")
        // The project could name programs here that git would run.
        .args(["-c", "core.fsmonitor=false"])
        // A bot may write files that make a folder look like a repository, with settings
        // that name programs. Only a real one with `.git` counts. Needs git 2.38.
        .args(["-c", "safe.bareRepository=explicit"])
        .args(["-c", "core.hooksPath=/dev/null"])
        // It would have to ask for a password.
        .args(["-c", "commit.gpgSign=false"])
        .args(["-c", "merge.autoStash=false"])
        .args(["-c", "diff.relative=false"])
        // Better an error than a name that git makes up.
        .args(["-c", "user.useConfigOnly=true"])
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        // Whoever only looks does not get in the way of somebody who works there.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
    ] {
        command.env_remove(name);
    }
    if let Some(Draft(place)) = draft {
        command
            .env("GIT_INDEX_FILE", place.join("index"))
            .env("GIT_OBJECT_DIRECTORY", place.join("objects"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut process = command.spawn().map_err(failed)?;
    if let (Some(input), Some(mut stdin)) = (input, process.stdin.take()) {
        // Git reads all of it before it says anything.
        stdin.write_all(input).map_err(failed)?;
    }
    let output = process.wait_with_output().map_err(failed)?;
    Ok(Ran {
        is_success: output.status.success(),
        output: output.stdout,
        detail: reveal(String::from_utf8_lossy(&output.stderr).trim()),
    })
}

fn git(folder: &Path, args: &[&str]) -> Result<String> {
    let ran = try_git(folder, args, None)?;
    if ran.is_success {
        Ok(ran.text())
    } else {
        Err(ran.failure())
    }
}

fn asks(folder: &Path, args: &[&str]) -> Result<bool> {
    Ok(try_git(folder, args, None)?.is_success)
}

/// Paths from an output with `-z`, with the separators of git.
fn paths(output: &[u8]) -> impl Iterator<Item = String> {
    let parts = output.split(|byte| *byte == 0);
    let parts = parts.filter(|part| !part.is_empty());
    parts.map(|part| String::from_utf8_lossy(part).into_owned())
}

/// Whether tasks can start in this folder. Returns the branch of the user.
pub fn look(root: &Path) -> Result<String> {
    look_for_commit(root)?;
    git(root, &["symbolic-ref", "-q", "--short", "HEAD"]).map_err(|_| Problem::NoBranch.into())
}

fn look_for_commit(root: &Path) -> Result<()> {
    if !has_git(root) {
        return Err(Problem::NoGit.into());
    }
    if !asks(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])? {
        return Err(Problem::NoCommit.into());
    }
    Ok(())
}

/// Makes a repository with everything that is there in the first commit, apart from
/// what looks like a secret or was made by tools. Only when the user has agreed.
pub fn set_up(root: &Path) -> Result<Vec<String>> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    if !has_git(root) {
        git(root, &["init", "-q"])?;
    }
    if asks(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])? {
        return Ok(Vec::new());
    }
    check_identity(root)?;
    let args = ["ls-files", "-z", "--others", "--exclude-standard"];
    let ran = try_git(root, &args, None)?;
    if !ran.is_success {
        return Err(ran.failure());
    }
    let (left_out, all): (Vec<_>, Vec<_>) =
        paths(&ran.output).partition(|path| hides_a_secret(path));
    let own = all
        .into_iter()
        .filter(|path| !is_made_by_tools(Path::new(path)));
    add(root, &own.collect::<Vec<_>>())?;
    let args = [
        "commit",
        "-q",
        "--no-verify",
        "--allow-empty",
        "-m",
        "First commit",
    ];
    git(root, &args)?;
    Ok(left_out)
}

/// Whether the file, or a folder around it, looks like a secret.
fn hides_a_secret(path: &str) -> bool {
    path.split('/').any(|name| is_secret(Path::new(name)))
}

fn add(folder: &Path, files: &[String]) -> Result<()> {
    add_in(folder, files, None)
}

fn add_in(folder: &Path, files: &[String], draft: Option<&Draft>) -> Result<()> {
    add_with(folder, &["-A"], files, draft)
}

fn add_with(folder: &Path, how: &[&str], files: &[String], draft: Option<&Draft>) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let end = ["--pathspec-from-file=-", "--pathspec-file-nul"];
    let args = [&["add"], how, &end].concat();
    let ran = try_git_in(folder, &args, Some(files.join("\0").as_bytes()), draft)?;
    if ran.is_success {
        Ok(())
    } else {
        Err(ran.failure())
    }
}

fn check_identity(folder: &Path) -> Result<()> {
    for name in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
        if !asks(folder, &["var", name])? {
            return Err(Problem::NoIdentity.into());
        }
    }
    Ok(())
}

/// Gives a card its branch and its worktree, or finds what it has already.
pub fn prepare(
    root: &Path,
    home: &Path,
    id: u32,
    title: &str,
    known: Option<&Work>,
) -> Result<Work> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    let base = look(root)?;
    // Better now than after a night of work.
    check_identity(root)?;
    let origin = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?);
    let inner = git(root, &["rev-parse", "--show-prefix"])?;
    if let Some(work) = known
        && branch_head(root, &work.branch)?.is_some()
    {
        if !work.folder.is_dir() {
            // It may still be on the list of git, although the folder is gone.
            let place = text(&work.place);
            let _ = try_git(root, &["worktree", "remove", "--force", &place], None);
            let args = ["worktree", "add", "-q", &place, &work.branch];
            git(root, &args)?;
        }
        return Ok(work.clone());
    }
    files::create_dir(home).map_err(|error| Failure {
        problem: Problem::Git,
        detail: error.to_string(),
    })?;
    let from = git(root, &["rev-parse", "HEAD^{commit}"])?;
    let branch = free_branch(root, id, title)?;
    let place = free_place(home, id);
    let args = [
        "worktree",
        "add",
        "-q",
        "--no-track",
        "-b",
        &branch,
        &text(&place),
        &from,
    ];
    git(root, &args)?;
    let folder = if inner.is_empty() {
        place.clone()
    } else {
        place.join(PathBuf::from_iter(inner.split('/')))
    };
    let work = Work {
        branch,
        base,
        place,
        folder,
        origin,
        head: from.clone(),
        from,
    };
    if !work.folder.is_dir() {
        take_away(root, &work, true)?;
        return Err(Problem::NotCommitted.into());
    }
    Ok(work)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn branch_head(root: &Path, branch: &str) -> Result<Option<String>> {
    let name = format!("refs/heads/{branch}^{{commit}}");
    let ran = try_git(root, &["rev-parse", "--verify", "-q", &name], None)?;
    Ok(ran.is_success.then(|| ran.text()))
}

fn free_branch(root: &Path, id: u32, title: &str) -> Result<String> {
    let slug = slug(title);
    let name = if slug.is_empty() {
        format!("task/{id}")
    } else {
        format!("task/{id}-{slug}")
    };
    let mut branch = name.clone();
    let mut number = 1;
    while branch_head(root, &branch)?.is_some() {
        number += 1;
        branch = format!("{name}-{number}");
    }
    Ok(branch)
}

fn free_place(home: &Path, id: u32) -> PathBuf {
    let names = (2..).map(|number| format!("{id}-{number}"));
    let mut places = [id.to_string()]
        .into_iter()
        .chain(names)
        .map(|name| home.join(name));
    places
        .find(|place| place.symlink_metadata().is_err())
        .expect("there is always another number")
}

/// The title in letters that are fine everywhere.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    for letter in title.to_lowercase().chars() {
        let plain = match letter {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            'a'..='z' | '0'..='9' => letter,
            _ => '-',
        };
        if plain != '-' {
            slug.push(plain);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG {
            break;
        }
    }
    slug.trim_end_matches('-').to_owned()
}

/// Puts everything that was done on the branch of the card, and then brings in what is new on
/// the branch of the user. `known` are the files where somebody had to put two versions
/// together.
pub fn finish(work: &Work, message: &str, known: &[String]) -> Result<Caught> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    let place = &work.place;
    check_branch(work)?;
    let files = unsolved(place, known)?;
    if !files.is_empty() {
        let with = match merge_head(place)? {
            Some(with) => with,
            None => branch_head(place, &work.base)?.unwrap_or_else(|| work.from.clone()),
        };
        return Ok(Caught::Conflict(conflict(place, with, files)?));
    }
    let left_out = commit(work, message, known)?;
    Ok(match bring_in(work)? {
        Some(conflict) => Caught::Conflict(conflict),
        None => Caught::Up(finished(work, &left_out)?),
    })
}

fn check_branch(work: &Work) -> Result<()> {
    let place = &work.place;
    if !place.is_dir() {
        return Err(Problem::NoPlace.into());
    }
    let branch = git(place, &["symbolic-ref", "-q", "--short", "HEAD"]);
    if branch.is_ok_and(|branch| branch != work.branch) || is_detached(place)? {
        return Err(Problem::WrongBranch.into());
    }
    Ok(())
}

/// Returns what is not in the commit, because it looks like a secret.
fn commit(work: &Work, message: &str, known: &[String]) -> Result<Vec<String>> {
    let place = &work.place;
    check_branch(work)?;
    if !unsolved(place, known)?.is_empty() {
        return Err(Problem::Unmerged.into());
    }
    let left_out = stage(place, None)?;
    if merge_head(place)?.is_some() {
        git(
            place,
            &["commit", "-q", "--no-verify", "-m", &merging(work)],
        )?;
    } else if !asks(place, &["diff", "--cached", "--quiet"])? {
        git(place, &["commit", "-q", "--no-verify", "-m", message])?;
    }
    Ok(left_out)
}

fn finished(work: &Work, left_out: &[String]) -> Result<Finished> {
    let place = &work.place;
    let head = git(place, &["rev-parse", "HEAD^{commit}"])?;
    let versions = Versions {
        folder: place.clone(),
        from: start(place, work, &[&head])?,
        to: Some(head.clone()),
        draft: None,
        secret: Vec::new(),
        is_offline: false,
    };
    let size = size(&versions.list()?);
    Ok(Finished {
        from: versions.from,
        head,
        size,
        left_out: left_out.iter().map(|path| reveal(path)).collect(),
    })
}

/// Merges the branch of the user into the one of the card. With a conflict, the merge stays
/// open in the worktree, and both versions are in the files. Everything of the card has to
/// be in a commit already.
fn bring_in(work: &Work) -> Result<Option<Conflict>> {
    let place = &work.place;
    // Without it there is nothing to bring in, and the user gets to know when they accept.
    let Some(base) = branch_head(place, &work.base)? else {
        return Ok(None);
    };
    let is_part =
        |one: &str, other: &str| asks(place, &["merge-base", "--is-ancestor", one, other]);
    // Or the user has all of the card already.
    if is_part(&base, "HEAD")? || is_part("HEAD", &base)? {
        return Ok(None);
    }
    let ran = merge(work, &base)?;
    if ran.is_success {
        return Ok(None);
    }
    let files = unmerged(place)?;
    if files.is_empty() {
        return Err(ran.failure());
    }
    conflict(place, base, files).map(Some)
}

fn conflict(place: &Path, with: String, files: Vec<String>) -> Result<Conflict> {
    let new = format!("HEAD..{with}");
    let count = format!("--max-count={MAX_TITLES}");
    let mut args = vec!["log", "--no-merges", "--format=%s", &count, &new, "--"];
    args.extend(files.iter().map(String::as_str));
    let titles = git(place, &args)?;
    Ok(Conflict {
        with,
        files,
        theirs: titles.lines().map(reveal).collect(),
    })
}

fn merge(work: &Work, base: &str) -> Result<Ran> {
    let text = merging(work);
    let args = [
        // Whoever puts two versions together has to know what both have started from.
        "-c",
        "merge.conflictStyle=diff3",
        "-c",
        "rerere.enabled=false",
        "merge",
        "-q",
        "--no-verify",
        "--no-ff",
        "-m",
        &text,
        base,
    ];
    try_git(&work.place, &args, None)
}

fn merging(work: &Work) -> String {
    format!("Merge branch '{}' into {}", work.base, work.branch)
}

/// What is being merged in the worktree at the moment.
fn merge_head(place: &Path) -> Result<Option<String>> {
    let args = ["rev-parse", "--verify", "-q", "MERGE_HEAD^{commit}"];
    let ran = try_git(place, &args, None)?;
    Ok(ran.is_success.then(|| ran.text()))
}

/// Files where somebody still has to put two versions together. Git writes no markers if one
/// side has deleted a file, or if it is no text, so nobody has decided about those as long as
/// they are not `known`. And a bot may have told git that it is done when it is not.
fn unsolved(place: &Path, known: &[String]) -> Result<Vec<String>> {
    let open = unmerged(place)?;
    let is_marked = |file: &&String| has_conflicts(&place.join(file));
    let new = open.iter().filter(|file| !known.contains(file));
    let mut files: Vec<String> = known.iter().filter(is_marked).chain(new).cloned().collect();
    files.sort();
    Ok(files)
}

/// Puts everything into the index, apart from what looks like a secret. Returns that.
fn stage(place: &Path, draft: Option<&Draft>) -> Result<Vec<String>> {
    let (mut own, left_out) = uncommitted_in(place, draft)?;
    // Git does not know them any more, so it would complain.
    own.retain(|file| file.is_there);
    let own: Vec<String> = own.into_iter().map(|file| file.path).collect();
    if !left_out.is_empty() {
        // The bot may have added them.
        let names: Vec<&str> = left_out.iter().map(String::as_str).collect();
        let args = [&["reset", "-q", "--"], &names[..]].concat();
        let ran = try_git_in(place, &args, None, draft)?;
        if !ran.is_success {
            return Err(ran.failure());
        }
    }
    add_in(place, &own, draft)?;
    Ok(left_out)
}

/// Where the work of a card has left the branch of the user. `heads` is what the card has
/// now, and what is being merged into it.
fn start(folder: &Path, work: &Work, heads: &[&str]) -> Result<String> {
    let base = branch_head(folder, &work.base)?.unwrap_or_else(|| work.from.clone());
    let args = [&["merge-base", &base], heads].concat();
    Ok(git(folder, &args).unwrap_or_else(|_| work.from.clone()))
}

fn is_detached(place: &Path) -> Result<bool> {
    Ok(!asks(place, &["symbolic-ref", "-q", "HEAD"])?)
}

/// Files where two versions could not be put together.
fn unmerged(place: &Path) -> Result<Vec<String>> {
    let args = ["diff", "--name-only", "--diff-filter=U", "-z"];
    let ran = try_git(place, &args, None)?;
    Ok(paths(&ran.output).collect())
}

/// Whether git has left both versions in the file, one below the other.
fn has_conflicts(file: &Path) -> bool {
    fs::read(file).is_ok_and(|content| {
        let mut lines = content.split(|byte| *byte == b'\n');
        lines.any(|line| line.starts_with(b"<<<<<<< ") || line.starts_with(b">>>>>>> "))
    })
}

/// Takes back what the tests have left in the worktree. Everything of the card was
/// committed before they ran.
pub fn tidy(work: &Work) -> Result<()> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    let place = &work.place;
    let (own, _) = uncommitted_in(place, None)?;
    let own = own.into_iter().map(|file| file.path);
    let is_known = |file: &String| {
        let name = format!("HEAD:{file}");
        asks(place, &["cat-file", "-e", &name]).unwrap_or(true)
    };
    let (known, new): (Vec<_>, Vec<_>) = own.partition(is_known);
    for file in new {
        let _ = fs::remove_file(place.join(file));
    }
    if known.is_empty() {
        return Ok(());
    }
    let args = [
        "checkout",
        "-q",
        "HEAD",
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
    ];
    let ran = try_git(place, &args, Some(known.join("\0").as_bytes()))?;
    if ran.is_success {
        Ok(())
    } else {
        Err(ran.failure())
    }
}

/// A file that is not as it is in the last commit.
struct Uncommitted {
    path: String,
    /// Otherwise it is neither in the folder nor in the index.
    is_there: bool,
}

/// What is not in a commit yet, and which of it never will be.
fn uncommitted_in(place: &Path, draft: Option<&Draft>) -> Result<(Vec<Uncommitted>, Vec<String>)> {
    let args = [
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--no-renames",
    ];
    let ran = try_git_in(place, &args, None, draft)?;
    if !ran.is_success {
        return Err(ran.failure());
    }
    let (mut own, mut secret) = (Vec::new(), Vec::new());
    for entry in paths(&ran.output) {
        let Some((state, path)) = entry.split_at_checked(3) else {
            continue;
        };
        // One that is in the repository already is no secret any more, also if it is only
        // about to come from the branch of the user.
        let is_new = state.starts_with('?') || state.starts_with('A');
        let is_of_user = || asks(place, &["cat-file", "-e", &format!("MERGE_HEAD:{path}")]);
        if is_new && hides_a_secret(path) && !is_of_user()? {
            secret.push(path.to_owned());
        } else {
            own.push(Uncommitted {
                path: path.to_owned(),
                is_there: !state.starts_with("D "),
            });
        }
    }
    Ok((own, secret))
}

/// A place for an index and for objects that nobody else sees. So the app can compare what
/// is not in a commit yet, and nothing changes for whoever works there. Only one at a time,
/// and what a crash has left behind goes away with the next one, or with the worktree.
struct Draft(PathBuf);

impl Draft {
    /// With the index as it is now.
    fn new(place: &Path) -> Result<Self> {
        let failed = |error: std::io::Error| Failure {
            problem: Problem::Git,
            detail: error.to_string(),
        };
        let own = PathBuf::from(git(place, &["rev-parse", "--absolute-git-dir"])?);
        let known = git(place, &["rev-parse", "--git-path", "objects"])?;
        let draft = Self(own.join("nobebot-draft"));
        let _ = fs::remove_dir_all(&draft.0);
        let info = draft.0.join("objects").join("info");
        fs::create_dir_all(&info).map_err(failed)?;
        // Everything else is where it always is.
        let known = text(&place.join(known));
        fs::write(info.join("alternates"), format!("{known}\n")).map_err(failed)?;
        fs::copy(own.join("index"), draft.0.join("index")).map_err(failed)?;
        Ok(draft)
    }

    /// The files as they are now, apart from what looks like a secret. Returns the tree.
    fn of(place: &Path) -> Result<(Self, String)> {
        let draft = Self::new(place)?;
        stage(place, Some(&draft))?;
        let ran = try_git_in(place, &["write-tree"], None, Some(&draft))?;
        if ran.is_success {
            Ok((draft, ran.text()))
        } else {
            Err(ran.failure())
        }
    }

    /// Knows about all files in the folder, but copies none of them, because there can be
    /// a lot that does not belong to the project. Returns the new ones that look like a
    /// secret, which nobody reads.
    fn around(folder: &Path) -> Result<(Self, Vec<String>)> {
        let draft = Self::new(folder)?;
        let list = |args: &[&str]| {
            let ran = try_git_in(folder, args, None, Some(&draft))?;
            if ran.is_success {
                Ok(paths(&ran.output).collect::<Vec<_>>())
            } else {
                Err(ran.failure())
            }
        };
        let mut new = list(&["ls-files", "-z", "--others", "--exclude-standard"])?;
        // Those are other repositories.
        new.retain(|path| !path.ends_with('/'));
        let (secret, new): (Vec<_>, Vec<_>) =
            new.into_iter().partition(|path| hides_a_secret(path));
        // Git counts nothing in a file with more than one version.
        let unmerged = list(&["diff", "--name-only", "--diff-filter=U", "--relative", "-z"])?;
        add_with(folder, &["-N"], &new, Some(&draft))?;
        add_in(folder, &unmerged, Some(&draft))?;
        Ok((draft, secret))
    }
}

/// Somebody may be working there, so a file can go away in between.
fn try_often<T>(act: impl Fn() -> Result<T>) -> Result<T> {
    let mut tries = 1;
    loop {
        match act() {
            Err(_) if tries < DRAFTS => tries += 1,
            result => return result,
        }
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The changes of a card are those between two versions of the project.
struct Versions {
    /// Where git finds them.
    folder: PathBuf,
    from: String,
    /// Nothing for the files of this folder as they are now.
    to: Option<String>,
    draft: Option<Draft>,
    /// New files that the draft does not have.
    secret: Vec<String>,
    /// Git gets nothing from another computer, not even what a partial clone is missing.
    is_offline: bool,
}

impl Versions {
    fn of(root: &Path, work: &Work, is_merged: bool) -> Result<Self> {
        if is_merged {
            Self::merged(root, work)
        } else if work.place.is_dir() {
            Self::unfinished(work)
        } else {
            // The worktree is gone, but not what was committed.
            let head = branch_head(root, &work.branch)?.ok_or(Problem::NoPlace)?;
            Ok(Self {
                folder: root.into(),
                from: start(root, work, &[&head])?,
                to: Some(head),
                draft: None,
                secret: Vec::new(),
                is_offline: false,
            })
        }
    }

    /// Everything since the branch of the card has left the one of the user, also what is
    /// not in a commit yet.
    fn unfinished(work: &Work) -> Result<Self> {
        let place = &work.place;
        let is_merging = asks(place, &["rev-parse", "--verify", "-q", "MERGE_HEAD"])?;
        // What the user has done in the meantime is no work of the card.
        let heads: &[&str] = if is_merging {
            &["HEAD", "MERGE_HEAD"]
        } else {
            &["HEAD"]
        };
        let from = start(place, work, heads)?;
        let (draft, to) = try_often(|| Draft::of(place))?;
        Ok(Self {
            folder: place.clone(),
            from,
            to: Some(to),
            draft: Some(draft),
            secret: Vec::new(),
            is_offline: false,
        })
    }

    /// What the branch of the user has got from the card. The worktree is gone, and the
    /// branch of the card may be gone as well.
    fn merged(root: &Path, work: &Work) -> Result<Self> {
        let Work { from, head, .. } = work;
        for commit in [from, head] {
            let name = format!("{commit}^{{commit}}");
            let ran = try_git(root, &["cat-file", "-e", &name], None)?;
            if !ran.is_success {
                return Err(ran.failure());
            }
        }
        let (mut from, mut head) = (from.clone(), head.clone());
        if !asks(root, &["merge-base", "--is-ancestor", &from, &head])? {
            // Older versions of the app have not written down the commit that brought both
            // together.
            let parents = format!("{head} {from}");
            let args = ["show", "-s", "--format=%P", &work.branch, "--"];
            if git(root, &args).is_ok_and(|known| known == parents) {
                head = branch_head(root, &work.branch)?.unwrap_or(head);
            } else {
                from = git(root, &["merge-base", &from, &head])?;
            }
        }
        Ok(Self {
            folder: root.into(),
            from,
            to: Some(head),
            draft: None,
            secret: Vec::new(),
            is_offline: false,
        })
    }

    /// What is in a folder, but in no commit yet.
    fn uncommitted(folder: &Path) -> Result<Self> {
        let from = git(folder, &["rev-parse", "HEAD^{commit}"])?;
        let (draft, secret) = try_often(|| Draft::around(folder))?;
        Ok(Self {
            folder: folder.into(),
            from,
            to: None,
            draft: Some(draft),
            secret,
            is_offline: false,
        })
    }

    /// Where the branch of the user has changed the same as the commits of the card. Only looks,
    /// so nothing happens to any file.
    fn conflicts(&self, work: &Work) -> Result<Option<Vec<String>>> {
        if self.draft.is_none() {
            return Ok(None);
        }
        if merge_head(&self.folder)?.is_some() {
            let files = unmerged(&self.folder)?;
            return Ok(Some(files.iter().map(|file| reveal(file)).collect()));
        }
        let Some(base) = branch_head(&self.folder, &work.base)? else {
            return Ok(None);
        };
        let args = [
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
            "HEAD",
            &base,
        ];
        let ran = try_git_in(&self.folder, &args, None, self.draft.as_ref())?;
        // The first one is the tree.
        let files = paths(&ran.output).skip(1).map(|file| reveal(&file));
        let files: Vec<String> = files.collect();
        Ok((ran.is_success || !files.is_empty()).then_some(files))
    }

    /// Different whenever something else would be shown.
    fn name(&self) -> String {
        format!("{}..{}", self.from, self.to.as_deref().unwrap_or_default())
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>> {
        let before: &[&str] = if self.is_offline {
            &history::OFFLINE
        } else {
            &[]
        };
        let args = [before, args].concat();
        let ran = try_git_in(&self.folder, &args, None, self.draft.as_ref())?;
        if ran.is_success {
            Ok(ran.output)
        } else {
            Err(ran.failure())
        }
    }

    fn list(&self) -> Result<Vec<Change>> {
        let diff = |what: &str| {
            let mut args = vec![
                "diff",
                what,
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                &self.from,
            ];
            // The folder may be only a part of the repository.
            args.push(self.to.as_deref().unwrap_or("--relative"));
            self.git(&args)
        };
        let counts = diff("--numstat")?;
        let kinds = diff("--name-status")?;
        // First the letter, then the path.
        let kinds: Vec<String> = paths(&kinds).collect();
        let kinds = kinds
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[kind, _]| match kind.as_str() {
                "A" => ChangeKind::Added,
                "D" => ChangeKind::Removed,
                _ => ChangeKind::Changed,
            });
        let counts = paths(&counts).filter_map(|line| {
            let mut parts = line.splitn(3, '\t').map(str::to_owned);
            Some((parts.next()?, parts.next()?, parts.next()?))
        });
        let known = counts.zip(kinds).map(|((added, removed, path), kind)| {
            let lines = match (added.parse(), removed.parse()) {
                _ if hides_a_secret(&path) => Lines::Secret,
                (Ok(added), Ok(removed)) => Lines::Counted { added, removed },
                _ => Lines::Binary,
            };
            Change {
                path: path.into(),
                kind,
                lines,
            }
        });
        let secret = self.secret.iter().map(|path| Change {
            path: path.into(),
            kind: ChangeKind::Added,
            lines: Lines::Secret,
        });
        let mut all: Vec<Change> = known.chain(secret).collect();
        if !self.secret.is_empty() {
            all.sort_by(|one, other| one.path.cmp(&other.path));
        }
        Ok(all)
    }

    fn diff(&self, path: &str) -> Option<Diff> {
        let known = self.list().ok()?;
        // Only what is on the list.
        let is_it = |change: &&Change| Path::new(&shown(change)) == Path::new(path);
        let change = known.iter().find(is_it)?;
        let path = change.path.to_string_lossy();
        if hides_a_secret(&path) {
            return None;
        }
        let version = |name: String| self.git(&["cat-file", "blob", &name]).ok();
        let (from, to) = match &self.to {
            Some(to) => (format!("{}:{path}", self.from), format!("{to}:{path}")),
            None => {
                let size = self.folder.join(&*path).symlink_metadata();
                if size.is_ok_and(|file| file.len() > MAX_COPY) {
                    return None;
                }
                // Only now git needs what is in it.
                add_in(&self.folder, &[path.to_string()], self.draft.as_ref()).ok()?;
                (format!("{}:./{path}", self.from), format!(":./{path}"))
            }
        };
        compare_versions(version(from), version(to))
    }
}

/// The files that a card has changed: since it has left the branch of the user, or, if it
/// `is_merged`, what that has got from it.
pub fn changes(root: &Path, work: &Work, is_merged: bool) -> Result<Changes> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    let versions = Versions::of(root, work, is_merged)?;
    Ok(Changes {
        version: versions.name(),
        files: versions.list()?,
        conflicts: if is_merged {
            None
        } else {
            versions.conflicts(work)?
        },
    })
}

/// What the user, or a bot in their folder, has not committed yet. Changes nothing there.
pub fn uncommitted_changes(root: &Path) -> Result<Vec<Change>> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    look_for_commit(root)?;
    Versions::uncommitted(root)?.list()
}

/// The lines of one of these files.
pub fn uncommitted_diff(root: &Path, path: &str) -> Option<Diff> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    Versions::uncommitted(root).ok()?.diff(path)
}

/// The lines of one file that a card has changed. `None` if there is nothing to show.
pub fn diff(root: &Path, work: &Work, is_merged: bool, path: &str) -> Option<Diff> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    Versions::of(root, work, is_merged).ok()?.diff(path)
}

pub fn size(changes: &[Change]) -> Size {
    size_of(changes.iter().map(|change| change.lines))
}

/// With what is known about every file.
pub fn size_of(files: impl Iterator<Item = Lines>) -> Size {
    let mut size = Size::default();
    for lines in files {
        size.files += 1;
        if let Lines::Counted { added, removed } = lines {
            size.added += added;
            size.removed += removed;
        }
    }
    size
}

/// How the panel calls the file.
pub fn shown(change: &Change) -> String {
    reveal(&change.path.display().to_string())
}

/// Brings a card to the branch of the user, but only as it was when they have accepted
/// it. Nothing is ever half done.
pub fn accept(root: &Path, work: &Work, message: &str, has_tests: bool) -> Result<Accepted> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    if work.place.is_dir() && merge_head(&work.place)?.is_some() {
        // Nobody has seen how that ends.
        return Err(Problem::Unmerged.into());
    }
    commit(work, message, &[])?;
    let mut head = git(&work.place, &["rev-parse", "HEAD^{commit}"])?;
    if head != work.head {
        return Ok(Accepted::Changed);
    }
    let base = branch_head(root, &work.base)?.ok_or(Problem::NoBase)?;
    if asks(root, &["merge-base", "--is-ancestor", &head, &base])? {
        // There was nothing to bring, or the user has done it already.
        let _ = remove_place(root, work);
        let from = work.from.clone();
        return Ok(Accepted::Merged { from, head });
    }
    let is_newer = |head: &str| asks(root, &["merge-base", "--is-ancestor", &base, head]);
    if !is_newer(&head)? {
        let ran = merge(work, &base)?;
        if !ran.is_success {
            let files = unmerged(&work.place)?;
            let files: Vec<String> = files.iter().map(|file| reveal(file)).collect();
            let _ = try_git(&work.place, &["merge", "--abort"], None);
            return if files.is_empty() {
                Err(ran.failure())
            } else {
                Ok(Accepted::Conflict(files))
            };
        }
        if has_tests {
            return Ok(Accepted::Updated);
        }
        head = git(&work.place, &["rev-parse", "HEAD^{commit}"])?;
    }
    move_forward(root, &work.base, &base, &head)?;
    // Everything in it is on the branch of the user now.
    let _ = remove_place(root, work);
    Ok(Accepted::Merged { from: base, head })
}

/// Only forward, and only if nothing of the user is in the way.
fn move_forward(root: &Path, branch: &str, old: &str, new: &str) -> Result<()> {
    let Some(place) = place_of(root, branch)? else {
        // Nobody has it in a folder. Fails if it has moved in the meantime.
        let name = format!("refs/heads/{branch}");
        git(root, &["update-ref", &name, new, old])?;
        return Ok(());
    };
    let args = [
        "merge",
        "-q",
        "--ff-only",
        // Not even files that git ignores.
        "--no-overwrite-ignore",
        new,
    ];
    let ran = try_git(&place, &args, None)?;
    if ran.is_success {
        return Ok(());
    }
    let is_in_the_way = ["would be overwritten", "would be removed", "not uptodate"]
        .iter()
        .any(|text| ran.detail.contains(text));
    Err(if is_in_the_way {
        Failure {
            problem: Problem::LocalChanges,
            detail: ran.detail,
        }
    } else {
        ran.failure()
    })
}

/// The folder where a branch is checked out.
fn place_of(root: &Path, branch: &str) -> Result<Option<PathBuf>> {
    let list = git(root, &["worktree", "list", "--porcelain"])?;
    let wanted = format!("branch refs/heads/{branch}");
    let place = list.split("\n\n").find_map(|entry| {
        let mut lines = entry.lines();
        let place = lines.next()?.strip_prefix("worktree ")?;
        lines.any(|line| line == wanted).then(|| place.into())
    });
    Ok(place)
}

/// Removes the worktree of a card, and also its branch if the user has said so. What
/// was not committed goes on the branch before, if that stays.
pub fn remove(root: &Path, work: &Work, message: &str, with_branch: bool) -> Result<()> {
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    if !with_branch && work.place.is_dir() {
        // There, nobody asks any more whether it is right.
        let open = unmerged(&work.place)?;
        match commit(work, message, &open) {
            Err(failure) if failure.problem == Problem::Unmerged => {
                // The work itself was committed before the merge.
                git(&work.place, &["merge", "--abort"])?;
            }
            // A bot has left the branch. That one stays as well.
            Err(failure) if failure.problem == Problem::WrongBranch => {}
            result => drop(result?),
        }
    }
    take_away(root, work, with_branch)
}

fn take_away(root: &Path, work: &Work, with_branch: bool) -> Result<()> {
    remove_place(root, work)?;
    if with_branch && branch_head(root, &work.branch)?.is_some() {
        git(root, &["branch", "-q", "-D", "--", &work.branch])?;
    }
    Ok(())
}

fn remove_place(root: &Path, work: &Work) -> Result<()> {
    let place = text(&work.place);
    let args = ["worktree", "remove", "--force", &place];
    let is_gone = |ran: &Ran| ran.is_success || ran.detail.contains("is not a working tree");
    if is_gone(&try_git(root, &args, None)?) {
        return Ok(());
    }
    std::thread::sleep(MOMENT);
    let ran = try_git(root, &args, None)?;
    if is_gone(&ran) {
        Ok(())
    } else {
        Err(ran.failure())
    }
}

#[cfg(test)]
#[path = "repo_tests.rs"]
mod tests;
