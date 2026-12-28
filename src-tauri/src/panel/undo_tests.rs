use super::*;
use crate::panel::{changes::Snapshot, folder::tests::TempDir};

/// A folder in which bots and the user change files in turn.
struct Desk {
    dir: TempDir,
    ledger: Ledger,
}

impl Desk {
    fn new() -> Self {
        let mut ledger = Ledger::default();
        ledger.begin("the task");
        Self {
            dir: TempDir::new(),
            ledger,
        }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.dir.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.dir.0.join(path)).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.dir.0.join(path)).ok()
    }

    /// Everything that happens in `work` is from a bot.
    fn bot(&mut self, work: impl FnOnce(&Self)) {
        let before = Snapshot::take(&self.dir.0);
        work(self);
        let after = before.refresh(&self.dir.0);
        for path in before.differences(&after) {
            let old = match before.get(path) {
                Some(file) => Before::File(file.clone()),
                None if before.was_absent(path) => Before::Missing,
                None => Before::Unknown,
            };
            let new = after.get(path).cloned();
            let task = self.ledger.task();
            self.ledger.record(task, path.to_owned(), old, new, None);
        }
    }

    fn undo(&mut self, target: &Target, force: bool) -> Report {
        let plan = self.ledger.plan(&self.dir.0, target);
        self.ledger.undo(&self.dir.0, plan, force)
    }

    fn undo_file(&mut self, path: &str) -> Report {
        self.undo(&Target::File(path.into()), false)
    }

    /// What stops it, before the user is asked.
    fn obstacle(&mut self, target: &Target) -> Option<Obstacle> {
        self.ledger.plan(&self.dir.0, target).files[0].obstacle
    }
}

fn paths(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn takes_back_the_last_task_with_and_without_git() {
    for with_git in [true, false] {
        let mut desk = Desk::new();
        if with_git {
            desk.dir.git_init();
        }
        desk.write("changed.txt", "old\r\n");
        desk.write("src/deleted.bin", [0, 159, 146, 150]);
        desk.write("mine.txt", "mine");
        desk.bot(|desk| {
            desk.write("changed.txt", "new");
            desk.write("made/by/bot.txt", "x");
            fs::remove_dir_all(desk.dir.0.join("src")).unwrap();
        });
        desk.write("mine.txt", "mine, changed");
        desk.write("mine too.txt", "x");

        assert_eq!(desk.ledger.last_task(), Some("the task"));
        let report = desk.undo(&Target::LastTask, false);
        let all = paths(&["changed.txt", "made/by/bot.txt", "src/deleted.bin"]);
        assert_eq!((report.done, report.kept), (all, vec![]), "{with_git}");
        assert_eq!(desk.read("changed.txt").unwrap(), "old\r\n");
        assert_eq!(desk.read("made/by/bot.txt"), None);
        let bytes = fs::read(desk.dir.0.join("src/deleted.bin")).unwrap();
        assert_eq!(bytes, [0, 159, 146, 150]);
        assert_eq!(desk.read("mine.txt").unwrap(), "mine, changed");
        assert_eq!(desk.read("mine too.txt").unwrap(), "x");
        assert_eq!(desk.ledger.last_task(), None);
    }
}

#[test]
fn keeps_what_the_user_has_changed_after_the_bots() {
    let mut desk = Desk::new();
    for path in ["changed.txt", "deleted.txt", "other.txt"] {
        desk.write(path, "old");
    }
    desk.bot(|desk| {
        desk.write("changed.txt", "bot");
        desk.write("new.txt", "bot");
        desk.write("other.txt", "bot");
        desk.remove("deleted.txt");
    });
    for path in ["changed.txt", "new.txt", "deleted.txt"] {
        desk.write(path, "user");
    }
    let report = desk.undo(&Target::LastTask, false);
    assert_eq!(report.done, paths(&["other.txt"]));
    let kept = paths(&["changed.txt", "deleted.txt", "new.txt"]);
    let kept = kept.into_iter().map(|path| (path, Obstacle::ChangedSince));
    assert_eq!(report.kept, kept.collect::<Vec<_>>());
    for path in ["changed.txt", "new.txt", "deleted.txt"] {
        assert_eq!(desk.read(path).unwrap(), "user");
        assert_eq!(
            desk.undo_file(path).kept,
            [(path.into(), Obstacle::ChangedSince)]
        );
    }
    // Only if the user insists.
    let report = desk.undo(&Target::File("changed.txt".into()), true);
    assert_eq!(report.done, paths(&["changed.txt"]));
    assert_eq!(desk.read("changed.txt").unwrap(), "old");
}

#[test]
fn notices_what_changed_while_the_user_was_asked() {
    let mut desk = Desk::new();
    desk.write("a.txt", "old");
    desk.bot(|desk| desk.write("a.txt", "bot"));
    for force in [false, true] {
        let plan = desk.ledger.plan(&desk.dir.0, &Target::File("a.txt".into()));
        desk.write("a.txt", format!("user {force}"));
        let report = desk.ledger.undo(&desk.dir.0, plan, force);
        assert_eq!(report.kept, [("a.txt".into(), Obstacle::ChangedSince)]);
        assert_eq!(desk.read("a.txt").unwrap(), format!("user {force}"));
    }
}

#[test]
fn goes_back_to_the_version_of_the_user() {
    let mut desk = Desk::new();
    desk.write("a.txt", "old");
    desk.bot(|desk| desk.write("a.txt", "bot 1"));
    desk.write("a.txt", "user");
    desk.bot(|desk| desk.write("a.txt", "bot 2"));
    desk.bot(|desk| desk.write("a.txt", "bot 3"));

    let all = Target::LastTask;
    assert_eq!(desk.obstacle(&all), Some(Obstacle::ChangedBetween));
    let one = Target::File("a.txt".into());
    let plan = desk.ledger.plan(&desk.dir.0, &one);
    assert!(plan.files[0].keeps_yours && plan.files[0].obstacle.is_none());
    assert_eq!(desk.undo(&one, false).done.len(), 1);
    assert_eq!(desk.read("a.txt").unwrap(), "user");
    // What is left was changed by the user since.
    assert_eq!(desk.obstacle(&one), Some(Obstacle::ChangedSince));
}

#[test]
fn takes_back_one_task_after_the_other() {
    let mut desk = Desk::new();
    desk.write("a.txt", "old");
    desk.bot(|desk| desk.write("a.txt", "first"));
    desk.ledger.begin("second");
    desk.bot(|desk| {
        desk.write("a.txt", "second");
        desk.write("b.txt", "second");
    });
    // It only answers.
    desk.ledger.begin("a question");
    assert_eq!(desk.ledger.last_task(), Some("second"));
    desk.undo(&Target::LastTask, false);
    assert_eq!(desk.read("a.txt").unwrap(), "first");
    assert_eq!(desk.read("b.txt"), None);
    assert_eq!(desk.ledger.last_task(), Some("the task"));
    desk.undo(&Target::LastTask, false);
    assert_eq!(desk.read("a.txt").unwrap(), "old");
}

#[test]
fn one_file_goes_back_through_all_tasks() {
    let mut desk = Desk::new();
    desk.write("a.txt", "old");
    desk.bot(|desk| desk.write("a.txt", "first"));
    desk.ledger.begin("second");
    desk.bot(|desk| {
        desk.write("a.txt", "second");
        desk.write("b.txt", "x");
    });
    assert_eq!(desk.undo_file("a.txt").done, paths(&["a.txt"]));
    assert_eq!(desk.read("a.txt").unwrap(), "old");
    assert!(!desk.ledger.has(Path::new("a.txt")));
    assert_eq!(desk.read("b.txt").unwrap(), "x");
}

#[test]
fn says_what_it_cannot_take_back() {
    let mut desk = Desk::new();
    let big = "x".repeat(600 * 1024);
    desk.write("big.txt", &big);
    desk.write(".env", "KEY=1");
    desk.write("node_modules/x.js", "x");
    desk.bot(|desk| {
        desk.write("big.txt", "small");
        desk.write(".env", "KEY=22");
        desk.write("new big.txt", &big);
        desk.write("new/.env", "KEY=3");
    });
    let report = desk.undo(&Target::LastTask, false);
    // Those were not there, so nobody needs a copy.
    assert_eq!(report.done, paths(&["new/.env", "new big.txt"]));
    assert_eq!(
        report.kept,
        [
            (".env".into(), Obstacle::Secret),
            ("big.txt".into(), Obstacle::TooBig),
        ]
    );
    assert_eq!(desk.read(".env").unwrap(), "KEY=22");

    // Nobody knows whether the bot has made it.
    let after = File::look(&desk.dir.0, Path::new("node_modules/x.js"));
    let path = PathBuf::from("node_modules/x.js");
    desk.ledger
        .record(0, path.clone(), Before::Unknown, after, None);
    let report = desk.undo_file("node_modules/x.js");
    assert_eq!(report.kept, [(path, Obstacle::Unknown)]);
    assert!(desk.read("node_modules/x.js").is_some());
}

#[cfg(unix)]
#[test]
fn never_leaves_the_folder() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let outside = TempDir::new();
    fs::write(outside.0.join("a.txt"), "outside").unwrap();
    fs::write(outside.0.join("b.txt"), "bot").unwrap();
    let mut desk = Desk::new();
    desk.write("dir/a.txt", "old");
    desk.write("link.txt", "old");
    desk.write("run.sh", "old");
    let mode = |mode| fs::Permissions::from_mode(mode);
    fs::set_permissions(desk.dir.0.join("run.sh"), mode(0o755)).unwrap();
    desk.bot(|desk| {
        fs::remove_dir_all(desk.dir.0.join("dir")).unwrap();
        symlink(&outside.0, desk.dir.0.join("dir")).unwrap();
        desk.remove("link.txt");
        symlink(outside.0.join("a.txt"), desk.dir.0.join("link.txt")).unwrap();
        desk.remove("run.sh");
    });
    let report = desk.undo(&Target::LastTask, true);
    assert_eq!(report.done, paths(&["run.sh"]));
    assert_eq!(report.kept.len(), 2);
    assert_eq!(
        fs::read_to_string(outside.0.join("a.txt")).unwrap(),
        "outside"
    );
    let metadata = fs::metadata(desk.dir.0.join("run.sh")).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o755);
    let names = fs::read_dir(&desk.dir.0).unwrap().flatten();
    assert!(!names.into_iter().any(|entry| {
        let name = entry.file_name();
        name.to_string_lossy().starts_with(".nobebot")
    }));
}

#[test]
fn forgets_what_is_already_as_it_was() {
    let mut desk = Desk::new();
    desk.write("a.txt", "old");
    desk.bot(|desk| desk.write("a.txt", "first"));
    desk.ledger.begin("second");
    desk.bot(|desk| {
        desk.write("a.txt", "second");
        desk.write("temporary.txt", "x");
    });
    desk.bot(|desk| desk.remove("temporary.txt"));
    assert!(!desk.ledger.has(Path::new("temporary.txt")));
    let plan = desk.ledger.plan(&desk.dir.0, &Target::LastTask);
    assert_eq!(plan.files.len(), 1);
    // The user does it by hand.
    desk.write("a.txt", "first");
    let plan = desk.ledger.plan(&desk.dir.0, &Target::LastTask);
    assert_eq!(plan.files.len(), 1, "the task before");
    assert_eq!(desk.ledger.last_task(), Some("the task"));
}

/// For Windows and macOS it is the same file, and the only copy.
#[test]
fn does_not_delete_a_file_with_another_spelling() {
    let mut desk = Desk::new();
    desk.write("readme.md", "mine");
    desk.bot(|desk| {
        let place = |name| desk.dir.0.join(name);
        fs::rename(place("readme.md"), place("README.md")).unwrap();
    });
    desk.undo(&Target::LastTask, false);
    assert_eq!(desk.read("README.md").as_deref(), Some("mine"));
}
