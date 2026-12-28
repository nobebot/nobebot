use std::fs;

use super::{
    super::{
        Accepted, accept,
        tests::{Sim, sim},
    },
    *,
};
use crate::panel::{
    changes::{ChangeKind, Lines},
    folder::tests::TempDir,
};

const MANY: usize = 1000;

fn all(sim: &Sim, cards: &[Known]) -> History {
    read(&sim.root.0, cards, Filter::All, MANY, None)
        .unwrap()
        .unwrap()
}

fn only(sim: &Sim, cards: &[Known], filter: Filter) -> History {
    read(&sim.root.0, cards, filter, MANY, None)
        .unwrap()
        .unwrap()
}

fn card(id: u32, work: &Work, is_done: bool) -> Known {
    Known {
        id: CardId(id),
        work: work.clone(),
        is_done,
    }
}

/// Title, card and whether main was there, in the order of the list.
fn lines(history: &History) -> Vec<(&str, Option<u32>, bool)> {
    let commits = history.commits.iter();
    commits
        .map(|commit| {
            let card = commit.card.map(|card| card.0);
            (&*commit.title, card, commit.is_main)
        })
        .collect()
}

fn title<'a>(history: &'a History, id: &str) -> &'a str {
    let commit = history.commits.iter().find(|commit| commit.id == id);
    &commit.expect("it is in the list").title
}

/// Where the card comes from.
fn start<'a>(history: &'a History, card: &Traced) -> &'a str {
    title(history, card.from.as_deref().unwrap())
}

impl Sim {
    /// A card with one commit. Its title is always "Do it".
    fn work(&self, id: u32, title: &str, file: &str) -> Work {
        let mut work = self.prepare(id, title);
        fs::write(work.folder.join(file), "x\n").unwrap();
        self.finish(&mut work);
        work
    }

    /// The user accepts it.
    fn take(&self, work: &mut Work) {
        let Accepted::Merged { from, head } = accept(&self.root.0, work, "Do it", false).unwrap()
        else {
            panic!("not merged");
        };
        (work.from, work.head) = (from, head);
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.root.0, args).unwrap()
    }
}

#[test]
fn shows_where_cards_begin_and_when_they_were_accepted() {
    let sim = sim();
    // Both begin at the same commit, so the second one needs a merge.
    let (mut one, mut two) = (sim.work(1, "One", "1.txt"), sim.work(2, "Two", "2.txt"));
    sim.take(&mut one);
    sim.take(&mut two);
    let three = sim.work(3, "Three", "3.txt");
    let four = sim.prepare(4, "Four");
    fs::write(four.folder.join("4.txt"), "x\n").unwrap();
    let cards = [
        card(1, &one, true),
        card(2, &two, true),
        card(3, &three, false),
        card(4, &four, false),
    ];
    let history = all(&sim, &cards);
    let merge = "Merge branch 'main' into task/2-two";
    let mut found = lines(&history);
    // They may have the same time.
    found[2..4].sort_unstable();
    assert_eq!(
        found,
        [
            ("Do it", Some(3), false),
            (merge, Some(2), true),
            ("Do it", Some(1), true),
            ("Do it", Some(2), false),
            ("start", None, true),
        ]
    );
    let [one, two, three, four] = &history.cards[..] else {
        panic!("{:?}", history.cards);
    };
    for card in [one, two] {
        assert_eq!(start(&history, card), "start");
        assert!(card.entered.is_some() && card.has_commits && !card.is_dirty);
    }
    assert_eq!(title(&history, &two.head), merge);
    assert_eq!(start(&history, three), merge);
    assert!(three.entered.is_none() && three.has_commits && !three.is_dirty);
    assert_eq!((&four.head, start(&history, four)), (&two.head, merge));
    assert!(four.is_dirty && !four.has_commits);
    // The panel shows the cards instead of their branches.
    let refs: Vec<_> = history.commits.iter().flat_map(|it| &it.refs).collect();
    assert_eq!(refs.len(), 1, "{refs:?}");
    assert_eq!(refs[0].name, "main");
}

#[test]
fn a_card_knows_when_it_was_accepted_without_its_branch() {
    let sim = sim();
    let mut work = sim.work(1, "One", "1.txt");
    sim.take(&mut work);
    sim.git(&["branch", "-D", &work.branch]);
    let history = all(&sim, &[card(1, &work, true)]);
    assert_eq!(
        lines(&history),
        [("Do it", Some(1), true), ("start", None, true)]
    );
    assert!(history.cards[0].entered.is_some());
}

#[test]
fn knows_cards_that_an_older_version_has_accepted() {
    let sim = sim();
    let (mut one, mut two) = (sim.work(1, "One", "1.txt"), sim.work(2, "Two", "2.txt"));
    sim.take(&mut one);
    let own = two.head.clone();
    sim.take(&mut two);
    let expected = all(&sim, &[card(1, &one, true), card(2, &two, true)]);
    // It did not know about the merge.
    two.head = own;
    let found = all(&sim, &[card(1, &one, true), card(2, &two, true)]);
    assert_eq!(lines(&found), lines(&expected));
    assert_eq!(found.cards, expected.cards);
}

#[test]
fn shows_only_one_card_or_only_main() {
    let sim = sim();
    let mut one = sim.work(1, "One", "1.txt");
    let mut two = sim.work(2, "Two", "2.txt");
    let three = sim.prepare(3, "Three");
    sim.take(&mut one);
    sim.take(&mut two);
    let open = sim.work(4, "Four", "4.txt");
    let cards = [
        card(1, &one, true),
        card(2, &two, true),
        card(3, &three, false),
        card(4, &open, false),
    ];
    let of = |id| only(&sim, &cards, Filter::Card(CardId(id)));
    let found = of(2);
    let edges = found.commits.iter().filter(|commit| commit.is_edge);
    let mut edges: Vec<&str> = edges.map(|commit| &*commit.title).collect();
    edges.sort_unstable();
    assert_eq!(edges, ["Do it", "start"], "{found:?}");
    // It is still known what the first one was made for.
    assert!(
        found
            .commits
            .iter()
            .any(|it| it.is_edge && it.card == Some(CardId(1)))
    );
    let own = found.commits.iter().filter(|commit| !commit.is_edge);
    assert!(
        own.clone().all(|it| it.card == Some(CardId(2))),
        "{found:?}"
    );
    assert_eq!(own.count(), 2);
    assert_eq!(
        found.cards.iter().find(|it| it.card.0 == 2).unwrap().from,
        { Some(sim.git(&["rev-list", "--max-parents=0", "HEAD"])) }
    );
    // Nobody has done anything there yet.
    assert_eq!(lines(&of(3)), [("start", None, true)]);
    assert_eq!(of(9).commits, []);

    let main = only(&sim, &cards, Filter::Main);
    assert_eq!(main.commits.len(), 4);
    assert!(main.commits.iter().all(|it| it.card != Some(CardId(4))));
    assert!(main.cards.iter().all(|it| it.card.0 != 4), "{main:?}");
}

#[test]
fn says_nothing_new_as_long_as_nothing_has_happened() {
    let sim = sim();
    let work = sim.prepare(1, "One");
    let cards = [card(1, &work, false)];
    let first = all(&sim, &cards);
    let look = |count| {
        let known = Some(&*first.version);
        read(&sim.root.0, &cards, Filter::All, count, known).unwrap()
    };
    assert_eq!(look(MANY), None);
    assert!(look(MANY + 1).is_some(), "the user wants to see more");
    // A bot begins to work, without a commit.
    fs::write(work.folder.join("new.txt"), "x").unwrap();
    assert!(look(MANY).unwrap().cards[0].is_dirty);
    fs::remove_file(work.folder.join("new.txt")).unwrap();
    assert_eq!(look(MANY), None);
    sim.write("b.txt", "b");
    sim.commit("b");
    assert_eq!(look(MANY).unwrap().commits.len(), 2);
}

#[test]
fn counts_from_the_server_as_far_as_this_computer_knows() {
    let sim = sim();
    assert_eq!(all(&sim, &[]).upstream, None);
    // Nobody can reach that one, so every attempt would fail.
    sim.git(&["remote", "add", "origin", "https://nobody.invalid/x.git"]);
    let start = sim.git(&["rev-parse", "HEAD"]);
    for name in ["b", "c"] {
        sim.write(name, name);
        sim.commit(name);
    }
    sim.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    sim.git(&["reset", "-q", "--hard", &start]);
    sim.write("d", "d");
    sim.commit("d");
    let history = all(&sim, &[]);
    let upstream = history.upstream.as_ref().unwrap();
    assert_eq!(upstream.name, "origin/main");
    assert_eq!((upstream.ahead, upstream.behind), (1, 2));
    assert_eq!(history.commits.len(), 4);
    let remote = history.commits.iter().flat_map(|commit| &commit.refs);
    assert_eq!(remote.filter(|it| it.is_remote).count(), 1);
}

#[test]
fn works_without_commits_without_a_branch_and_without_git() {
    let dir = TempDir::new();
    let look = |dir: &TempDir| read(&dir.0, &[], Filter::All, MANY, None);
    assert_eq!(look(&dir).unwrap_err().problem, Problem::NoGit);
    git(&dir.0, &["init", "-q", "-b", "trunk"]).unwrap();
    for filter in [Filter::All, Filter::Main, Filter::Card(CardId(1))] {
        let empty = read(&dir.0, &[], filter, MANY, None).unwrap().unwrap();
        assert_eq!(empty.branch.as_deref(), Some("trunk"));
        assert_eq!((empty.head, empty.main), (None, None));
        assert_eq!(empty.commits, []);
    }

    let sim = sim();
    sim.write("b.txt", "b");
    sim.commit("b");
    sim.git(&["checkout", "-q", "HEAD^"]);
    let history = all(&sim, &[]);
    assert_eq!(history.branch, None);
    assert_eq!(history.head.as_ref(), Some(&history.commits[1].id));
    assert_eq!(history.main.as_deref(), Some("main"));
}

#[test]
fn shows_what_one_commit_has_changed() {
    let sim = sim();
    sim.write("a.txt", "one\n2\nthree\n");
    sim.write("new.txt", "x\n");
    sim.write(".env", "KEY=1\n");
    sim.commit("Change it\n\nBecause.\n\nSee \u{202e}more");
    let root = &sim.root.0;
    let history = all(&sim, &[]);
    let [last, first] = &history.commits[..] else {
        panic!("{history:?}");
    };
    let found = details(root, &last.id).unwrap();
    assert_eq!(found.body, "Because.\n\nSee <U+202E>more");
    let files: Vec<_> = found.files.iter().map(|it| (it.kind, it.lines)).collect();
    let counted = |added, removed| Lines::Counted { added, removed };
    assert_eq!(
        files,
        [
            (ChangeKind::Added, Lines::Secret),
            (ChangeKind::Changed, counted(1, 1)),
            (ChangeKind::Added, counted(1, 0)),
        ]
    );
    assert_eq!(diff(root, &last.id, "a.txt").unwrap().hunks[0].len(), 4);
    assert_eq!(diff(root, &last.id, ".env"), None, "nobody sees secrets");
    assert_eq!(diff(root, &last.id, "../a.txt"), None);
    // Everything is new in the first one.
    let found = details(root, &first.id).unwrap();
    assert!(found.files.iter().all(|it| it.kind == ChangeKind::Added));
    assert_eq!(found.files.len(), 2);
    for id in ["HEAD", "main", "--all", "", &last.id[..10], &"0".repeat(40)] {
        assert!(details(root, id).is_err(), "{id}");
    }
}

#[test]
fn a_merge_shows_what_it_has_brought() {
    let sim = sim();
    sim.git(&["checkout", "-q", "-b", "side"]);
    sim.write("side.txt", "x\n");
    sim.commit("side");
    sim.git(&["checkout", "-q", "main"]);
    sim.write("main.txt", "x\n");
    sim.commit("main");
    sim.git(&["merge", "-q", "--no-ff", "-m", "Together", "side"]);
    let history = all(&sim, &[]);
    let merge = &history.commits[0];
    assert_eq!(merge.parents.len(), 2);
    let found = details(&sim.root.0, &merge.id).unwrap();
    assert_eq!(found.files.len(), 1);
    assert_eq!(found.files[0].path, Path::new("side.txt"));
    let is_main = |title: &str| {
        let commit = history.commits.iter().find(|it| it.title == title);
        commit.unwrap().is_main
    };
    assert!(is_main("main") && is_main("start") && !is_main("side"));
}

#[test]
fn changes_nothing() {
    let sim = sim();
    let work = sim.work(1, "One", "1.txt");
    fs::write(work.folder.join("open.txt"), "x").unwrap();
    // The index looks outdated, so git would like to write it again.
    let index = [
        sim.root.0.join(".git/index"),
        sim.root.0.join(".git/worktrees/1/index"),
    ];
    let head = sim.git(&["rev-parse", "HEAD"]);
    sim.write("a.txt", "one\ntwo\nthree\n");
    let look = || index.clone().map(|file| fs::read(file).unwrap());
    let refs = || sim.git(&["for-each-ref"]);
    let before = (look(), refs());
    let cards = [card(1, &work, false)];
    all(&sim, &cards);
    details(&sim.root.0, &head).unwrap();
    diff(&sim.root.0, &head, "a.txt").unwrap();
    assert!((look(), refs()) == before);
}

#[test]
fn stops_where_the_user_has_seen_enough() {
    let sim = sim();
    for number in 0..5 {
        sim.git(&["commit", "-q", "--allow-empty", "-m", &number.to_string()]);
    }
    let look = |count| {
        let found = read(&sim.root.0, &[], Filter::All, count, None);
        let found = found.unwrap().unwrap();
        (found.commits.len(), found.has_more)
    };
    assert_eq!(look(4), (4, true));
    assert_eq!(look(6), (6, false));
    assert_eq!(look(0), (1, true));
}
