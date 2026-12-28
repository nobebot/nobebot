//! What has happened in a repository, as a graph of commits.
//!
//! This only looks. Nothing here writes, takes a lock or talks to another computer, so it
//! can run while somebody works in the repository.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Failure, Problem, Result, Versions, Work, asks, git, reveal, try_git, uncommitted_in};
use crate::panel::{
    board::CardId,
    changes::{Change, Diff},
    folder::has_git,
};

/// Without this, git gets what a partial clone is missing.
pub(super) const OFFLINE: [&str; 2] = ["-c", "protocol.allow=never"];
/// The panel asks for more when the user gets there.
const MAX_COMMITS: usize = 100_000;
/// How far back to look for the time when a card was accepted.
const MAX_MOVES: &str = "--max-count=5000";
/// Nobody reads more about one commit here.
const MAX_BODY: usize = 4_000;
/// Between the parts of a line. The title is the last one, so it may contain anything.
const SEPARATOR: char = '\u{1f}';

/// Which commits the user wants to see. Matches `HistoryFilter` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    All,
    /// Only what is on the main branch.
    Main,
    /// What was done for one card, and where that comes from.
    Card(CardId),
}

/// A card that has a branch, or had one.
#[derive(Clone, Debug)]
pub struct Known {
    pub id: CardId,
    pub work: Work,
    pub is_done: bool,
}

/// Matches `History` in src/panel/view.ts.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct History {
    /// Different whenever something else would be shown.
    pub version: String,
    /// The branch of the user. Nothing if they have checked out a commit.
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<Upstream>,
    /// The main branch, as far as anybody can tell.
    pub main: Option<String>,
    /// The newest one comes first, and nothing comes before what is based on it.
    pub commits: Vec<Commit>,
    pub cards: Vec<Traced>,
    pub has_more: bool,
}

/// The branch on the server, as it was when somebody has asked for it the last time.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Upstream {
    pub name: String,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub title: String,
    pub author: String,
    /// In seconds since 1970.
    pub time: i64,
    pub refs: Vec<Ref>,
    /// The card that it was made for.
    pub card: Option<CardId>,
    /// The main branch was here at some time.
    pub is_main: bool,
    /// It only shows where the card comes from, and what it has got from the main branch.
    pub is_edge: bool,
}

/// A branch that points to a commit. Those of the cards are in `Traced`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ref {
    pub name: String,
    pub is_remote: bool,
}

/// Where a card is in the graph.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Traced {
    pub card: CardId,
    /// Its newest commit, or the one that it starts from if it has none.
    pub head: String,
    /// The commit that it starts from. Nothing if that is not in the list.
    pub from: Option<String>,
    /// Whether there are commits of its own.
    pub has_commits: bool,
    /// When the user has accepted it, if git still knows. In seconds since 1970.
    pub entered: Option<i64>,
    /// There is something in its worktree that is not in a commit.
    pub is_dirty: bool,
}

/// What there is to say about one commit.
#[derive(Debug, PartialEq, Eq)]
pub struct Details {
    /// Everything below the title.
    pub body: String,
    /// What is different from the first parent.
    pub files: Vec<Change>,
}

/// All branches as they are now.
struct Branches {
    local: HashMap<String, String>,
    remote: Vec<(String, String)>,
    /// What `origin` calls its main branch.
    default: Option<String>,
    /// As git has listed them.
    raw: Vec<u8>,
}

impl Branches {
    fn read(root: &Path) -> Result<Self> {
        let format = "--format=%(objectname)%00%(refname)%00%(symref)";
        let ran = try_git(
            root,
            &["for-each-ref", format, "refs/heads", "refs/remotes"],
            None,
        )?;
        if !ran.is_success {
            return Err(ran.failure());
        }
        let mut branches = Self {
            local: HashMap::new(),
            remote: Vec::new(),
            default: None,
            raw: Vec::new(),
        };
        for line in ran.text().lines() {
            let mut parts = line.split('\0');
            let (Some(id), Some(name), Some(link)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if !link.is_empty() {
                if name == "refs/remotes/origin/HEAD" {
                    let name = link.strip_prefix("refs/remotes/origin/");
                    branches.default = name.map(str::to_owned);
                }
            } else if let Some(name) = name.strip_prefix("refs/heads/") {
                branches.local.insert(name.to_owned(), id.to_owned());
            } else if let Some(name) = name.strip_prefix("refs/remotes/") {
                branches.remote.push((name.to_owned(), id.to_owned()));
            }
        }
        branches.raw = ran.output;
        Ok(branches)
    }

    /// The branch where everything comes together.
    fn main(&self, current: Option<&str>) -> Option<String> {
        let usual = [self.default.as_deref(), Some("main"), Some("master")];
        let mut names = usual.into_iter().chain([current]).flatten();
        let name = names.find(|name| self.local.contains_key(*name));
        name.map(str::to_owned)
    }

    /// Older versions of the app have not written down the commit that brought an accepted card
    /// together with the main branch. It is the last one on the branch of the card.
    fn renew(&self, root: &Path, card: &Known) -> Known {
        let mut card = card.clone();
        let Work {
            branch, from, head, ..
        } = &card.work;
        if card.is_done
            && let Some(tip) = self.local.get(branch).filter(|tip| *tip != head)
            && git(root, &["show", "-s", "--format=%P", tip, "--"]).ok()
                == Some(format!("{head} {from}"))
        {
            card.work.head.clone_from(tip);
        }
        card
    }

    /// What a card has done is what is on the second commit, but not on the first one.
    fn ends(&self, card: &Known) -> Option<(String, String)> {
        let Work {
            branch,
            base,
            from,
            head,
            ..
        } = &card.work;
        if card.is_done {
            return Some((from.clone(), head.clone()));
        }
        let base = self.local.get(base).unwrap_or(from);
        Some((base.clone(), self.local.get(branch)?.clone()))
    }
}

/// Everything that the user wants to see, or nothing if they have seen that `version` already.
pub fn read(
    root: &Path,
    cards: &[Known],
    filter: Filter,
    count: usize,
    version: Option<&str>,
) -> Result<Option<History>> {
    if !has_git(root) {
        return Err(Problem::NoGit.into());
    }
    let count = count.clamp(1, MAX_COMMITS);
    let branches = Branches::read(root)?;
    let cards: &[Known] = &cards
        .iter()
        .map(|card| branches.renew(root, card))
        .collect::<Vec<_>>();
    let branch = git(root, &["symbolic-ref", "-q", "--short", "HEAD"]).ok();
    let head = git(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).ok();
    let upstream = branch
        .as_deref()
        .and_then(|branch| upstream(root, branch, &branches));
    let main = branches.main(branch.as_deref());
    let is_wanted = |card: &Known| match filter {
        Filter::All => true,
        Filter::Main => false,
        Filter::Card(id) => card.id == id,
    };
    let open = cards.iter().filter(|card| !card.is_done && is_wanted(card));
    let dirty: HashSet<CardId> = open.filter(|card| is_dirty(card)).map(|it| it.id).collect();

    let mut hash = Sha256::new();
    hash.update(&branches.raw);
    hash.update(format!(
        "{branch:?} {head:?} {upstream:?} {filter:?} {count}"
    ));
    for Known { id, work, is_done } in cards {
        let is_dirty = dirty.contains(id);
        hash.update(format!("{id:?} {work:?} {is_done} {is_dirty}"));
    }
    let hash = hash.finalize();
    let now: String = hash[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if version == Some(&now) {
        return Ok(None);
    }

    let (mut commits, has_more) = match filter {
        Filter::All => {
            let mut tips = vec!["--branches", "--remotes"];
            tips.extend(head.as_deref());
            let is_empty =
                head.is_none() && branches.local.is_empty() && branches.remote.is_empty();
            if is_empty {
                (Vec::new(), false)
            } else {
                list(root, &tips, count)?
            }
        }
        Filter::Main => match main.as_ref().and_then(|name| branches.local.get(name)) {
            Some(tip) => list(root, &[tip], count)?,
            None => (Vec::new(), false),
        },
        Filter::Card(id) => {
            let card = cards.iter().find(|card| card.id == id);
            match card.and_then(|card| branches.ends(card)) {
                Some((from, head)) => list_card(root, &from, &head, count)?,
                None => (Vec::new(), false),
            }
        }
    };
    let index: Index = commits
        .iter()
        .enumerate()
        .map(|(index, commit)| (commit.id.clone(), index))
        .collect();
    let mut traced = Vec::new();
    for card in cards {
        if let Some((from, head)) = branches.ends(card)
            && let Some(card) = trace(&mut commits, &index, card, &from, &head)
        {
            traced.push(Traced {
                is_dirty: dirty.contains(&card.card),
                ..card
            });
        }
    }
    find_times(root, cards, &mut traced);
    if let Some(tip) = main.as_ref().and_then(|name| branches.local.get(name)) {
        follow_main(&mut commits, &index, cards, tip);
    }
    let own: HashSet<&str> = cards.iter().map(|card| &*card.work.branch).collect();
    let local = branches.local.iter().map(|(name, id)| (name, id, false));
    let remote = branches.remote.iter().map(|(name, id)| (name, id, true));
    for (name, id, is_remote) in local.chain(remote) {
        // The panel shows the card instead.
        let is_card = !is_remote && own.contains(&**name);
        if let Some(index) = index.get(id).filter(|_| !is_card) {
            let name = reveal(name);
            commits[*index].refs.push(Ref { name, is_remote });
        }
    }
    for commit in &mut commits {
        commit
            .refs
            .sort_by(|one, other| (one.is_remote, &one.name).cmp(&(other.is_remote, &other.name)));
    }
    Ok(Some(History {
        version: now,
        branch: branch.map(|name| reveal(&name)),
        head,
        upstream,
        main: main.map(|name| reveal(&name)),
        commits,
        cards: traced,
        has_more,
    }))
}

/// Where every commit is in the list.
type Index = HashMap<String, usize>;

/// Whether a bot has left something that is not in a commit yet.
fn is_dirty(card: &Known) -> bool {
    let place = &card.work.place;
    place.is_dir() && uncommitted_in(place, None).is_ok_and(|(own, _)| !own.is_empty())
}

/// How far the branch is from the one on the server, as far as this computer knows.
fn upstream(root: &Path, branch: &str, branches: &Branches) -> Option<Upstream> {
    let local = format!("refs/heads/{branch}");
    let format = "--format=%(upstream)";
    let known = git(root, &["for-each-ref", format, &local]).ok()?;
    let usual = format!("origin/{branch}");
    let remote = if !known.is_empty() {
        known
    } else if branches.remote.iter().any(|(name, _)| *name == usual) {
        format!("refs/remotes/{usual}")
    } else {
        return None;
    };
    let both = format!("{local}...{remote}");
    let args = ["rev-list", "--left-right", "--count", &both, "--"];
    let counts = git(root, &args).ok()?;
    let (ahead, behind) = counts.split_once('\t')?;
    let name = remote.strip_prefix("refs/remotes/");
    let name = name.or(remote.strip_prefix("refs/heads/"));
    Some(Upstream {
        name: reveal(name.unwrap_or(&remote)),
        ahead: ahead.parse().ok()?,
        behind: behind.parse().ok()?,
    })
}

/// The newest commits of these branches, and whether there are more.
fn list(root: &Path, tips: &[&str], count: usize) -> Result<(Vec<Commit>, bool)> {
    let format = "--format=%m%x1f%H%x1f%P%x1f%ct%x1f%aN%x1f%s";
    // One more, to know that there are more.
    let most = format!("--max-count={}", count + 1);
    let args = [
        &OFFLINE[..],
        &[
            "log",
            "-z",
            "--date-order",
            "--no-show-signature",
            "--encoding=UTF-8",
            format,
            &most,
        ],
        tips,
        &["--"],
    ];
    let ran = try_git(root, &args.concat(), None)?;
    if !ran.is_success {
        return Err(ran.failure());
    }
    let lines = ran.output.split(|byte| *byte == 0);
    let mut commits: Vec<Commit> = lines
        .filter_map(|line| parse(&String::from_utf8_lossy(line)))
        .collect();
    let has_more = commits.iter().filter(|commit| !commit.is_edge).count() > count;
    if has_more {
        commits.truncate(count);
    }
    Ok((commits, has_more))
}

fn parse(line: &str) -> Option<Commit> {
    let mut parts = line.splitn(6, SEPARATOR);
    let is_edge = parts.next()? == "-";
    let id = parts.next()?.to_owned();
    let parents = parts.next()?.split_whitespace();
    Some(Commit {
        id,
        // What is below an edge is not in the list.
        parents: parents.filter(|_| !is_edge).map(str::to_owned).collect(),
        time: parts.next()?.parse().ok()?,
        author: reveal(parts.next()?),
        title: reveal(parts.next()?),
        refs: Vec::new(),
        card: None,
        is_main: is_edge,
        is_edge,
    })
}

/// The commits of one card, and those that it is based on.
fn list_card(root: &Path, from: &str, head: &str, count: usize) -> Result<(Vec<Commit>, bool)> {
    for id in [from, head] {
        if !asks(root, &["cat-file", "-e", &format!("{id}^{{commit}}")])? {
            return Ok((Vec::new(), false));
        }
    }
    let found = list(root, &["--boundary", head, &format!("^{from}")], count)?;
    if !found.0.is_empty() {
        return Ok(found);
    }
    // It has only begun.
    let (mut commits, _) = list(root, &["--no-walk", head], 1)?;
    for commit in &mut commits {
        commit.parents.clear();
        commit.is_edge = true;
        commit.is_main = true;
    }
    Ok((commits, false))
}

/// Finds the commits that were made for a card. Its branch goes on with the first parent of
/// every commit, until it gets to one that was there before.
fn trace(
    commits: &mut [Commit],
    index: &Index,
    card: &Known,
    from: &str,
    head: &str,
) -> Option<Traced> {
    let mut at = *index.get(head)?;
    let mut before = vec![false; commits.len()];
    // If it is not in the list, nothing that comes before it is.
    let mut open: Vec<usize> = index.get(from).copied().into_iter().collect();
    while let Some(next) = open.pop() {
        if !std::mem::replace(&mut before[next], true) {
            let parents = commits[next].parents.iter();
            open.extend(parents.filter_map(|id| index.get(id)));
        }
    }
    let mut has_commits = false;
    let from = loop {
        let commit = &mut commits[at];
        if commit.is_edge && card.is_done && !has_commits {
            // This is about another card, and what this one was based on is not in the list.
            commit.card.get_or_insert(card.id);
            break None;
        }
        if commit.is_edge || before[at] {
            break Some(commit.id.clone());
        }
        has_commits = true;
        commit.card.get_or_insert(card.id);
        match commit.parents.first().and_then(|id| index.get(id)) {
            Some(next) => at = *next,
            None => break None,
        }
    };
    Some(Traced {
        card: card.id,
        head: head.to_owned(),
        from,
        has_commits,
        entered: None,
        is_dirty: false,
    })
}

/// Marks where the main branch has been. When the user accepts a card, it moves to the last
/// commit of that at once. So there it goes on with the commit where it was before, and not
/// with the work on the card, which is the first parent.
fn follow_main(commits: &mut [Commit], index: &Index, cards: &[Known], tip: &str) {
    let accepted: HashMap<&str, &str> = cards
        .iter()
        .filter(|card| card.is_done)
        .map(|card| (&*card.work.head, &*card.work.from))
        .collect();
    let mut before = None;
    let mut next = index.get(tip).copied();
    while let Some(at) = next {
        let commit = &mut commits[at];
        commit.is_main = true;
        before = accepted.get(&*commit.id).copied().or(before);
        let parents = &commit.parents;
        let known = parents.iter().find(|id| Some(&***id) == before);
        next = known
            .or(parents.first())
            .and_then(|id| index.get(id))
            .copied();
    }
}

/// Git writes down where a branch was, but not for ever, and not everywhere.
fn find_times(root: &Path, cards: &[Known], traced: &mut [Traced]) {
    let mut moves: HashMap<&str, HashMap<String, i64>> = HashMap::new();
    for card in cards.iter().filter(|card| card.is_done) {
        let Some(place) = traced.iter_mut().find(|it| it.card == card.id) else {
            continue;
        };
        let base = &*card.work.base;
        let known = moves.entry(base).or_insert_with(|| moves_of(root, base));
        place.entered = known.get(&card.work.head).copied();
    }
}

/// When a branch has come to a commit for the first time.
fn moves_of(root: &Path, branch: &str) -> HashMap<String, i64> {
    let name = format!("refs/heads/{branch}");
    let args = [
        "log",
        "-g",
        "--date=unix",
        "--format=%H %gd",
        MAX_MOVES,
        &name,
        "--",
    ];
    let args = [&OFFLINE[..], &args].concat();
    let lines = git(root, &args).unwrap_or_default();
    let moves = lines.lines().filter_map(|line| {
        let (id, place) = line.split_once(' ')?;
        let (_, time) = place.rsplit_once("@{")?;
        Some((id.to_owned(), time.strip_suffix('}')?.parse().ok()?))
    });
    // The newest one comes first, so the oldest one stays.
    moves.collect()
}

/// What was changed with one commit. A merge shows what it has brought to its branch.
pub fn details(root: &Path, id: &str) -> Result<Details> {
    let files = versions(root, id)?.list()?;
    let args = [
        "log",
        "-1",
        "--no-show-signature",
        "--encoding=UTF-8",
        "--format=%b",
        id,
        "--",
    ];
    let body = git(root, &[&OFFLINE[..], &args].concat())?;
    let body: String = reveal(body.trim()).chars().take(MAX_BODY).collect();
    Ok(Details { body, files })
}

/// The lines of one of these files. `None` if there is nothing to show.
pub fn diff(root: &Path, id: &str, path: &str) -> Option<Diff> {
    versions(root, id).ok()?.diff(path)
}

fn versions(root: &Path, id: &str) -> Result<Versions> {
    // Not a name, and not an option either.
    let is_id = matches!(id.len(), 40 | 64) && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !is_id {
        return Err(Failure::from(Problem::Git));
    }
    let id = git(
        root,
        &["rev-parse", "--verify", "-q", &format!("{id}^{{commit}}")],
    )?;
    let parent = format!("{id}^1^{{commit}}");
    let from = match git(root, &["rev-parse", "--verify", "-q", &parent]) {
        Ok(parent) => parent,
        // Before the first commit, there was nothing.
        Err(_) => {
            let args = ["hash-object", "-t", "tree", "--stdin"];
            let ran = try_git(root, &args, Some(b""))?;
            if !ran.is_success {
                return Err(ran.failure());
            }
            ran.text()
        }
    };
    Ok(Versions {
        folder: root.into(),
        from,
        to: Some(id),
        draft: None,
        secret: Vec::new(),
        is_offline: true,
    })
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
