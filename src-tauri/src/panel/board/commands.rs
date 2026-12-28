//! What the panel can ask for on the board.

use std::{path::PathBuf, sync::mpsc};

use serde::{Deserialize, Serialize};
use tauri::State;

use super::{
    CardId, Details, Draft, Input,
    repo::{
        self, Problem,
        history::{self, Filter, History, Known},
    },
};
use crate::{
    panel::{
        Panel,
        changes::Diff,
        office::{self, change_view},
        view::ChangeView,
    },
    team::TabId,
};

/// Matches `BoardAction` in src/panel/view.ts.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    Look,
    SetUpGit,
    Add {
        cards: Vec<Draft>,
    },
    Change {
        card: CardId,
        draft: Draft,
    },
    Move {
        card: CardId,
        before: Option<CardId>,
    },
    Start,
    SetAuto {
        on: bool,
    },
    Continue {
        card: CardId,
    },
    Solve {
        card: CardId,
    },
    Stop {
        card: CardId,
    },
    Test {
        card: CardId,
    },
    Accept {
        card: CardId,
    },
    Reject {
        card: CardId,
        wish: String,
    },
    Remove {
        card: CardId,
        with_branch: bool,
    },
    Dismiss,
}

impl From<Action> for Input {
    fn from(action: Action) -> Self {
        match action {
            Action::Look => Self::Look,
            Action::SetUpGit => Self::SetUpGit,
            Action::Add { cards } => Self::Add(cards),
            Action::Change { card, draft } => Self::Change(card, draft),
            Action::Move { card, before } => Self::Move(card, before),
            Action::Start => Self::Start,
            Action::SetAuto { on } => Self::SetAuto(on),
            Action::Continue { card } => Self::Continue(card),
            Action::Solve { card } => Self::Solve(card),
            Action::Stop { card } => Self::Stop(card),
            Action::Test { card } => Self::Test(card),
            Action::Accept { card } => Self::Accept(card),
            Action::Reject { card, wish } => Self::Reject(card, wish),
            Action::Remove { card, with_branch } => Self::Remove { card, with_branch },
            Action::Dismiss => Self::Dismiss,
        }
    }
}

/// For the board of the folder where this tab is.
#[tauri::command]
pub fn change_board(tab: TabId, action: Action, panel: State<'_, Panel>) {
    let input = office::Input::Board(tab, action.into());
    panel.desk().send(input);
}

fn find(panel: &Panel, tab: TabId, card: CardId) -> Option<Details> {
    let (sender, details) = mpsc::channel();
    let input = office::Input::Board(tab, Input::Find(card, sender));
    panel.desk().send(input);
    details.recv().ok()
}

/// The files that a card has changed, as the board has counted them. Nothing if git cannot
/// tell.
#[tauri::command(async)]
pub fn card_changes(tab: TabId, card: CardId, panel: State<'_, Panel>) -> Option<Vec<ChangeView>> {
    let Details {
        root,
        work,
        files,
        is_merged,
        ..
    } = find(&panel, tab, card)?;
    let files = match files {
        Some(files) => files,
        None => repo::changes(&root, &work?, is_merged).ok()?.files,
    };
    Some(files.iter().map(change_view).collect())
}

/// What a card has changed in one of them. Nothing if it cannot be shown.
#[tauri::command(async)]
pub fn card_diff(tab: TabId, card: CardId, path: String, panel: State<'_, Panel>) -> Option<Diff> {
    let Details {
        root,
        work,
        is_merged,
        ..
    } = find(&panel, tab, card)?;
    repo::diff(&root, &work?, is_merged, &path)
}

/// What is different in a file of the folder since the last commit. Nothing if it cannot be
/// shown.
#[tauri::command(async)]
pub fn uncommitted_diff(tab: TabId, path: String, panel: State<'_, Panel>) -> Option<Diff> {
    let (sender, root) = mpsc::channel();
    let input = office::Input::Board(tab, Input::Root(sender));
    panel.desk().send(input);
    repo::uncommitted_diff(&root.recv().ok()?, &path)
}

/// The folder of the board and its cards that have a branch, if the user trusts it.
fn traces(panel: &Panel, tab: TabId) -> Result<(PathBuf, Vec<Known>), Problem> {
    let (sender, traces) = mpsc::channel();
    let input = office::Input::Board(tab, Input::Traces(sender));
    panel.desk().send(input);
    traces.recv().map_err(|_| Problem::NoAccess)
}

/// The commits of the project. Nothing if they are still those of `version`.
#[tauri::command(async)]
pub fn history(
    tab: TabId,
    filter: Filter,
    count: usize,
    version: Option<String>,
    panel: State<'_, Panel>,
) -> Result<Option<History>, Problem> {
    let (root, cards) = traces(&panel, tab)?;
    let history = history::read(&root, &cards, filter, count, version.as_deref());
    history.map_err(|failure| failure.problem)
}

/// Something in the history that the user can open. Matches `Moment` in src/panel/view.ts.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Moment {
    Commit(String),
    /// What is in the worktree of a card, but in no commit.
    Draft(CardId),
}

/// Matches `MomentChanges` in src/panel/view.ts.
#[derive(Debug, Serialize)]
pub struct MomentView {
    /// What the commit says below its title.
    body: String,
    files: Vec<ChangeView>,
}

/// What was changed at this moment.
#[tauri::command(async)]
pub fn moment_changes(
    tab: TabId,
    moment: Moment,
    panel: State<'_, Panel>,
) -> Result<MomentView, Problem> {
    let (root, cards) = traces(&panel, tab)?;
    let details = match moment {
        Moment::Commit(id) => history::details(&root, &id),
        Moment::Draft(card) => place_of(&cards, card).and_then(|place| {
            Ok(history::Details {
                body: String::new(),
                files: repo::uncommitted_changes(&place)?,
            })
        }),
    };
    let details = details.map_err(|failure| failure.problem)?;
    Ok(MomentView {
        body: details.body,
        files: details.files.iter().map(change_view).collect(),
    })
}

/// The lines of one of these files. Nothing if they cannot be shown.
#[tauri::command(async)]
pub fn moment_diff(
    tab: TabId,
    moment: Moment,
    path: String,
    panel: State<'_, Panel>,
) -> Option<Diff> {
    let (root, cards) = traces(&panel, tab).ok()?;
    match moment {
        Moment::Commit(id) => history::diff(&root, &id, &path),
        Moment::Draft(card) => repo::uncommitted_diff(&place_of(&cards, card).ok()?, &path),
    }
}

fn place_of(cards: &[Known], card: CardId) -> Result<PathBuf, repo::Failure> {
    let card = cards
        .iter()
        .find(|known| known.id == card && !known.is_done);
    let place = card.map(|card| card.work.place.clone());
    place.ok_or(Problem::NoPlace.into())
}

/// What the tests have printed.
#[tauri::command(async)]
pub fn card_output(tab: TabId, card: CardId, panel: State<'_, Panel>) -> String {
    let details = find(&panel, tab, card);
    details.map(|details| details.output).unwrap_or_default()
}
