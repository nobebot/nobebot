//! The boards of all folders, and how the cards on them move on.
//!
//! Every card has a tab, like any other conversation. So everything that the user has
//! decided about consent, folders and trust holds there as well, and this only watches how
//! the work ends. What takes a while happens in the background, see `board::job`.

use std::sync::atomic::Ordering;

use super::*;
use crate::panel::{
    board::{
        Board, Card, CardId, Column, Compared, Details, Doing, Input as BoardInput, Lead, Planned,
        Running, Solving, Stop, Tests,
        job::{Job, Report, Task},
        repo::{self, Accepted, Caught, Changes, Conflict, Failure, Problem, Work, history},
    },
    changes::Change,
    chat::{End, MAX_CHANGES, reveal},
    folder::{Access, display},
    view::{BoardView, CardView, ChangeView, Notice, WorkFile, WorkState, WorkView},
};

/// So many done cards are compared when the user looks, because Changes shows them. Must
/// match `RECENT` in src/panel/project-changes.ts.
const RECENT: usize = 10;
/// So often a bot tries to put a card together with the branch of the user. Then the user
/// decides how it goes on.
const MAX_TRIES: u32 = 2;
/// How much a bot gets to read of what the tests have printed.
const MAX_PRINTED: usize = 3000;

/// Which card on which board.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    board: usize,
    card: CardId,
}

impl<W: World> Office<W> {
    /// The boards of the last time. The tabs are there already.
    pub(super) fn open_boards(&mut self) {
        for index in 0..self.boards.len() {
            self.boards[index].wake_up();
            for card in &mut self.boards[index].cards {
                card.tab = card
                    .tab
                    .filter(|tab| self.tabs.iter().any(|chat| chat.id() == *tab));
            }
            for card in self.boards[index].cards.clone() {
                self.trust_work(index, &card);
                self.dress(&card);
                // Older versions of the app have left them in a folder that is gone.
                self.close_if_done(&card);
            }
        }
    }

    /// Whoever trusts the folder of the board also trusts the worktree of a card.
    fn trust_work(&self, board: usize, card: &Card) {
        if let Some(work) = &card.work {
            let source = &self.boards[board].folder;
            self.trust
                .add_copy(&work.folder, source, &work.place, &work.origin);
        }
    }

    /// The conversation stays, but the worktree is gone, so nobody can go on there.
    fn close_if_done(&mut self, card: &Card) {
        if card.is_done()
            && let Some(chat) = card.tab.and_then(|tab| self.tab_mut(tab))
        {
            chat.leave_folder();
        }
    }

    /// The conversation about a card uses the model of the card.
    fn dress(&mut self, card: &Card) {
        let player = card.player.clone();
        if let Some(chat) = card.tab.and_then(|tab| self.tab_mut(tab)) {
            let bot = card.bot.filter(|bot| chat.team().bot(*bot).is_some());
            let bot = bot.unwrap_or(chat.team().boss().id);
            chat.swap(player.map(|player| (bot, player)));
        }
    }

    /// The card that a tab is about.
    fn card_of(&self, tab: TabId) -> Option<Place> {
        self.boards.iter().enumerate().find_map(|(board, it)| {
            let card = it.cards.iter().find(|card| card.tab == Some(tab))?;
            Some(Place {
                board,
                card: card.id,
            })
        })
    }

    pub(super) fn card_id(&self, tab: TabId) -> Option<CardId> {
        self.card_of(tab).map(|place| place.card)
    }

    pub(super) fn is_of_card(&self, tab: TabId) -> bool {
        self.card_of(tab).is_some()
    }

    pub(super) fn is_of_done_card(&self, tab: TabId) -> bool {
        let card = self.card_of(tab).and_then(|at| self.card(at));
        card.is_some_and(Card::is_done)
    }

    /// The folder of the user that a tab is about, also if it is about a card.
    pub(super) fn home_of(&self, tab: TabId) -> Option<PathBuf> {
        match self.card_of(tab) {
            Some(place) => Some(self.boards[place.board].folder.clone()),
            None => self.tab(tab)?.folder().map(Path::to_owned),
        }
    }

    fn card(&self, at: Place) -> Option<&Card> {
        self.boards[at.board].card(at.card)
    }

    fn card_mut(&mut self, at: Place) -> Option<&mut Card> {
        self.boards[at.board].card_mut(at.card)
    }

    fn chat_of(&self, card: &Card) -> Option<&Chat<W::Outside>> {
        self.tab(card.tab?)
    }

    fn is_worked_on(&self, card: &Card) -> bool {
        self.chat_of(card).is_some_and(Chat::is_busy)
    }

    fn is_resting(&self, card: &Card) -> bool {
        card.job.is_none() && !self.is_worked_on(card)
    }

    /// Whether the app itself does something for a board.
    pub(super) fn has_jobs(&self) -> bool {
        let mut boards = self.boards.iter();
        boards.any(|board| board.cards.iter().any(|card| card.job.is_some()))
    }

    /// Nobody writes to a bot while its files are being tested or brought away.
    pub(super) fn has_job(&self, tab: TabId) -> bool {
        let card = self.card_of(tab).and_then(|at| self.card(at));
        card.is_some_and(|card| card.job.is_some())
    }

    /// Whether a card of this folder is being worked on.
    pub(super) fn is_used_by_cards(&self, folder: &Path) -> bool {
        let mut boards = self.boards.iter().filter(|board| board.is_for(folder));
        boards.any(|board| board.cards.iter().any(|card| !self.is_resting(card)))
    }

    /// Their tabs are gone.
    pub(super) fn forget_tabs(&mut self, tabs: &[TabId]) {
        for board in &mut self.boards {
            for card in &mut board.cards {
                if card.tab.is_some_and(|tab| tabs.contains(&tab)) {
                    card.tab = None;
                    board.is_unsaved = true;
                }
            }
        }
    }

    /// Writes down what is new.
    pub(super) fn save_boards(&mut self) {
        for board in &mut self.boards {
            if std::mem::take(&mut board.is_unsaved) {
                self.world.save_board(board);
            }
        }
    }

    pub(super) fn board_input(&mut self, tab: TabId, input: BoardInput) {
        let Some(root) = self.home_of(tab) else {
            return;
        };
        let board = self.board_for(root);
        let at = |card| Place { board, card };
        match input {
            BoardInput::Look => {
                self.look(board, Task::Look);
                // Somebody may have changed something in the worktrees.
                let cards = self.boards[board].cards.iter();
                let open =
                    cards.filter(|card| matches!(card.column, Column::Progress | Column::Review));
                // What was merged stays as it is.
                let done = self.boards[board].cards.iter().rev();
                let done = done.filter(|card| card.is_done()).take(RECENT);
                let done = done.filter(|card| !matches!(card.compared.known, Some(Ok(_))));
                let cards: Vec<CardId> = open.chain(done).map(|card| card.id).collect();
                for card in cards {
                    self.compare(at(card));
                }
            }
            BoardInput::SetUpGit if self.is_closed(board) => {}
            BoardInput::SetUpGit => self.look(board, Task::SetUp),
            BoardInput::Add(drafts) => {
                if let Some(team) = self.tab(tab).map(|chat| chat.team().id) {
                    for draft in drafts {
                        self.boards[board].add(draft, team);
                    }
                }
            }
            BoardInput::Change(card, draft) => {
                if let Some(team) = self.tab(tab).map(|chat| chat.team().id) {
                    self.boards[board].change(card, draft, team);
                }
            }
            BoardInput::Move(card, before) => self.boards[board].arrange(card, before),
            BoardInput::Start => {
                if let Some(card) = self.boards[board].next() {
                    self.start(at(card));
                }
            }
            BoardInput::SetAuto(is_auto) => {
                self.boards[board].is_auto = is_auto && !self.is_closed(board);
                self.boards[board].stopped_by = None;
            }
            BoardInput::Continue(card) => {
                let is_possible = |card: &Card| {
                    card.column == Column::Progress && card.stop.is_some() && self.is_resting(card)
                };
                if self.card(at(card)).is_some_and(is_possible) {
                    self.start(at(card));
                }
            }
            BoardInput::Solve(card) => {
                let is_possible = |card: &Card| {
                    matches!(card.column, Column::Progress | Column::Review)
                        && card.has_conflict()
                        && card.stop.is_some()
                        && self.is_resting(card)
                };
                if self.card(at(card)).is_some_and(is_possible) {
                    self.forget_tries(at(card));
                    self.start(at(card));
                }
            }
            BoardInput::Stop(card) => self.stop_card(at(card)),
            BoardInput::Test(card) => {
                let is_possible = |card: &Card| {
                    card.column == Column::Review
                        && !card.commands.is_empty()
                        && self.is_resting(card)
                };
                if self.card(at(card)).is_some_and(is_possible) {
                    self.test(at(card));
                }
            }
            BoardInput::Accept(card) => self.accept(at(card)),
            BoardInput::Reject(card, wish) => self.reject(at(card), &wish),
            BoardInput::Remove { card, with_branch } => self.remove_card(at(card), with_branch),
            BoardInput::Dismiss => {
                self.boards[board].news.clear();
                self.boards[board].is_unsaved = true;
            }
            BoardInput::Find(card, answer) => {
                if let Some(it) = self.card(at(card)) {
                    let files = match &it.compared.known {
                        Some(Ok(changes)) => Some(changes.files.clone()),
                        _ => None,
                    };
                    let is_known = files.is_some();
                    // Only fails when nobody waits any more.
                    let _ = answer.send(Details {
                        root: self.boards[board].folder.clone(),
                        work: it.work.clone(),
                        files,
                        is_merged: it.is_done(),
                        output: it.output.clone(),
                    });
                    if !is_known {
                        // The board has to say the same.
                        self.compare(at(card));
                    }
                }
            }
            BoardInput::Root(answer) => {
                let root = self.boards[board].folder.clone();
                if self.trust.trusts(&root) {
                    let _ = answer.send(root);
                }
            }
            BoardInput::Traces(answer) => {
                let board = &self.boards[board];
                if self.trust.trusts(&board.folder) {
                    let cards = board.cards.iter().filter_map(|card| {
                        Some(history::Known {
                            id: card.id,
                            work: card.work.clone()?,
                            is_done: card.is_done(),
                        })
                    });
                    let _ = answer.send((board.folder.clone(), cards.collect()));
                }
            }
            BoardInput::Boss(answer) => {
                if let Some(chat) = self.tab(tab) {
                    let cards = self.boards[board].cards.iter();
                    let planned = cards.filter(|card| card.column != Column::Done);
                    let _ = answer.send(Lead {
                        root: self.boards[board].folder.clone(),
                        boss: chat.own_team().boss().clone(),
                        planned: planned
                            .map(|card| Planned {
                                title: card.title.clone(),
                                files: card.files.clone(),
                            })
                            .collect(),
                    });
                }
            }
        }
    }

    fn board_for(&mut self, root: PathBuf) -> usize {
        let known = self.boards.iter().position(|board| board.is_for(&root));
        known.unwrap_or_else(|| {
            self.boards.push(Board::new(root));
            self.boards.len() - 1
        })
    }

    /// Why nobody may do anything for this board, if the user has closed its folder.
    fn closed(&self, board: &Board) -> Option<Problem> {
        match self.trust.rule(&board.folder).access {
            Access::Normal | Access::Unasked => None,
            Access::ReadOnly => Some(Problem::ReadOnly),
            Access::Closed => Some(Problem::NoAccess),
        }
    }

    fn is_closed(&self, board: usize) -> bool {
        self.closed(&self.boards[board]).is_some()
    }

    /// The bots have been told already.
    pub(super) fn board_access_changed(&mut self) {
        for board in 0..self.boards.len() {
            let is_closed = self.is_closed(board);
            if is_closed {
                self.boards[board].is_auto = false;
            }
            let cards: Vec<CardId> = self.boards[board]
                .cards
                .iter()
                .map(|card| card.id)
                .collect();
            for card in cards {
                let at = Place { board, card };
                let Some(card) = self.card(at) else {
                    continue;
                };
                let is_testing = card
                    .job
                    .as_ref()
                    .is_some_and(|job| job.what == Doing::Testing);
                let is_waiting = card.column == Column::Review
                    && card.tests == Tests::Waiting
                    && self.is_resting(card);
                if is_closed && is_testing {
                    self.stop_card(at);
                } else if !is_closed && is_waiting && self.may_test(card) {
                    self.test(at);
                }
            }
        }
    }

    /// Whether the tests of a card may run without a question.
    fn may_test(&self, card: &Card) -> bool {
        let chat = self.chat_of(card).filter(|_| !card.commands.is_empty());
        chat.is_some_and(|chat| card.commands.iter().all(|command| chat.may_test(command)))
    }

    fn look(&mut self, board: usize, task: Task) {
        if std::mem::replace(&mut self.boards[board].is_looking, true) {
            return;
        }
        let root = self.boards[board].folder.clone();
        self.world.work(Job {
            root,
            number: 0,
            task,
        });
    }

    /// Finds out what a card has changed. Nobody has to wait for it.
    fn compare(&mut self, at: Place) {
        let board = &mut self.boards[at.board];
        let mut cards = board.cards.iter_mut();
        let Some(card) = cards.find(|card| card.id == at.card) else {
            return;
        };
        let Some(work) = card.work.clone() else {
            return;
        };
        if !card.compared.begin() {
            return;
        }
        let task = Task::Compare {
            card: card.id,
            work,
            is_merged: card.is_done(),
        };
        let root = board.folder.clone();
        self.world.work(Job {
            root,
            number: 0,
            task,
        });
    }

    /// The same for what is not committed in the folder of the user.
    fn compare_folder(&mut self, board: usize) {
        let board = &mut self.boards[board];
        // The project can tell git to run programs.
        if !self.trust.trusts(&board.folder) {
            board.uncommitted.known = None;
        } else if board.uncommitted.begin() {
            self.world.work(Job {
                root: board.folder.clone(),
                number: 0,
                task: Task::CompareFolder,
            });
        }
    }

    /// Something may be different where this tab works.
    pub(super) fn compare_tab(&mut self, tab: TabId) {
        if let Some(at) = self.card_of(tab) {
            self.compare(at);
        } else if let Some(root) = self.home_of(tab) {
            let board = self.board_for(root);
            self.compare_folder(board);
        }
    }

    fn compared_folder(&mut self, board: usize, result: Result<Vec<Change>, Failure>) {
        let uncommitted = &mut self.boards[board].uncommitted;
        let is_outdated = uncommitted.end();
        match result {
            Ok(files) => uncommitted.known = Some(Ok(files)),
            // As for a card, see below.
            Err(Failure { problem, .. })
                if matches!(uncommitted.known, Some(Ok(_)))
                    && !matches!(problem, Problem::NoGit | Problem::NoCommit) => {}
            Err(failure) => uncommitted.known = Some(Err(failure.problem)),
        }
        if is_outdated {
            self.compare_folder(board);
        }
    }

    /// What is not committed in the folder of the user, wherever they are.
    pub(super) fn uncommitted(&self) -> Option<&Compared<Vec<Change>>> {
        let root = self.home_of(self.current)?;
        let board = self.boards.iter().find(|board| board.is_for(&root))?;
        Some(&board.uncommitted)
    }

    fn compared(&mut self, at: Place, result: Result<Changes, Failure>) {
        let board = &mut self.boards[at.board];
        let mut cards = board.cards.iter_mut();
        let Some(card) = cards.find(|card| card.id == at.card) else {
            return;
        };
        let is_done = card.is_done();
        let is_outdated = card.compared.end();
        match result {
            Ok(changes) => {
                // The board and the list of files never say something different.
                let size = repo::size(&changes.files);
                if card.size != size {
                    card.size = size;
                    board.is_unsaved = true;
                }
                if !is_outdated && !card.is_behind && card.job.is_none() {
                    board.is_unsaved |= follow_conflicts(card, changes.conflicts.as_deref());
                }
                card.compared.known = Some(Ok(changes));
            }
            // Somebody may be in the middle of something, so what is known stays.
            Err(_) if !is_done && matches!(card.compared.known, Some(Ok(_))) => {}
            Err(failure) => card.compared.known = Some(Err(failure.problem)),
        }
        if is_outdated {
            self.compare(at);
        }
    }

    /// Begins something in the background.
    fn begin(&mut self, at: Place, what: Doing, task: impl FnOnce(&Card, &Running) -> Task) {
        self.last_job += 1;
        let running = Running {
            number: self.last_job,
            what,
            is_cancelled: Default::default(),
        };
        let root = self.boards[at.board].folder.clone();
        if let Some(card) = self.card_mut(at) {
            let task = task(card, &running);
            let number = running.number;
            card.job = Some(running);
            self.world.work(Job { root, number, task });
        }
    }

    fn start(&mut self, at: Place) {
        if self.is_closed(at.board) {
            self.boards[at.board].is_auto = false;
            return;
        }
        let Some(home) = self.world.home_for(&self.boards[at.board].folder) else {
            return;
        };
        self.boards[at.board].problem = None;
        self.boards[at.board].stopped_by = None;
        if self
            .card(at)
            .is_some_and(|card| card.column == Column::Queue)
        {
            self.boards[at.board].put(at.card, Column::Progress);
        }
        self.begin(at, Doing::Preparing, |card, _| Task::Prepare {
            home,
            id: card.id.0,
            title: card.title.clone(),
            known: card.work.clone(),
        });
    }

    /// The bot gets the task.
    fn hand_out(&mut self, at: Place) {
        let Some(card) = self.card(at).cloned() else {
            return;
        };
        let Some(work) = &card.work else {
            return;
        };
        if self.is_closed(at.board) {
            // Since the preparations have begun.
            return self.hold(at, Stop::Stopped);
        }
        self.trust_work(at.board, &card);
        // The team may be gone.
        let team = if self.teams.contains(&card.team) {
            card.team
        } else {
            self.teams[0]
        };
        let known = card.tab.filter(|tab| self.tab(*tab).is_some());
        let tab = known.unwrap_or_else(|| {
            let team = self.tabs_of(team).next().expect("every team has a tab");
            let team = team.own_team();
            self.add_tab(team, Some(work.folder.clone()))
        });
        let note = note(&card, work);
        if let Some(card) = self.card_mut(at) {
            card.tab = Some(tab);
            card.team = team;
            card.tests = Tests::Unknown;
            card.stop = None;
            card.is_waiting = false;
        }
        if card.column != Column::Progress {
            self.boards[at.board].put(at.card, Column::Progress);
        }
        self.dress(&self.card(at).expect("it is there").clone());
        let Some(chat) = self.tab_mut(tab) else {
            return;
        };
        let text = if chat.is_empty() {
            chat.handle(chat::Input::Name(card.title.clone()));
            card.task()
        } else {
            match &card.wish {
                Some(wish) if !wish.is_empty() => format!("{}\n\n{wish}", card.title),
                _ => card.title.clone(),
            }
        };
        let boss = chat.team().boss().id;
        let room = card
            .bot
            .filter(|bot| *bot != boss && chat.team().bot(*bot).is_some());
        chat.handle(chat::Input::Show(room));
        chat.handle(chat::Input::RefreshFolder);
        // What is left from before says nothing about this task.
        chat.take_end();
        chat.handle(chat::Input::Task { room, text, note });
        if chat.is_busy() {
            if let Some(card) = self.card_mut(at) {
                card.wish = None;
            }
        } else if let Some(end) = chat.take_end() {
            self.ended(at, end);
        } else {
            // There are programs in the project that the user has not agreed to, or
            // they do not trust the folder any more.
            let engine = chat.team().boss().engine;
            let stop = Stop::Failed {
                notice: Notice::NotTrusted,
                engine,
                detail: None,
            };
            self.hold(at, stop);
        }
    }

    /// Nobody goes on with a card, and with no other either.
    fn hold(&mut self, at: Place, stop: Stop) {
        // The bot may ask, and the user answers there.
        let is_end = stop != Stop::Question;
        if let Some(card) = self.card_mut(at) {
            card.stop = Some(stop);
        }
        if is_end {
            self.end_auto(at);
        }
        self.tell_about(at);
    }

    fn end_auto(&mut self, at: Place) {
        let board = &mut self.boards[at.board];
        if std::mem::take(&mut board.is_auto) {
            board.stopped_by = Some(at.card);
        }
    }

    /// The user reads it when they are back.
    fn tell_about(&mut self, at: Place) {
        let is_watched = self.world.is_watched();
        let board = &mut self.boards[at.board];
        if !is_watched && !board.news.contains(&at.card) {
            board.news.push(at.card);
            board.is_unsaved = true;
        }
    }

    /// The bots are done with what they had to do.
    fn ended(&mut self, at: Place, end: End) {
        match end {
            End::Done => {
                if let Some(solving) = self.card_mut(at).and_then(|card| card.solving.as_mut()) {
                    solving.tries += 1;
                }
                self.finish(at, Doing::Finishing);
            }
            End::Question => self.hold(at, Stop::Question),
            End::Stopped => self.hold(at, Stop::Stopped),
            End::Failed {
                notice,
                engine,
                detail,
            } => self.hold(
                at,
                Stop::Failed {
                    notice,
                    engine,
                    detail,
                },
            ),
        }
    }

    /// Everything goes on the branch of the card, together with what is new on the one of the
    /// user.
    fn finish(&mut self, at: Place, what: Doing) {
        if self.card(at).is_none_or(|card| card.work.is_none()) {
            return;
        }
        if let Some(card) = self.card_mut(at) {
            card.is_behind = false;
        }
        self.begin(at, what, |card, _| Task::Finish {
            work: card.work.clone().expect("just checked"),
            message: card.title.clone(),
            conflicts: match &card.solving {
                Some(solving) => solving.files.clone(),
                None => Vec::new(),
            },
            commands: card.commands.clone(),
        });
    }

    /// The branch of the user has changed the same, so a bot has to put both together.
    fn conflicted(&mut self, at: Place, conflict: Conflict) {
        let Conflict {
            with,
            files,
            theirs,
        } = conflict;
        let Some(card) = self.card_mut(at) else {
            return;
        };
        // Something new of the user is a conflict of its own.
        let known = card.solving.take().filter(|solving| solving.with == with);
        card.solving = Some(Solving {
            with,
            files,
            theirs,
            tries: known.map_or(0, |solving| solving.tries),
        });
        card.tests = Tests::Unknown;
        self.solve(at);
    }

    /// Two versions are not together yet, or the tests say that something got lost.
    fn solve(&mut self, at: Place) {
        let Some(card) = self.card(at) else {
            return;
        };
        let Some(solving) = &card.solving else {
            return;
        };
        // What the user wants comes first.
        if solving.tries < MAX_TRIES || card.wish.is_some() {
            return self.hand_out(at);
        }
        let files: Vec<String> = solving.files.iter().map(|file| reveal(file)).collect();
        if !files.is_empty() && card.column != Column::Progress {
            self.boards[at.board].put(at.card, Column::Progress);
        }
        self.hold(at, Stop::Unsolved { files });
    }

    /// The user wants it once more.
    fn forget_tries(&mut self, at: Place) {
        if let Some(solving) = self.card_mut(at).and_then(|card| card.solving.as_mut()) {
            solving.tries = 0;
        }
    }

    /// The branch of the user has moved on, so the other cards may not fit any more.
    fn fall_behind(&mut self, at: Place) {
        let Some(base) = self.card(at).and_then(|card| card.work.as_ref()) else {
            return;
        };
        let base = base.base.clone();
        for card in &mut self.boards[at.board].cards {
            let is_open = matches!(card.column, Column::Progress | Column::Review);
            if is_open && card.work.as_ref().is_some_and(|work| work.base == base) {
                card.is_behind = true;
            }
        }
    }

    /// Looks whether the next card in review still fits to the branch of the user. Only one
    /// at a time, so that not all bots begin at once.
    fn catch_up(&mut self, board: usize) {
        let cards = &self.boards[board].cards;
        let is_at_it = |card: &Card| {
            !self.is_resting(card) && (card.column == Column::Review || card.solving.is_some())
        };
        let is_allowed = !self.is_closed(board) && self.trust.trusts(&self.boards[board].folder);
        if !is_allowed || cards.iter().any(is_at_it) {
            return;
        }
        let mut cards = cards.iter();
        let is_next = |card: &&Card| card.is_behind && card.column == Column::Review;
        if let Some(card) = cards.find(is_next).map(|card| card.id) {
            self.finish(Place { board, card }, Doing::Updating);
        }
    }

    fn test(&mut self, at: Place) {
        if !self.is_closed(at.board) && self.card(at).is_some_and(|card| card.work.is_some()) {
            self.begin(at, Doing::Testing, |card, running| Task::Test {
                work: card.work.clone().expect("just checked"),
                commands: card.commands.clone(),
                is_cancelled: running.is_cancelled.clone(),
            });
        }
    }

    fn stop_card(&mut self, at: Place) {
        let Some(card) = self.card(at) else {
            return;
        };
        match &card.job {
            Some(job) if job.what == Doing::Testing => {
                job.is_cancelled.store(true, Ordering::Relaxed);
            }
            // The others are done in a moment.
            Some(_) => {}
            None => {
                if let Some(chat) = card.tab.and_then(|tab| self.tab_mut(tab)) {
                    chat.handle(chat::Input::Stop);
                }
            }
        }
    }

    fn accept(&mut self, at: Place) {
        let is_possible = |card: &Card| card.is_acceptable() && self.is_resting(card);
        // It would change the files there.
        if self.is_closed(at.board) || !self.card(at).is_some_and(is_possible) {
            return;
        }
        // Files change in the folder of the user, so nobody else may work there.
        let root = self.boards[at.board].folder.clone();
        let is_used = |chat: &Chat<W::Outside>| {
            chat.is_busy() && chat.folder().is_some_and(|folder| is_shared(folder, &root))
        };
        if self.tabs.iter().any(is_used) {
            if let Some(card) = self.card_mut(at) {
                card.stop = Some(Stop::Busy);
            }
            return;
        }
        self.rest(at);
        self.begin(at, Doing::Accepting, |card, _| Task::Accept {
            work: card.work.clone().expect("it is acceptable"),
            message: card.title.clone(),
            has_tests: card.tests != Tests::Missing,
        });
    }

    /// Ends the programs that still have the worktree open.
    fn rest(&mut self, at: Place) {
        let tab = self.card(at).and_then(|card| card.tab);
        if let Some(chat) = tab.and_then(|tab| self.tab_mut(tab)) {
            chat.rest();
        }
    }

    fn reject(&mut self, at: Place, wish: &str) {
        let is_possible = |card: &Card| {
            let is_there = match card.column {
                Column::Progress => card.stop.is_some(),
                Column::Review => true,
                Column::Queue | Column::Done => false,
            };
            is_there && self.is_resting(card)
        };
        if !self.card(at).is_some_and(is_possible) {
            return;
        }
        self.rest(at);
        self.boards[at.board].put(at.card, Column::Queue);
        if let Some(card) = self.card_mut(at) {
            card.wish = Some(crate::team::clean_job(wish));
            card.tests = Tests::Unknown;
            if !card.has_conflict() {
                card.stop = None;
            }
        }
        self.forget_tries(at);
    }

    fn remove_card(&mut self, at: Place, with_branch: bool) {
        let is_possible = |card: &Card| self.is_resting(card);
        if !self.card(at).is_some_and(is_possible) {
            return;
        }
        if self.card(at).is_some_and(|card| card.work.is_none()) {
            return self.drop_card(at);
        }
        self.rest(at);
        self.begin(at, Doing::Removing, |card, _| Task::Remove {
            work: card.work.clone().expect("just checked"),
            message: card.title.clone(),
            with_branch,
        });
    }

    fn drop_card(&mut self, at: Place) {
        let tab = self.card(at).and_then(|card| card.tab);
        let index = self.tabs.iter().position(|chat| Some(chat.id()) == tab);
        if let Some(index) = index {
            let team = self.tabs[index].team().id;
            self.drop_tab(index);
            if Some(self.current) == tab {
                self.show(self.open_tab(team));
            }
        }
        self.boards[at.board].remove(at.card);
    }

    /// Something in the background is done.
    pub(super) fn worked(&mut self, root: &Path, number: u64, report: Report) {
        let Some(board) = self.boards.iter().position(|board| board.folder == root) else {
            return;
        };
        if let Report::Looked(result) = report {
            let it = &mut self.boards[board];
            it.is_looking = false;
            it.problem = result
                .as_ref()
                .err()
                .map(|failure| (failure.problem, failure.detail.clone()));
            it.branch = result.ok();
            return self.compare_folder(board);
        }
        if let Report::ComparedFolder(result) = report {
            return self.compared_folder(board, result);
        }
        if let Report::Compared(card, result) = report {
            return self.compared(Place { board, card }, result);
        }
        let mut cards = self.boards[board].cards.iter();
        let is_it = |card: &&Card| card.job.as_ref().is_some_and(|job| job.number == number);
        let Some(card) = cards.find(is_it).map(|card| card.id) else {
            return;
        };
        let at = Place { board, card };
        let Some(card) = self.card_mut(at) else {
            return;
        };
        let doing = card.job.take().map(|job| job.what);
        match report {
            Report::Looked(_) | Report::Compared(..) | Report::ComparedFolder(_) => {}
            Report::Prepared(Ok((work, commands))) => {
                card.work = Some(work);
                // Those from before the first change count.
                if card.commands.is_empty() {
                    card.commands = commands;
                }
                if card.has_conflict() {
                    self.finish(at, Doing::Updating);
                } else {
                    self.hand_out(at);
                }
            }
            Report::Prepared(Err(failure)) => {
                let is_about_the_folder = matches!(
                    failure.problem,
                    Problem::NoGit
                        | Problem::NoCommit
                        | Problem::NoBranch
                        | Problem::NoIdentity
                        | Problem::NotCommitted
                );
                if is_about_the_folder && card.stop.is_none() {
                    let board = &mut self.boards[at.board];
                    board.problem = Some((failure.problem, failure.detail));
                    board.put_back(at.card);
                    self.end_auto(at);
                } else {
                    let Failure { problem, detail } = failure;
                    self.hold(at, Stop::Git { problem, detail });
                }
            }
            Report::Finished(Ok((Caught::Conflict(conflict), commands))) => {
                card.commands = commands;
                self.rest(at);
                self.conflicted(at, conflict);
            }
            Report::Finished(Ok((Caught::Up(finished), commands))) => {
                let mut is_updated = false;
                if let Some(work) = &mut card.work {
                    is_updated = doing == Some(Doing::Updating) && work.head != finished.head;
                    work.from = finished.from;
                    work.head = finished.head;
                }
                if let Some(solving) = &mut card.solving {
                    // Only the tests can still say no.
                    solving.files.clear();
                } else if is_updated {
                    card.stop = Some(Stop::Updated);
                }
                card.size = finished.size;
                card.left_out = finished.left_out;
                card.commands = commands;
                card.output.clear();
                // Something that the user should read stays.
                card.stop
                    .take_if(|stop| !matches!(stop, Stop::Updated | Stop::Changed));
                let has_wish = card.wish.is_some();
                self.rest(at);
                if has_wish {
                    // The conflict was all that was in the way.
                    self.hand_out(at);
                } else {
                    self.review(at);
                }
            }
            Report::Finished(Err(failure)) => {
                if card.column == Column::Review {
                    self.boards[at.board].put(at.card, Column::Progress);
                }
                let Failure { problem, detail } = failure;
                self.hold(at, Stop::Git { problem, detail });
            }
            Report::Tested(outcome) => {
                card.tests = outcome.verdict.into();
                card.output = outcome.output;
                match card.tests {
                    Tests::Failed if card.solving.is_some() => {
                        self.solve(at);
                        return self.compare(at);
                    }
                    // The user has not decided yet.
                    Tests::Waiting => {}
                    _ => {
                        card.solving = None;
                        card.stop
                            .take_if(|stop| matches!(stop, Stop::Unsolved { .. }));
                    }
                }
                if !matches!(card.tests, Tests::Passed) {
                    self.end_auto(at);
                }
                self.tell_about(at);
            }
            Report::Accepted(Ok(accepted)) => match accepted {
                Accepted::Merged { from, head } => {
                    if let Some(work) = &mut card.work {
                        work.from = from;
                        work.head = head;
                    }
                    card.stop = None;
                    self.fall_behind(at);
                    self.boards[at.board].put(at.card, Column::Done);
                    self.boards[at.board].news.retain(|card| *card != at.card);
                    if let Some(card) = self.card(at).cloned() {
                        self.close_if_done(&card);
                    }
                    self.compare_folder(at.board);
                }
                // The user accepts it once more when they have seen how it was solved.
                Accepted::Conflict(_) => self.finish(at, Doing::Updating),
                Accepted::Changed | Accepted::Updated => {
                    card.stop = Some(if accepted == Accepted::Updated {
                        Stop::Updated
                    } else {
                        Stop::Changed
                    });
                    self.finish(at, Doing::Finishing);
                }
            },
            // The app has ended in the middle of a merge.
            Report::Accepted(Err(failure)) if failure.problem == Problem::Unmerged => {
                self.finish(at, Doing::Updating);
            }
            Report::Accepted(Err(failure)) => {
                let Failure { problem, detail } = failure;
                card.stop = Some(Stop::Git { problem, detail });
            }
            Report::Removed(Err(failure)) if failure.problem != Problem::NoGit => {
                let Failure { problem, detail } = failure;
                card.stop = Some(Stop::Git { problem, detail });
            }
            // Without the repository, there is nothing left to remove.
            Report::Removed(_) => self.drop_card(at),
        }
        self.compare(at);
    }

    /// Everything is on the branch of the card, and now the tests decide.
    fn review(&mut self, at: Place) {
        let Some(card) = self.card(at) else {
            return;
        };
        let commands = card.commands.clone();
        let may_test = self.may_test(card);
        if card.column != Column::Review {
            self.boards[at.board].put(at.card, Column::Review);
        }
        let Some(card) = self.card_mut(at) else {
            return;
        };
        if commands.is_empty() {
            card.tests = Tests::Missing;
            card.solving = None;
            self.tell_about(at);
        } else if may_test {
            card.tests = Tests::Unknown;
            self.test(at);
        } else {
            card.tests = Tests::Waiting;
            self.tell_about(at);
        }
    }

    /// Looks what has happened in the conversations about the cards. Has to be called
    /// after everything that can change them.
    pub(super) fn follow_cards(&mut self) {
        let places: Vec<(Place, TabId)> = self
            .boards
            .iter()
            .enumerate()
            .flat_map(|(board, it)| {
                let cards = it.cards.iter();
                cards.filter_map(move |card| {
                    let place = Place {
                        board,
                        card: card.id,
                    };
                    Some((place, card.tab?))
                })
            })
            .collect();
        for (at, tab) in places {
            let Some(chat) = self.tab_mut(tab) else {
                continue;
            };
            let end = chat.take_end();
            let (is_busy, is_waiting) = (chat.is_busy(), chat.is_waiting());
            let Some(card) = self.card(at) else {
                continue;
            };
            let was_waiting = card.is_waiting;
            // The user can write there at any time, until they have accepted the work.
            let is_new = is_busy
                && card.job.is_none()
                && (card.column != Column::Progress || card.stop.is_some());
            if is_new {
                if card.column != Column::Progress {
                    self.boards[at.board].put(at.card, Column::Progress);
                }
                if let Some(card) = self.card_mut(at) {
                    card.stop = None;
                    card.tests = Tests::Unknown;
                }
            }
            if is_waiting != was_waiting {
                if let Some(card) = self.card_mut(at) {
                    card.is_waiting = is_waiting;
                }
                if is_waiting {
                    self.tell_about(at);
                }
            }
            if let Some(end) = end {
                self.ended(at, end);
            }
        }
        for board in 0..self.boards.len() {
            self.catch_up(board);
            self.go_on(board);
        }
    }

    /// Takes the next card, if the user wants that and nothing is in the way.
    fn go_on(&mut self, board: usize) {
        let it = &self.boards[board];
        if it.is_auto
            && self.obstacle(it).is_none()
            && let Some(card) = it.next()
        {
            self.start(Place { board, card });
        }
    }

    /// The card that has to move on before the next one can start by itself. That is one
    /// where somebody works, or waits for the user.
    fn obstacle(&self, board: &Board) -> Option<CardId> {
        let is_in_the_way = |card: &&Card| {
            !self.is_resting(card)
                || card.column == Column::Progress && card.stop == Some(Stop::Question)
                || card.column == Column::Review && card.tests == Tests::Waiting
        };
        board.cards.iter().find(is_in_the_way).map(|card| card.id)
    }

    /// The board for the folder of this tab.
    pub(super) fn board_view(&self, tab: TabId) -> Option<BoardView> {
        let root = self.home_of(tab)?;
        let empty = Board::new(root.clone());
        let known = self.boards.iter().find(|board| board.is_for(&root));
        let board = known.unwrap_or(&empty);
        let first = board.cards.iter().find(|card| card.column == Column::Queue);
        let waits_for = match board.next() {
            Some(_) => self.obstacle(board),
            // All of them change something that is not accepted yet.
            None => first.and_then(|card| Some(board.blocker(card)?.id)),
        };
        let waits_for = waits_for.filter(|_| board.is_auto);
        Some(BoardView {
            folder: display(&board.folder),
            branch: board.branch.clone(),
            problem: self
                .closed(board)
                .map(|problem| (problem, String::new()))
                .or_else(|| board.problem.clone()),
            auto: board.is_auto,
            stopped_by: board.stopped_by,
            waits_for,
            news: board.news.clone(),
            cards: board
                .cards
                .iter()
                .map(|card| CardView {
                    after: board.blocker(card).map(|other| other.id),
                    ..self.card_view(card)
                })
                .collect(),
        })
    }

    /// What the card of this tab has changed.
    pub(super) fn work_view(&self, tab: TabId) -> Option<WorkView> {
        let card = self.card(self.card_of(tab)?)?;
        let work = card.work.as_ref()?;
        let (state, files) = match &card.compared.known {
            None => (WorkState::Looking, &[][..]),
            Some(Ok(changes)) => (WorkState::Known, &changes.files[..]),
            Some(Err(_)) => (WorkState::Failed, &[][..]),
        };
        // The folder of the board may be only a part of the repository.
        let inner = work.folder.strip_prefix(&work.place).ok();
        let chat = self.tab(tab).filter(|chat| chat.folder().is_some());
        let own = |change: &Change| {
            let path = change.path.strip_prefix(inner?).ok()?;
            Some(chat?.name_of(path))
        };
        let files = files.iter().take(MAX_CHANGES).map(|change| {
            let own = own(change);
            WorkFile {
                change: ChangeView {
                    undo: own.as_ref().is_some_and(|(_, undo)| *undo),
                    ..change_view(change)
                },
                own: own.map(|(name, _)| name),
            }
        });
        Some(WorkView {
            state,
            files: files.collect(),
            size: card.size,
        })
    }

    fn card_view(&self, card: &Card) -> CardView {
        let team = card.tab.and_then(|tab| self.tab(tab));
        let team = team
            .or_else(|| self.tabs_of(card.team).next())
            .or(self.tabs.first());
        let team = team.expect("there is always a tab").own_team();
        let bot = card.bot.and_then(|bot| team.bot(bot));
        let mut worker = bot.unwrap_or(team.boss()).clone();
        if let Some(player) = &card.player {
            worker.play_with(player);
        }
        CardView {
            id: card.id,
            title: card.title.clone(),
            text: card.text.clone(),
            files: card.files.clone(),
            after: None,
            column: card.column,
            team: card.team,
            bot: bot.map(|bot| bot.id),
            player: card.player.clone(),
            worker,
            tab: card.tab,
            doing: card.job.as_ref().map(|job| job.what),
            working: self.is_worked_on(card),
            waiting: card.is_waiting,
            solving: card.solving.is_some(),
            behind: card.is_behind && card.column == Column::Review,
            stop: card.stop.clone(),
            tests: card.tests,
            commands: card.commands.clone(),
            branch: card.work.as_ref().map(|work| work.branch.clone()),
            base: card.work.as_ref().map(|work| work.base.clone()),
            size: card.size,
            version: match &card.compared.known {
                Some(Ok(changes)) => Some(changes.version.clone()),
                _ => None,
            },
            left_out: card.left_out.clone(),
            acceptable: card.is_acceptable() && self.is_resting(card),
        }
    }
}

/// What the bot has to know about the place where it works.
fn note(card: &Card, work: &Work) -> String {
    let Work { branch, base, .. } = work;
    let mut note = format!(
        "This is a task from the board. You work in a git worktree that is only for this task, on \
the branch {branch}. Stay in this folder and on this branch. Do not commit, merge or push: the app \
commits what you leave behind, and the user decides whether it goes to {base}. Files that git \
ignores, such as installed packages, are not here, so install what you need for the tests. Do not \
start another task."
    );
    if let Some(wish) = &card.wish {
        note.push_str(if wish.is_empty() {
            " The user has looked at your last result and has sent it back. Go on from what is there."
        } else {
            " The user has looked at your last result and has sent it back. What they want is below \
the title. Go on from what is there."
        });
    } else if card.stop.is_some()
        && !matches!(
            card.stop,
            Some(Stop::Conflict { .. } | Stop::Unsolved { .. })
        )
    {
        note.push_str(" You were interrupted. Go on from what is there.");
    }
    if let Some(solving) = &card.solving {
        note.push_str(&note_about_conflict(card, base, solving));
    }
    note
}

fn note_about_conflict(card: &Card, base: &str, solving: &Solving) -> String {
    let mut note = String::new();
    if !solving.files.is_empty() {
        let files: Vec<String> = solving.files.iter().map(|file| reveal(file)).collect();
        note.push_str(&format!(
            " In the meantime, {base} has changed the same places as this task, so the app has begun to \
merge {base} into your branch. Both versions are now in these files: {}. Put them together so that \
what both sides wanted works afterwards. Between <<<<<<< and ||||||| is the version of this task, \
then comes what both have started from, and between ======= and >>>>>>> is the version of {base}. A \
file without these markers was deleted on one side, or is not text, so decide what has to be \
there.",
            files.join(", ")
        ));
        if !solving.theirs.is_empty() {
            note.push_str(&format!(
                " This is what has happened there on {base}: \"{}\".",
                solving.theirs.join("\", \"")
            ));
        }
        note.push_str(
            " First find out what each side wanted. Do not just take one of them. Other files can \
still use something that one side has changed, so look there as well. Then remove all markers.",
        );
        if solving.tries > 0 {
            note.push_str(" Somebody has tried this already, but there are still two versions.");
        }
    } else if card.tests == Tests::Failed {
        note.push_str(&format!(
            " Both this task and {base} have changed the same places. They are together now, but the \
tests of the project fail. Repair it so that what both sides wanted works."
        ));
    } else {
        return note;
    }
    note.push_str(" Do not take anything away from the tests to make them pass.");
    if !card.commands.is_empty() {
        note.push_str(&format!(
            " Run the tests at the end, if you may: {}.",
            card.commands.join(", ")
        ));
    }
    note.push_str(
        " Leave the merge as it is in git, because the app finishes it. If somebody else does this \
for you, tell them all of it.",
    );
    if solving.files.is_empty() && !card.output.is_empty() {
        let skipped = card.output.chars().count().saturating_sub(MAX_PRINTED);
        let printed: String = card.output.chars().skip(skipped).collect();
        note.push_str(&format!(" The tests have printed this:\n\n{printed}"));
    }
    note
}

/// The user sees a conflict before they accept a card. Nobody begins to solve it without
/// them, because they may still be busy on their branch. Returns whether something is new.
fn follow_conflicts(card: &mut Card, files: Option<&[String]>) -> bool {
    let is_free = matches!(
        card.stop,
        None | Some(Stop::Conflict { .. } | Stop::Updated | Stop::Changed | Stop::Busy)
    );
    let Some(files) = files else {
        return false;
    };
    if card.column != Column::Review || card.solving.is_some() || !is_free {
        return false;
    }
    let is_known = matches!(card.stop, Some(Stop::Conflict { .. }));
    if files.is_empty() && !is_known {
        return false;
    }
    let files = files.to_vec();
    let stop = (!files.is_empty()).then_some(Stop::Conflict { files });
    let is_new = card.stop != stop;
    card.stop = stop;
    is_new
}

/// For the list of the files that a card has changed.
pub fn change_view(change: &Change) -> ChangeView {
    ChangeView {
        path: crate::panel::board::repo::shown(change),
        kind: change.kind,
        lines: change.lines,
        undo: false,
    }
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod tests;
