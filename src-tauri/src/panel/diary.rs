//! What the dock tells about a bot: its task, the last things that it has done, and
//! how that went. Only for as long as the app runs.

use std::{
    collections::{HashMap, VecDeque},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::Value;

use super::{
    chat::Room,
    view::{Notice, StepKind},
};
use crate::{agent::engine::Engine, team::BotId};

/// How many entries the dock shows.
const MAX_ENTRIES: usize = 3;

/// How a bot is doing. Names match `Mood` in src/dock/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    Free,
    Done,
    Failed,
    Working,
    /// Nothing goes on without the user.
    Waiting,
}

/// How far a bot is with the list that it has made itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

impl Progress {
    /// `None` without a list. Nobody makes up a number then.
    pub fn read(list: &Value) -> Option<Self> {
        let states = list.as_array()?.iter().map(|entry| &entry["status"]);
        let states: Vec<_> = states.filter(|status| *status != "cancelled").collect();
        let done = states.iter().filter(|status| **status == "completed");
        let (done, total) = (done.count(), states.len());
        (total > 0).then_some(Self { done, total })
    }
}

/// Names match `What` in src/dock/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum What {
    Step(StepKind),
    Event(Event),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    /// Somebody has given it a task.
    Task,
    /// It may not go on without the user.
    Asked,
    /// The user does not want that.
    Refused,
    /// The answer ends with a question.
    Question,
    Done,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// In milliseconds since 1970.
    pub at: u64,
    pub what: What,
    /// For example the file. May be empty.
    pub target: String,
}

/// How the work of a bot has ended, until the user has seen it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    pub mood: Mood,
    pub at: u64,
    pub room: Room,
    /// What went wrong, and what the bot is played by.
    pub notice: Option<(Notice, Engine)>,
}

#[derive(Default)]
pub struct Page {
    pub task: String,
    pub entries: VecDeque<Entry>,
    pub end: Option<End>,
    pub progress: Option<Progress>,
}

#[derive(Default)]
pub struct Diary(HashMap<BotId, Page>);

impl Diary {
    pub fn page(&self, bot: BotId) -> Option<&Page> {
        self.0.get(&bot)
    }

    pub fn log(&mut self, bot: BotId, what: What, target: String) {
        let entries = &mut self.0.entry(bot).or_default().entries;
        entries.push_back(Entry {
            at: now(),
            what,
            target,
        });
        if entries.len() > MAX_ENTRIES {
            entries.pop_front();
        }
    }

    pub fn begin(&mut self, bot: BotId, task: String) {
        self.log(bot, What::Event(Event::Task), task.clone());
        let page = self.0.entry(bot).or_default();
        page.task = task;
        page.end = None;
        page.progress = None;
    }

    pub fn progress(&mut self, bot: BotId, progress: Option<Progress>) {
        self.0.entry(bot).or_default().progress = progress;
    }

    pub fn end(&mut self, bot: BotId, mood: Mood, room: Room, notice: Option<(Notice, Engine)>) {
        self.0.entry(bot).or_default().end = Some(End {
            mood,
            at: now(),
            room,
            notice,
        });
    }

    /// The user knows how it went.
    pub fn forget_ends(&mut self, is_known: impl Fn(&End) -> bool) {
        for page in self.0.values_mut() {
            page.end.take_if(|end| is_known(end));
        }
    }

    pub fn forget(&mut self, bot: BotId) {
        self.0.remove(&bot);
    }
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// The first line without the marks of Markdown, because the dock shows only text.
pub fn plain(text: &str, limit: usize) -> String {
    let lines = text.lines().map(|line| {
        let line = line.trim_start_matches(['#', '>', '-', '*', ' ', '\t']);
        line.replace("**", "").replace('`', "")
    });
    let line = lines.map(|line| line.trim().to_owned());
    let line = line.into_iter().find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    super::chat::reveal(&line.chars().take(limit).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn progress_comes_only_from_a_list() {
        let list = |states: &[&str]| {
            let entries = states.iter().map(|status| json!({ "status": status }));
            Progress::read(&entries.collect::<Value>())
        };
        let progress = list(&[
            "completed",
            "completed",
            "in_progress",
            "pending",
            "cancelled",
        ]);
        assert_eq!(progress, Some(Progress { done: 2, total: 4 }));
        assert_eq!(list(&[]), None);
        assert_eq!(Progress::read(&Value::Null), None);
    }

    #[test]
    fn keeps_only_the_last_entries() {
        let mut diary = Diary::default();
        let bot = BotId(1);
        diary.begin(bot, "Task".into());
        for file in ["a", "b", "c"] {
            diary.log(bot, What::Step(StepKind::Read), file.into());
        }
        let page = diary.page(bot).unwrap();
        let files: Vec<_> = page.entries.iter().map(|e| e.target.as_str()).collect();
        assert_eq!(files, ["a", "b", "c"]);
        assert_eq!(page.task, "Task");
    }

    #[test]
    fn shows_text_and_no_marks() {
        assert_eq!(
            plain("\n## **Done** with `a.rs`\nMore", 40),
            "Done with a.rs"
        );
        assert_eq!(plain("- one", 2), "on");
        assert_eq!(plain("***", 9), "");
    }

    #[test]
    fn the_dock_knows_every_word() {
        let code = include_str!("../../../src/dock/view.ts");
        let words = |name: &str| {
            let (_, list) = code.split_once(&format!("export type {name} =")).unwrap();
            let (list, _) = list.split_once(';').unwrap();
            list.to_owned()
        };
        let json = |value: Value| value.to_string();
        for mood in [
            Mood::Free,
            Mood::Done,
            Mood::Failed,
            Mood::Working,
            Mood::Waiting,
        ] {
            assert!(words("Mood").contains(&json(json!(mood))), "{mood:?}");
        }
        for event in [
            Event::Task,
            Event::Asked,
            Event::Refused,
            Event::Question,
            Event::Done,
            Event::Failed,
            Event::Stopped,
        ] {
            assert!(words("What").contains(&json(json!(event))), "{event:?}");
        }
    }
}
