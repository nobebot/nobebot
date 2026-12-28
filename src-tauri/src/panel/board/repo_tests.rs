use std::fs;

use super::*;
use crate::panel::folder::tests::TempDir;

/// A repository of the user, and the place for the worktrees.
pub(super) struct Sim {
    pub root: TempDir,
    home: TempDir,
}

pub(super) fn sim() -> Sim {
    let sim = Sim {
        root: TempDir::new(),
        home: TempDir::new(),
    };
    let root = &sim.root.0;
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.name", "Tester"],
        &["config", "user.email", "tester@example.com"],
        &["config", "core.autocrlf", "false"],
    ] {
        git(root, args).unwrap();
    }
    sim.write("a.txt", "one\ntwo\nthree\n");
    sim.write(".gitignore", "ignored/\n");
    sim.commit("start");
    sim
}

impl Sim {
    pub fn write(&self, path: &str, content: &str) {
        write(&self.root.0, path, content);
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.0.join(path)).unwrap()
    }

    pub fn commit(&self, message: &str) {
        git(&self.root.0, &["add", "-A"]).unwrap();
        git(&self.root.0, &["commit", "-q", "-m", message]).unwrap();
    }

    pub fn prepare(&self, id: u32, title: &str) -> Work {
        prepare(&self.root.0, &self.home.0, id, title, None).unwrap()
    }

    /// Somebody has worked on the card.
    #[track_caller]
    pub fn finish(&self, work: &mut Work) -> Finished {
        self.finish_after(work, &[])
    }

    /// The same, after both versions of these files were put together.
    #[track_caller]
    fn finish_after(&self, work: &mut Work, known: &[&str]) -> Finished {
        let finished = match finish(work, "Do it", &names(known)).unwrap() {
            Caught::Up(finished) => finished,
            Caught::Conflict(conflict) => panic!("{conflict:?}"),
        };
        work.from.clone_from(&finished.from);
        work.head.clone_from(&finished.head);
        finished
    }

    fn accept(&self, work: &Work, has_tests: bool) -> Result<Accepted> {
        accept(&self.root.0, work, "Do it", has_tests)
    }

    fn merged(&self, from: &str, head: &str) -> Accepted {
        Accepted::Merged {
            from: from.into(),
            head: head.into(),
        }
    }

    /// The files that the card has changed, and how much that is.
    #[track_caller]
    fn compare(&self, work: &Work, is_merged: bool) -> (Vec<String>, Size) {
        let changes = changes(&self.root.0, work, is_merged).unwrap().files;
        (changes.iter().map(shown).collect(), size(&changes))
    }

    fn head(&self, branch: &str) -> Option<String> {
        branch_head(&self.root.0, branch).unwrap()
    }

    fn state(&self) -> String {
        git(&self.root.0, &["status", "--porcelain"]).unwrap()
    }
}

fn names(files: &[&str]) -> Vec<String> {
    files.iter().map(|file| file.to_string()).collect()
}

/// Somebody has worked on the card, and the user has changed the same.
#[track_caller]
fn conflict(work: &Work, known: &[&str]) -> Conflict {
    match finish(work, "Do it", &names(known)).unwrap() {
        Caught::Conflict(conflict) => conflict,
        Caught::Up(finished) => panic!("{finished:?}"),
    }
}

fn write(folder: &Path, path: &str, content: &str) {
    let file = folder.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

#[test]
fn work_happens_next_to_the_folder_of_the_user() {
    let sim = sim();
    // Not committed, so it is nobody else's business.
    sim.write("a.txt", "one\ntwo\nmine\n");
    let state = sim.state();
    let mut work = sim.prepare(7, "Dodaj żółty przycisk!");
    assert_eq!(work.branch, "task/7-dodaj-zolty-przycisk");
    assert_eq!(work.base, "main");
    assert_eq!(
        fs::read_to_string(work.folder.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    write(&work.folder, "b.txt", "new\nfile\n");
    let main = sim.head("main");
    let finished = sim.finish(&mut work);
    assert_eq!(
        finished.size,
        Size {
            files: 1,
            added: 2,
            removed: 0
        }
    );
    assert_eq!(sim.head("main"), main, "nothing without the user");
    assert_eq!(sim.state(), state);
    assert!(!sim.root.0.join("b.txt").exists());
    let diff = diff(&sim.root.0, &work, false, "b.txt").unwrap();
    assert_eq!(diff.hunks[0].len(), 2);
    assert!(super::diff(&sim.root.0, &work, false, "a.txt").is_none());
}

#[test]
fn accepting_moves_the_branch_and_keeps_changes_that_are_not_committed() {
    let sim = sim();
    sim.write("mine.txt", "mine");
    sim.write("a.txt", "one\ntwo\nmine\n");
    let mut work = sim.prepare(1, "New file");
    write(&work.folder, "b.txt", "new\n");
    sim.finish(&mut work);
    let main = sim.head("main").unwrap();
    assert_eq!(sim.accept(&work, true), Ok(sim.merged(&main, &work.head)));
    assert_eq!(sim.head("main").as_ref(), Some(&work.head));
    assert_eq!(sim.read("b.txt"), "new\n");
    assert_eq!(sim.read("a.txt"), "one\ntwo\nmine\n");
    assert_eq!(sim.read("mine.txt"), "mine");
    assert!(!work.place.exists());
    assert_eq!(sim.head(&work.branch), Some(work.head), "the branch stays");
}

#[test]
fn stops_when_changes_of_the_user_are_in_the_way() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "a.txt", "ONE\ntwo\nthree\n");
    write(&work.folder, "ignored.txt", "from the bot");
    sim.finish(&mut work);
    let main = sim.head("main");
    sim.write("a.txt", "one\ntwo\nmine\n");
    let refused = |sim: &Sim| {
        let failure = sim.accept(&work, true).unwrap_err();
        assert_eq!(failure.problem, Problem::LocalChanges, "{failure:?}");
        assert_eq!(sim.head("main"), main);
        assert!(work.place.exists());
    };
    refused(&sim);
    assert_eq!(sim.read("a.txt"), "one\ntwo\nmine\n");
    git(&sim.root.0, &["checkout", "-q", "a.txt"]).unwrap();
    // Git would overwrite what it ignores without a word.
    fs::write(sim.root.0.join(".git/info/exclude"), "ignored.txt\n").unwrap();
    sim.write("ignored.txt", "mine");
    refused(&sim);
    assert_eq!(sim.read("ignored.txt"), "mine");
    fs::remove_file(sim.root.0.join("ignored.txt")).unwrap();
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
}

#[test]
fn a_conflict_changes_nothing_and_names_the_files() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "a.txt", "one\nbot\nthree\n");
    sim.finish(&mut work);
    sim.write("a.txt", "one\nuser\nthree\n");
    sim.commit("mine");
    let main = sim.head("main");
    assert_eq!(
        sim.accept(&work, true),
        Ok(Accepted::Conflict(vec!["a.txt".into()]))
    );
    assert_eq!(sim.head("main"), main);
    assert_eq!(sim.head(&work.branch).as_ref(), Some(&work.head));
    assert_eq!(
        fs::read_to_string(work.folder.join("a.txt")).unwrap(),
        "one\nbot\nthree\n"
    );
    assert_eq!(sim.state(), "");
}

#[test]
fn what_is_new_has_to_be_tested_again() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.finish(&mut work);
    // Somebody has changed it after the tests.
    write(&work.folder, "b.txt", "later\n");
    assert_eq!(sim.accept(&work, true), Ok(Accepted::Changed));
    sim.finish(&mut work);
    sim.write("c.txt", "user\n");
    sim.commit("mine");
    let main = sim.head("main").unwrap();
    assert_eq!(sim.accept(&work, true), Ok(Accepted::Updated));
    assert_eq!(sim.head("main").as_ref(), Some(&main));
    let finished = sim.finish(&mut work);
    assert_eq!(finished.from, main, "only the changes of the card count");
    assert_eq!(finished.size.files, 1);
    assert!(work.folder.join("c.txt").exists());
    assert_eq!(sim.accept(&work, true), Ok(sim.merged(&main, &work.head)));
    assert_eq!(sim.read("b.txt"), "later\n");
    assert_eq!(sim.read("c.txt"), "user\n");
}

#[test]
fn without_tests_it_is_all_one_step() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.finish(&mut work);
    sim.write("c.txt", "user\n");
    sim.commit("mine");
    assert!(matches!(
        sim.accept(&work, false),
        Ok(Accepted::Merged { .. })
    ));
    assert_eq!(sim.read("b.txt"), "bot\n");
}

#[test]
fn a_branch_that_nobody_has_checked_out_moves_as_well() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.finish(&mut work);
    git(&sim.root.0, &["checkout", "-q", "-b", "other"]).unwrap();
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
    assert_eq!(sim.head("main"), Some(work.head));
    assert!(!sim.root.0.join("b.txt").exists());
}

#[test]
fn secrets_stay_out_of_the_commits() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    write(&work.folder, "conf/.env", "KEY=1\n");
    write(&work.folder, "server.pem", "KEY\n");
    git(&work.place, &["add", "server.pem"]).unwrap();
    let mut finished = sim.finish(&mut work);
    finished.left_out.sort();
    assert_eq!(finished.left_out, ["conf/.env", "server.pem"]);
    assert_eq!(finished.size.files, 1);
    // And they are no reason to test again.
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
}

#[test]
fn hooks_of_the_project_do_not_run() {
    let sim = sim();
    for hook in [
        "pre-commit",
        "post-checkout",
        "post-merge",
        "reference-transaction",
    ] {
        let file = sim.root.0.join(".git/hooks").join(hook);
        write(&sim.root.0, "marker", "");
        fs::write(&file, "#!/bin/sh\necho ran >> \"$HOME/never\"\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.finish(&mut work);
    // Every one of them would have failed.
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
}

#[test]
fn goes_on_where_it_was_even_without_the_worktree() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.finish(&mut work);
    let again = |work: &Work| prepare(&sim.root.0, &sim.home.0, 1, "Change", Some(work)).unwrap();
    assert_eq!(again(&work), work);
    fs::remove_dir_all(&work.place).unwrap();
    assert_eq!(again(&work), work);
    assert!(work.folder.join("b.txt").exists());
    // Another card with the same name.
    let other = sim.prepare(1, "Change");
    assert_eq!(other.branch, "task/1-change-2");
    assert_ne!(other.place, work.place);
}

#[test]
fn removing_keeps_the_branch_unless_the_user_wants_it_gone() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.finish(&mut work);
    write(&work.folder, "b.txt", "later\n");
    remove(&sim.root.0, &work, "Do it", false).unwrap();
    assert!(!work.place.exists());
    let shown = git(&sim.root.0, &["show", &format!("{}:b.txt", work.branch)]).unwrap();
    assert_eq!(shown, "later", "nothing gets lost");
    remove(&sim.root.0, &work, "Do it", true).unwrap();
    assert_eq!(sim.head(&work.branch), None);
    assert!(sim.head("main").is_some());
}

#[test]
fn does_not_go_on_from_a_wrong_place() {
    let sim = sim();
    let work = sim.prepare(1, "Change");
    git(&work.place, &["checkout", "-q", "-b", "elsewhere"]).unwrap();
    let problem = |result: Result<Caught>| result.unwrap_err().problem;
    assert_eq!(problem(finish(&work, "Do it", &[])), Problem::WrongBranch);
    git(&work.place, &["checkout", "-q", "--detach"]).unwrap();
    assert_eq!(problem(finish(&work, "Do it", &[])), Problem::WrongBranch);
    fs::remove_dir_all(&work.place).unwrap();
    assert_eq!(problem(finish(&work, "Do it", &[])), Problem::NoPlace);
}

#[test]
fn works_in_a_part_of_a_repository() {
    let sim = sim();
    sim.write("app/src/main.txt", "app\n");
    sim.commit("app");
    let app = sim.root.0.join("app");
    let mut work = prepare(&app, &sim.home.0, 1, "Change", None).unwrap();
    assert_eq!(work.folder, work.place.join("app"));
    write(&work.folder, "src/b.txt", "bot\n");
    sim.finish(&mut work);
    let changes = changes(&app, &work, false).unwrap();
    assert_eq!(shown(&changes.files[0]), "app/src/b.txt");
    assert!(diff(&app, &work, false, "app/src/b.txt").is_some());
    assert!(matches!(
        accept(&app, &work, "Do it", true),
        Ok(Accepted::Merged { .. })
    ));
    assert_eq!(sim.read("app/src/b.txt"), "bot\n");
    // Not in any commit, so there would be nothing to work on.
    sim.write("fresh/a.txt", "");
    let fresh = prepare(&sim.root.0.join("fresh"), &sim.home.0, 2, "Change", None);
    assert_eq!(fresh.unwrap_err().problem, Problem::NotCommitted);
    assert_eq!(sim.head("task/2-change"), None);
}

#[test]
fn sets_up_git_only_when_told_to() {
    let dir = TempDir::new();
    write(&dir.0, "a.txt", "a");
    write(&dir.0, ".env", "KEY=1");
    write(&dir.0, "node_modules/x/index.js", "x");
    let problem = |dir: &TempDir| look(&dir.0).unwrap_err().problem;
    assert_eq!(problem(&dir), Problem::NoGit);
    assert!(!dir.0.join(".git").exists());
    dir.git_init();
    assert_eq!(problem(&dir), Problem::NoCommit);
    git(&dir.0, &["config", "user.name", "Tester"]).unwrap();
    git(&dir.0, &["config", "user.email", "tester@example.com"]).unwrap();
    assert_eq!(set_up(&dir.0).unwrap(), [".env"]);
    assert!(look(&dir.0).is_ok());
    let files = git(&dir.0, &["ls-files"]).unwrap();
    assert_eq!(files, "a.txt");
    // Nothing happens the second time.
    write(&dir.0, "b.txt", "b");
    assert!(set_up(&dir.0).unwrap().is_empty());
    assert_eq!(git(&dir.0, &["ls-files"]).unwrap(), "a.txt");
}

#[test]
fn names_of_branches_are_plain() {
    assert_eq!(slug("  Fix: the /login\\ page… "), "fix-the-login-page");
    assert_eq!(slug("日本語"), "");
    assert_eq!(slug("--force"), "force");
    assert!(slug(&"long ".repeat(40)).len() <= MAX_SLUG);
}

#[test]
fn a_bot_can_put_two_versions_together() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "a.txt", "one\nbot\nthree\n");
    let before = sim.state();
    sim.write("a.txt", "one\nuser\nthree\n");
    sim.write("c.txt", "user\n");
    sim.commit("Change it as well");
    let main = sim.head("main").unwrap();
    let found = conflict(&work, &[]);
    assert_eq!(found.with, main);
    assert_eq!(found.files, ["a.txt"]);
    assert_eq!(found.theirs, ["Change it as well"]);
    // The bot does nothing, says so to git, or puts only a part together.
    assert_eq!(conflict(&work, &["a.txt"]).files, ["a.txt"]);
    git(&work.place, &["add", "-A"]).unwrap();
    assert_eq!(conflict(&work, &["a.txt"]), found);
    write(&work.folder, "a.txt", "one\nuser and bot\n>>>>>>> main\n");
    assert_eq!(conflict(&work, &["a.txt"]), found);
    assert_eq!(
        finish(&work, "Do it", &names(&["a.txt"])),
        Ok(Caught::Conflict(found))
    );
    // Nothing of it goes to the user.
    let problem = sim.accept(&work, true).unwrap_err().problem;
    assert_eq!(problem, Problem::Unmerged);
    assert_eq!(sim.head("main").as_ref(), Some(&main));
    assert_eq!(sim.state(), before);
    write(&work.folder, "a.txt", "one\nuser and bot\nthree\n");
    let finished = sim.finish_after(&mut work, &["a.txt"]);
    assert_eq!(finished.from, main);
    assert_eq!(finished.size.files, 1);
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
    assert_eq!(sim.read("a.txt"), "one\nuser and bot\nthree\n");
}

#[test]
fn a_finished_card_has_everything_of_the_user() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    sim.write("c.txt", "user\n");
    sim.commit("mine");
    // What is not committed stays where it is.
    sim.write("c.txt", "user, later\n");
    let state = sim.state();
    let main = sim.head("main").unwrap();
    let finished = sim.finish(&mut work);
    assert_eq!(finished.from, main);
    assert_eq!(finished.size.files, 1);
    let theirs = fs::read_to_string(work.folder.join("c.txt")).unwrap();
    assert_eq!(theirs, "user\n");
    assert_eq!(
        (sim.head("main").as_ref(), sim.state()),
        (Some(&main), state)
    );
    assert_eq!(sim.accept(&work, true), Ok(sim.merged(&main, &work.head)));
    assert_eq!(sim.read("c.txt"), "user, later\n");
}

#[test]
fn a_merge_with_conflicts_loses_nothing_of_the_user() {
    let sim = sim();
    sim.write("gone.txt", "old\n");
    sim.write("moved.txt", "one\n");
    sim.commit("more");
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "a.txt", "one\nbot\nthree\n");
    write(&work.folder, "moved.txt", "bot\n");
    write(&work.folder, ".env", "KEY=1\n");
    sim.write("a.txt", "one\nuser\nthree\n");
    sim.write("tests/server.pem", "only for the tests\n");
    fs::remove_file(sim.root.0.join("gone.txt")).unwrap();
    fs::remove_file(sim.root.0.join("moved.txt")).unwrap();
    sim.commit("mine");
    let found = conflict(&work, &[]);
    assert_eq!(found.files, ["a.txt", "moved.txt"]);
    write(&work.folder, "a.txt", "one\nuser and bot\nthree\n");
    // Nobody has decided about the other one as long as nobody knew about it.
    assert_eq!(conflict(&work, &["a.txt"]).files, ["moved.txt"]);
    let known = ["a.txt", "moved.txt"];
    let changes = changes(&sim.root.0, &work, false).unwrap().files;
    assert_eq!(changes.iter().map(shown).collect::<Vec<_>>(), known);
    let finished = sim.finish_after(&mut work, &known);
    assert_eq!(finished.left_out, [".env"], "a secret of the bot");
    let parents = git(&work.place, &["show", "-s", "--format=%P %s"]).unwrap();
    assert!(parents.ends_with("Merge branch 'main' into task/1-change"));
    assert_eq!(parents.split(' ').nth(1), sim.head("main").as_deref());
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
    assert_eq!(sim.read("tests/server.pem"), "only for the tests\n");
    assert_eq!(sim.read("moved.txt"), "bot\n");
    assert!(!sim.root.0.join("gone.txt").exists());
    assert!(!sim.root.0.join(".env").exists());
}

#[test]
fn finds_a_conflict_without_touching_anything() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "a.txt", "one\nbot\nthree\n");
    sim.finish(&mut work);
    let conflicts = || {
        let changes = changes(&sim.root.0, &work, false).unwrap();
        changes.conflicts.expect("git is new enough")
    };
    assert!(conflicts().is_empty());
    sim.write("a.txt", "one\nuser\nthree\n");
    sim.commit("mine");
    assert_eq!(conflicts(), ["a.txt"]);
    assert_eq!(git(&work.place, &["status", "--porcelain"]).unwrap(), "");
    assert_eq!(sim.head(&work.branch).as_ref(), Some(&work.head));
    conflict(&work, &[]);
    assert_eq!(conflicts(), ["a.txt"], "also in the middle of a merge");
}

#[test]
fn an_open_merge_is_no_reason_to_keep_a_card() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "a.txt", "one\nbot\nthree\n");
    sim.finish(&mut work);
    sim.write("a.txt", "one\nuser\nthree\n");
    sim.commit("mine");
    conflict(&work, &[]);
    remove(&sim.root.0, &work, "Do it", false).unwrap();
    assert!(!work.place.exists());
    assert_eq!(sim.head(&work.branch), Some(work.head));
}

#[test]
fn what_the_tests_leave_behind_is_not_part_of_the_work() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.folder, "b.txt", "bot\n");
    write(&work.folder, ".env", "KEY=1\n");
    sim.finish(&mut work);
    write(&work.folder, "coverage/report.txt", "100%");
    write(&work.folder, "a.txt", "changed by a test");
    fs::remove_file(work.folder.join("b.txt")).unwrap();
    tidy(&work).unwrap();
    assert!(work.folder.join("b.txt").exists());
    assert!(work.folder.join(".env").exists(), "not from the tests");
    assert!(!work.folder.join("coverage/report.txt").exists());
    assert!(matches!(
        sim.accept(&work, true),
        Ok(Accepted::Merged { .. })
    ));
}

fn sum(files: usize, added: usize, removed: usize) -> Size {
    Size {
        files,
        added,
        removed,
    }
}

#[test]
fn shows_commits_and_what_is_not_committed_since_the_card_has_begun() {
    let sim = sim();
    sim.write("old.txt", "old\n");
    sim.commit("old");
    let mut work = sim.prepare(5, "Obstacles");
    let place = work.place.clone();
    assert_eq!(sim.compare(&work, false), (vec![], sum(0, 0, 0)));
    // The bot has committed something by itself, and the user goes on as well.
    write(&place, "a.txt", "one\nTWO\nthree\n");
    git(&place, &["add", "-A"]).unwrap();
    git(&place, &["commit", "-q", "-m", "by the bot"]).unwrap();
    sim.write("mine.txt", "mine\n");
    sim.commit("mine");
    write(&place, "b.txt", "new\nfile\n");
    write(&place, "staged.txt", "staged\n");
    write(&place, ".env", "PASSWORD=1");
    git(&place, &["add", "staged.txt", ".env"]).unwrap();
    fs::remove_file(place.join("old.txt")).unwrap();
    let state = || {
        let objects = git(&place, &["count-objects"]).unwrap();
        let known = git(&place, &["status", "--porcelain"]).unwrap();
        (objects, known)
    };
    let before = state();
    let (files, size) = sim.compare(&work, false);
    assert_eq!(files, ["a.txt", "b.txt", "old.txt", "staged.txt"]);
    assert_eq!(size, sum(4, 4, 2));
    let lines = diff(&sim.root.0, &work, false, "b.txt").unwrap();
    assert_eq!(lines.hunks[0].len(), 2);
    assert!(diff(&sim.root.0, &work, false, ".env").is_none());
    assert_eq!(state(), before, "looking changes nothing");
    let own = git(&place, &["rev-parse", "--absolute-git-dir"]).unwrap();
    assert!(!Path::new(&own).join("nobebot-draft").exists());
    // The board counts the same when everything is on the branch.
    assert_eq!(sim.finish(&mut work).size, size);
    assert_eq!(sim.compare(&work, false), (files.clone(), size));
    // Also if somebody has removed the worktree.
    fs::remove_dir_all(&place).unwrap();
    assert_eq!(sim.compare(&work, false), (files, size));
}

#[test]
fn what_the_user_has_done_is_no_change_of_the_card() {
    let sim = sim();
    let mut work = sim.prepare(1, "Change");
    write(&work.place, "a.txt", "one\nbot\nthree\n");
    sim.finish(&mut work);
    sim.write("a.txt", "one\nuser\nthree\n");
    sim.write("mine.txt", "mine\n");
    sim.commit("mine");
    conflict(&work, &[]);
    assert!(!unmerged(&work.place).unwrap().is_empty());
    let (files, _) = sim.compare(&work, false);
    assert_eq!(files, ["a.txt"], "in the middle of the merge");
    write(&work.place, "a.txt", "one\nuser and bot\nthree\n");
    assert_eq!(
        sim.compare(&work, false),
        (vec!["a.txt".into()], sum(1, 1, 1))
    );
}

#[test]
fn shows_what_was_merged_without_the_worktree() {
    let sim = sim();
    let mut work = sim.prepare(6, "Map");
    write(&work.place, "b.txt", "new\n");
    let finished = sim.finish(&mut work);
    sim.write("mine.txt", "mine\n");
    sim.commit("mine");
    let base = sim.head("main").unwrap();
    // Without tests, both come together at once.
    let accepted = sim.accept(&work, false).unwrap();
    let main = sim.head("main").unwrap();
    assert_eq!(accepted, sim.merged(&base, &main));
    assert!(!work.place.exists());
    let expected = (vec!["b.txt".to_owned()], finished.size);
    let old = Work {
        from: base.clone(),
        ..work.clone()
    };
    work.from = base;
    work.head = main;
    assert_eq!(sim.compare(&work, true), expected);
    assert!(diff(&sim.root.0, &work, true, "b.txt").is_some());
    // Older versions of the app have only written down one of the two.
    assert_eq!(sim.compare(&old, true), expected);
    git(&sim.root.0, &["branch", "-q", "-D", &work.branch]).unwrap();
    assert_eq!(sim.compare(&old, true), expected);
    assert_eq!(sim.compare(&work, true), expected);
    // Then the user has made the history anew.
    work.head = "1".repeat(40);
    assert!(changes(&sim.root.0, &work, true).is_err());
}

/// How the folder of the user looks to the app.
#[track_caller]
fn uncommitted(folder: &Path) -> Vec<(String, ChangeKind, Lines)> {
    let changes = uncommitted_changes(folder).unwrap();
    let changes = changes.iter();
    changes
        .map(|change| (shown(change), change.kind, change.lines))
        .collect()
}

#[test]
fn shows_what_is_not_committed_in_the_folder_of_the_user() {
    let sim = sim();
    let root = &sim.root.0;
    sim.write("app/old.txt", "old\n");
    sim.write("app/same.txt", "same\n");
    sim.commit("old");
    assert!(uncommitted(root).is_empty());
    sim.write("a.txt", "one\nTWO\nthree\nfour\n");
    sim.write("app/new.txt", "new\nfile\n");
    sim.write("app/.env", "PASSWORD=1");
    sim.write("staged.txt", "staged\n");
    sim.write("ignored/b.txt", "ignored\n");
    git(root, &["add", "staged.txt"]).unwrap();
    fs::remove_file(root.join("app/old.txt")).unwrap();
    // Another repository in it is none of its files.
    sim.write("other/c.txt", "other\n");
    git(&root.join("other"), &["init", "-q"]).unwrap();
    let state = || (sim.state(), git(root, &["count-objects"]).unwrap());
    let before = state();
    let counted = |added, removed| Lines::Counted { added, removed };
    use ChangeKind::*;
    let all = [
        ("a.txt", Changed, counted(2, 1)),
        ("app/.env", Added, Lines::Secret),
        ("app/new.txt", Added, counted(2, 0)),
        ("app/old.txt", Removed, counted(0, 1)),
        ("staged.txt", Added, counted(1, 0)),
    ]
    .map(|(path, kind, lines)| (path.to_owned(), kind, lines));
    assert_eq!(uncommitted(root), all);
    let lines = |folder: &Path, path| {
        let hunks = uncommitted_diff(folder, path)?.hunks;
        Some(hunks.iter().map(Vec::len).sum::<usize>())
    };
    assert_eq!(lines(root, "a.txt"), Some(5));
    assert_eq!(lines(root, "app/new.txt"), Some(2));
    assert_eq!(lines(root, "app/old.txt"), Some(1));
    assert_eq!(lines(root, "app/.env"), None);
    assert_eq!(lines(root, "app/same.txt"), None);
    // The user has chosen only a part of the repository.
    let part = root.join("app");
    let files = uncommitted(&part);
    let names: Vec<&str> = files.iter().map(|(path, ..)| path.as_str()).collect();
    assert_eq!(names, [".env", "new.txt", "old.txt"]);
    assert_eq!(lines(&part, "new.txt"), Some(2));
    assert_eq!(lines(&part, "old.txt"), Some(1));
    assert_eq!(state(), before, "looking changes nothing");
    assert!(!root.join(".git/nobebot-draft").exists());
}

#[test]
fn counts_a_file_with_two_versions_once() {
    let sim = sim();
    let root = &sim.root.0;
    git(root, &["checkout", "-q", "-b", "other"]).unwrap();
    sim.write("a.txt", "one\nother\nthree\n");
    sim.commit("other");
    git(root, &["checkout", "-q", "main"]).unwrap();
    sim.write("a.txt", "one\nmine\nthree\n");
    sim.commit("mine");
    assert!(git(root, &["merge", "-q", "other"]).is_err());
    let before = sim.state();
    let lines = Lines::Counted {
        added: 4,
        removed: 0,
    };
    assert_eq!(
        uncommitted(root),
        [("a.txt".to_owned(), ChangeKind::Changed, lines)]
    );
    assert!(uncommitted_diff(root, "a.txt").is_some());
    assert_eq!(sim.state(), before);
}

#[test]
fn needs_a_commit_to_compare_with() {
    let dir = TempDir::new();
    let problem = || uncommitted_changes(&dir.0).unwrap_err().problem;
    assert_eq!(problem(), Problem::NoGit);
    git(&dir.0, &["init", "-q"]).unwrap();
    assert_eq!(problem(), Problem::NoCommit);
}

#[test]
fn the_version_is_new_when_only_the_words_are() {
    let sim = sim();
    let work = sim.prepare(1, "Words");
    let look = || changes(&sim.root.0, &work, false).unwrap();
    write(&work.place, "b.txt", "one\n");
    let first = look();
    assert_eq!(look(), first);
    write(&work.place, "b.txt", "two\n");
    let second = look();
    assert_eq!(second.files, first.files);
    assert_ne!(second.version, first.version);
}
