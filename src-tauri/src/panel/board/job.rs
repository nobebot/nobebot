//! What the app does for a board in the background, because it may take a while.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use super::{
    CardId,
    checks::{self, Outcome},
    repo::{self, Accepted, Caught, Failure, Work},
};
use crate::panel::changes::Change;
use repo::Changes;

#[derive(Debug)]
pub struct Job {
    /// The folder of the board.
    pub root: PathBuf,
    /// The number of `Running`, or 0 if nobody has to wait for it.
    pub number: u64,
    pub task: Task,
}

#[derive(Debug)]
pub enum Task {
    Look,
    SetUp,
    Prepare {
        home: PathBuf,
        id: u32,
        title: String,
        known: Option<Work>,
    },
    Finish {
        work: Work,
        message: String,
        /// Where somebody had to put two versions together.
        conflicts: Vec<String>,
        /// How the project was tested before the bot has changed it.
        commands: Vec<String>,
    },
    Test {
        work: Work,
        commands: Vec<String>,
        is_cancelled: Arc<AtomicBool>,
    },
    Accept {
        work: Work,
        message: String,
        has_tests: bool,
    },
    Remove {
        work: Work,
        message: String,
        with_branch: bool,
    },
    /// Only looks at what a card has changed.
    Compare {
        card: CardId,
        work: Work,
        is_merged: bool,
    },
    /// The same for the folder of the user.
    CompareFolder,
}

#[derive(Debug)]
pub enum Report {
    /// The branch of the user, if tasks can start.
    Looked(Result<String, Failure>),
    Prepared(Result<(Work, Vec<String>), Failure>),
    Finished(Result<(Caught, Vec<String>), Failure>),
    Tested(Outcome),
    Accepted(Result<Accepted, Failure>),
    Removed(Result<(), Failure>),
    Compared(CardId, Result<Changes, Failure>),
    ComparedFolder(Result<Vec<Change>, Failure>),
}

impl Job {
    /// May take a while, and tests may take very long.
    pub fn run(self) -> Report {
        let root = &self.root;
        match self.task {
            Task::Look => Report::Looked(repo::look(root)),
            Task::SetUp => Report::Looked(repo::set_up(root).and_then(|_| repo::look(root))),
            Task::Prepare {
                home,
                id,
                title,
                known,
            } => {
                let work = repo::prepare(root, &home, id, &title, known.as_ref());
                Report::Prepared(work.map(|work| {
                    let commands = checks::find(&work.folder);
                    (work, commands)
                }))
            }
            Task::Finish {
                work,
                message,
                conflicts,
                commands,
            } => Report::Finished(repo::finish(&work, &message, &conflicts).map(|caught| {
                let mut all = checks::find(&work.folder);
                // A bot does not get rid of the tests by removing them.
                all.extend(commands);
                let mut known = Vec::new();
                for command in all {
                    if !known.contains(&command) {
                        known.push(command);
                    }
                }
                (caught, known)
            })),
            Task::Test {
                work,
                commands,
                is_cancelled,
            } => {
                let outcome = checks::run(&work.folder, &commands, &is_cancelled);
                if let Err(failure) = repo::tidy(&work) {
                    eprintln!("could not tidy up after tests: {}", failure.detail);
                }
                Report::Tested(outcome)
            }
            Task::Accept {
                work,
                message,
                has_tests,
            } => Report::Accepted(repo::accept(root, &work, &message, has_tests)),
            Task::Remove {
                work,
                message,
                with_branch,
            } => Report::Removed(repo::remove(root, &work, &message, with_branch)),
            Task::Compare {
                card,
                work,
                is_merged,
            } => Report::Compared(card, repo::changes(root, &work, is_merged)),
            Task::CompareFolder => Report::ComparedFolder(repo::uncommitted_changes(root)),
        }
    }
}
