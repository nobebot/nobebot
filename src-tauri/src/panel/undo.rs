//! What the bots have done to the files, and how to take it back.
//!
//! Every change of a bot is remembered with the file before and after it. The
//! changes of the user are not: they show, because a file is then not as a bot
//! has left it. So nothing here is overwritten that was not written by a bot,
//! unless the user insists.

use std::{
    collections::HashMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;

use super::changes::{File, NoCopy, is_same};

#[derive(Debug, Default)]
pub struct Ledger {
    /// The messages of the user.
    tasks: Vec<String>,
    entries: Vec<Entry>,
    /// Where the entries of every file are, the oldest first.
    places: HashMap<PathBuf, Vec<usize>>,
    /// Counts the changes.
    clock: u64,
}

/// What the bots did to a file for one message, while nobody else changed it.
#[derive(Debug)]
struct Entry {
    /// The position in `tasks`.
    task: usize,
    path: PathBuf,
    before: Before,
    /// `None` if the file was gone.
    after: Option<File>,
    /// What ran at that time, if others could have changed the file meanwhile.
    during: Option<String>,
    /// The time of the last change.
    at: u64,
    /// In the end, everything is as it was.
    is_idle: bool,
}

#[derive(Clone, Debug)]
pub enum Before {
    Missing,
    File(File),
    /// Something may have been there, but nobody knows what.
    Unknown,
}

impl Before {
    pub fn file(&self) -> Option<&File> {
        match self {
            Self::File(file) => Some(file),
            Self::Missing | Self::Unknown => None,
        }
    }

    fn is(&self, file: Option<&File>) -> bool {
        !matches!(self, Self::Unknown) && is_same(self.file(), file)
    }
}

/// What the user wants to take back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// What the bots did to one file since the user last changed it.
    File(PathBuf),
    /// Everything from the last task that changed something.
    LastTask,
}

/// What would happen. The user has to agree to it first.
#[derive(Debug)]
pub struct Plan {
    pub files: Vec<Step>,
}

#[derive(Debug)]
pub struct Step {
    pub path: PathBuf,
    pub action: Action,
    pub obstacle: Option<Obstacle>,
    /// A command that has changed it. The user may have done so as well.
    pub during: Option<String>,
    /// The user has changed it between the changes of the bots, and that stays.
    pub keeps_yours: bool,
    /// The file when the user was asked.
    seen: Option<File>,
    before: Before,
    /// Positions in the ledger.
    entries: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// A bot has made it.
    Delete,
    /// A bot has deleted it.
    BringBack,
    Rewrite,
}

/// Why a file stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Obstacle {
    /// By the user, after the bots. The only one that they can overrule.
    ChangedSince,
    /// The user has changed it in the middle of the task.
    ChangedBetween,
    TooBig,
    Secret,
    Unreadable,
    /// It is not known what was there.
    Unknown,
    /// Now there is a folder or a link.
    NotAFile,
    /// The system did not allow it.
    Failed,
}

#[derive(Debug, Default)]
pub struct Report {
    pub done: Vec<PathBuf>,
    pub kept: Vec<(PathBuf, Obstacle)>,
}

impl Ledger {
    /// From now on, everything belongs to this message.
    pub fn begin(&mut self, text: &str) {
        self.tasks.push(text.to_owned());
    }

    /// The task that somebody works on now, or did last.
    pub fn task(&self) -> usize {
        self.tasks.len().saturating_sub(1)
    }

    /// The time of the last change.
    pub fn now(&self) -> u64 {
        self.clock
    }

    /// How a bot has left the file, if one has changed it since then.
    pub fn left_since(&self, time: u64, path: &Path) -> Option<Before> {
        let last = &self.entries[*self.places.get(path)?.last()?];
        (last.at > time).then(|| match &last.after {
            Some(file) => Before::File(file.clone()),
            None => Before::Missing,
        })
    }

    /// `during` is what ran at that time, if others could have changed the file
    /// meanwhile.
    pub fn record(
        &mut self,
        task: usize,
        path: PathBuf,
        before: Before,
        after: Option<File>,
        during: Option<String>,
    ) {
        if before.is(after.as_ref()) {
            return;
        }
        self.clock += 1;
        let places = self.places.entry(path.clone()).or_default();
        // The versions in between are of no use to anybody.
        if let Some(last) = places.last().map(|place| &mut self.entries[*place])
            && last.task == task
            && before.is(last.after.as_ref())
        {
            last.is_idle = last.before.is(after.as_ref());
            last.after = after;
            last.during = last.during.take().or(during);
            last.at = self.clock;
            return;
        }
        places.push(self.entries.len());
        self.entries.push(Entry {
            task,
            path,
            before,
            after,
            during,
            at: self.clock,
            is_idle: false,
        });
    }

    fn drop(&mut self, mut gone: Vec<usize>) {
        gone.sort_unstable();
        let mut index = 0;
        self.entries.retain(|_| {
            index += 1;
            gone.binary_search(&(index - 1)).is_err()
        });
        self.places.clear();
        for (place, entry) in self.entries.iter().enumerate() {
            let places = self.places.entry(entry.path.clone()).or_default();
            places.push(place);
        }
    }

    pub fn has(&self, path: &Path) -> bool {
        let mut places = self.places.get(path).into_iter().flatten();
        places.any(|place| !self.entries[*place].is_idle)
    }

    /// Whether a bot has changed the file for sure. Nothing if none has.
    pub fn is_sure(&self, path: &Path) -> Option<bool> {
        let places = self.places.get(path).into_iter().flatten();
        let entries = places.map(|place| &self.entries[*place]);
        let entries = entries.filter(|entry| !entry.is_idle);
        entries.map(|entry| entry.during.is_none()).max()
    }

    fn last(&self) -> Option<usize> {
        let entries = self.entries.iter().filter(|entry| !entry.is_idle);
        entries.map(|entry| entry.task).max()
    }

    /// The message that led to the last changes.
    pub fn last_task(&self) -> Option<&str> {
        self.tasks.get(self.last()?).map(String::as_str)
    }

    pub fn plan(&mut self, folder: &Path, target: &Target) -> Plan {
        loop {
            let steps = self.steps(folder, target);
            let is_done = |step: &Step| step.before.is(step.seen.as_ref()) && !step.is_taken();
            let (done, files): (Vec<Step>, Vec<Step>) = steps.into_iter().partition(is_done);
            if done.is_empty() {
                return Plan { files };
            }
            // Somebody has already put them back.
            self.drop(done.into_iter().flat_map(|step| step.entries).collect());
        }
    }

    fn steps(&self, folder: &Path, target: &Target) -> Vec<Step> {
        let last = self.last();
        let mut paths: Vec<&Path> = match target {
            Target::File(path) => vec![path],
            Target::LastTask => {
                let entries = self.entries.iter();
                let entries = entries.filter(|entry| Some(entry.task) == last && !entry.is_idle);
                entries.map(|entry| entry.path.as_path()).collect()
            }
        };
        paths.sort();
        paths.dedup();
        let task = last.filter(|_| *target == Target::LastTask);
        let steps = paths.into_iter();
        steps
            .filter_map(|path| self.step(folder, path, task))
            .collect()
    }

    /// `task` if only its changes count.
    fn step(&self, folder: &Path, path: &Path, task: Option<usize>) -> Option<Step> {
        let places = self.places.get(path)?.iter().rev();
        let entries = places.map(|&place| (place, &self.entries[place]));
        let mut entries = entries.filter(|(_, entry)| task.is_none_or(|task| entry.task == task));
        let (index, last) = entries.next()?;
        let (mut chain, mut first, mut is_broken) = (vec![index], last, false);
        for (index, entry) in entries {
            // Otherwise somebody else has changed it in between.
            if !first.before.is(entry.after.as_ref()) {
                is_broken = true;
                break;
            }
            chain.push(index);
            first = entry;
        }
        let during = chain
            .iter()
            .find_map(|&index| self.entries[index].during.clone());
        let seen = File::look(folder, path);
        let is_taken = seen.is_none() && folder.join(path).symlink_metadata().is_ok();
        let obstacle = match &first.before {
            _ if is_taken => Some(Obstacle::NotAFile),
            Before::Unknown => Some(Obstacle::Unknown),
            Before::File(file) if file.copy().is_err() => file.copy().err().map(Obstacle::from),
            _ if is_broken && task.is_some() => Some(Obstacle::ChangedBetween),
            _ if !is_same(last.after.as_ref(), seen.as_ref()) => Some(Obstacle::ChangedSince),
            _ => None,
        };
        let action = match (&first.before, &seen) {
            (Before::Missing | Before::Unknown, _) => Action::Delete,
            (Before::File(_), None) => Action::BringBack,
            (Before::File(_), Some(_)) => Action::Rewrite,
        };
        Some(Step {
            path: path.to_owned(),
            action,
            obstacle,
            during,
            keeps_yours: is_broken,
            seen,
            before: first.before.clone(),
            entries: chain,
        })
    }

    /// Does what the user has agreed to. With `force`, also to files that they
    /// have changed after the bots.
    pub fn undo(&mut self, folder: &Path, plan: Plan, force: bool) -> Report {
        let mut report = Report::default();
        let mut gone = Vec::new();
        let mut steps = plan.files;
        // A file may be where a folder has to be again.
        steps.sort_by_key(|step| step.action != Action::Delete);
        for step in steps {
            let is_overruled = force && step.obstacle == Some(Obstacle::ChangedSince);
            let result = match step.obstacle {
                Some(obstacle) if !is_overruled => Err(obstacle),
                // Not what the user has seen when they agreed.
                _ if !is_same(step.seen.as_ref(), File::look(folder, &step.path).as_ref()) => {
                    Err(Obstacle::ChangedSince)
                }
                _ => put_back(folder, &step.path, step.before.file()),
            };
            match result {
                Ok(()) => {
                    gone.extend(step.entries);
                    report.done.push(step.path);
                }
                Err(obstacle) => report.kept.push((step.path, obstacle)),
            }
        }
        self.drop(gone);
        report.done.sort();
        report.kept.sort_by(|one, other| one.0.cmp(&other.0));
        report
    }
}

impl Step {
    fn is_taken(&self) -> bool {
        self.obstacle == Some(Obstacle::NotAFile)
    }
}

impl From<NoCopy> for Obstacle {
    fn from(reason: NoCopy) -> Self {
        match reason {
            NoCopy::TooBig => Self::TooBig,
            NoCopy::Secret => Self::Secret,
            NoCopy::Unreadable => Self::Unreadable,
        }
    }
}

fn put_back(folder: &Path, path: &Path, file: Option<&File>) -> Result<(), Obstacle> {
    let target = folder.join(path);
    let is_there = match target.symlink_metadata() {
        Ok(metadata) if metadata.is_file() => true,
        Ok(_) => return Err(Obstacle::NotAFile),
        Err(_) => false,
    };
    if !is_in(folder, path) {
        return Err(Obstacle::NotAFile);
    }
    let result = match file {
        None if is_there => fs::remove_file(&target),
        None => Ok(()),
        Some(file) => {
            let bytes = file.copy().map_err(Obstacle::from)?;
            write(&target, bytes, file)
        }
    };
    result.map_err(|error| {
        eprintln!("could not take back a change: {error}");
        Obstacle::Failed
    })
}

/// A bot could have put a link where a folder was, and that may lead anywhere.
fn is_in(folder: &Path, path: &Path) -> bool {
    let is_plain = |part: Component| matches!(part, Component::Normal(_));
    let place = folder.join(path);
    let parents = place.ancestors().skip(1);
    let mut parents = parents.take_while(|parent| parent.starts_with(folder));
    path.components().all(is_plain)
        && parents.all(|parent| {
            let is_link = parent != folder && parent.is_symlink();
            !is_link && (parent.is_dir() || !parent.exists())
        })
}

/// Not directly, so that nothing is lost if it fails halfway.
fn write(target: &Path, bytes: &[u8], file: &File) -> io::Result<()> {
    let parent = target.parent().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(parent)?;
    let new = parent.join(format!(".nobebot-undo-{}", std::process::id()));
    let result = fs::write(&new, bytes)
        .and_then(|()| fs::set_permissions(&new, file.permissions().clone()))
        .and_then(|()| fs::rename(&new, target));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

#[cfg(test)]
#[path = "undo_tests.rs"]
mod tests;
