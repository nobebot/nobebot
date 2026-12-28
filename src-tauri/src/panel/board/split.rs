//! The boss turns a goal of the user into cards. It only reads the project, and nothing
//! gets on the board before the user has agreed.

use std::{path::Path, sync::mpsc};

use serde::{Deserialize, Serialize};
use tauri::State;

use super::{Input, Lead, MAX_TEXT, MAX_TITLE, clean_files};
use crate::{
    agent::solo::Task,
    panel::{
        self, Panel,
        writer::{Code, Problem, Writing},
    },
    profiles::Profiles,
    team::{Permissions, Player, TabId, clean_line, clean_text},
};

/// More at once would be hard to check.
const MAX_CARDS: usize = 12;
const MAX_GOAL: usize = 4000;

/// A card that the user has not agreed to yet.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    title: String,
    #[serde(default)]
    text: String,
    /// What it will probably change.
    #[serde(default)]
    files: Vec<String>,
}

const PLANNER: &str = "You are the boss of a small team of coding agents. The user gives you a \
goal for the project in the current folder, and you split it into tasks for a board. You can read \
the files of the project, but you cannot change anything or run commands.

First look at the parts of the project that matter for the goal. Then answer with a JSON array and \
nothing else, in this form:
[{\"title\": \"…\", \"text\": \"…\", \"files\": [\"…\"]}]

Rules:
- Write in the language of the goal.
- One task is one change that makes sense on its own and can be tested on its own. Somebody works on \
it alone, on a separate branch, and does not see the other tasks. So the text says everything they \
need to know: what to change, where, and how to tell that it is done.
- \"files\" are all files that the task will probably change or create, as paths from the current \
folder. Look for them in the project, also for the tests and texts that have to change with it.
- Tasks without a common file are worked on at the same time, and each starts without the others. \
Tasks with a common file go one after the other, in the order of the list, and each starts when the \
user has accepted the one before. So give the tasks as few common files as possible, and put those \
that build on each other in the right order, with the file that they have in common.
- As few tasks as possible, and at most 12. A small goal is one task.
- The title has at most 60 characters, without a number. The text has 1 to 5 sentences.
- Do not repeat what is on the board already.
- Do not invent work that the user has not asked for.";

/// Lets the boss split a goal. May take minutes.
#[tauri::command(async)]
pub fn split_goal(
    request: u32,
    tab: TabId,
    goal: String,
    panel: State<'_, Panel>,
    writing: State<'_, Writing>,
    profiles: State<'_, Profiles>,
) -> Result<Vec<Proposal>, Problem> {
    let desk = panel.desk();
    let (sender, lead) = mpsc::channel();
    desk.send(panel::office::Input::Board(tab, Input::Boss(sender)));
    let lead = lead.recv().map_err(|_| Code::Failed)?;
    // The same rules as for a message to the boss.
    if !desk.trust.allows(lead.boss.engine, &lead.root) {
        return Err(Code::NotTrusted.into());
    }
    let player = lead.boss.player();
    let request_text = request_for(&goal, &lead);
    let task = task(&player, &lead.root, &request_text);
    let answer = writing.ask(request, &profiles, &task)?;
    read(&answer).ok_or_else(|| Problem {
        code: Code::NoCards,
        detail: clean_text(&answer, 300),
    })
}

fn task<'a>(player: &'a Player, folder: &'a Path, prompt: &'a str) -> Task<'a> {
    Task {
        player,
        may: Permissions {
            read: true,
            ..Permissions::default()
        },
        folder,
        system: PLANNER,
        prompt,
    }
}

fn request_for(goal: &str, lead: &Lead) -> String {
    let mut text = String::new();
    if !lead.boss.job.is_empty() {
        text = format!(
            "The user has told you this about your work:\n\n{}\n\n",
            lead.boss.job
        );
    }
    if !lead.planned.is_empty() {
        let planned = lead.planned.iter().map(|card| {
            if card.files.is_empty() {
                card.title.clone()
            } else {
                format!("{} ({})", card.title, card.files.join(", "))
            }
        });
        let planned = planned.collect::<Vec<_>>().join("\n- ");
        text.push_str(&format!("On the board already:\n- {planned}\n\n"));
    }
    text.push_str(&format!("The goal:\n\n{}", clean_text(goal, MAX_GOAL)));
    text
}

/// Finds the cards in the answer. Some models write something around them, whatever
/// they are told.
fn read(answer: &str) -> Option<Vec<Proposal>> {
    let begins = answer.match_indices('[').map(|(index, _)| index);
    let cards = begins.into_iter().find_map(|begin| {
        let mut values = serde_json::Deserializer::from_str(&answer[begin..]).into_iter();
        let cards: Vec<Proposal> = values.next()?.ok()?;
        (!cards.is_empty()).then_some(cards)
    })?;
    let cards = cards.into_iter().map(|card| Proposal {
        title: clean_line(&card.title, MAX_TITLE),
        text: clean_text(&card.text, MAX_TEXT),
        files: clean_files(&card.files),
    });
    let cards: Vec<Proposal> = cards
        .filter(|card| !card.title.is_empty())
        .take(MAX_CARDS)
        .collect();
    (!cards.is_empty()).then_some(cards)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::board::Planned;
    use crate::team::{Bot, BotId, Role};

    #[test]
    fn finds_the_cards_in_the_answer() {
        let answer = "Here you are [2 tasks]:\n```json\n[{\"title\": \"Add\\nlogin\", \"text\": \
\"In [src].\", \"files\": [\"./src/a.ts\"]}, {\"title\": \" \"}, {\"title\": \"Test it\"}]\n```\nGood luck!";
        let cards = read(answer).unwrap();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].title, "Add login");
        assert_eq!(cards[0].text, "In [src].");
        assert_eq!(cards[0].files, ["src/a.ts"]);
        assert_eq!(cards[1].text, "");
        assert!(cards[1].files.is_empty());
        assert_eq!(read("I cannot do that."), None);
        assert_eq!(read("[]"), None);
        assert_eq!(read("[1, 2]"), None);
    }

    #[test]
    fn the_boss_only_reads() {
        let player = Player::default();
        let may = task(&player, Path::new("/"), "").may;
        assert!(may.read && !may.edit && !may.run);
    }

    #[test]
    fn the_boss_knows_what_is_planned() {
        let mut boss = Bot::new(BotId(1), Role::Boss);
        boss.job = "Small steps.".into();
        let lead = Lead {
            root: "/shop".into(),
            boss,
            planned: vec![
                Planned {
                    title: "Login".into(),
                    files: vec!["a.ts".into(), "b.ts".into()],
                },
                Planned {
                    title: "Logout".into(),
                    files: Vec::new(),
                },
            ],
        };
        let request = request_for(" A cart ", &lead);
        assert!(request.contains("Small steps."));
        assert!(request.contains("- Login (a.ts, b.ts)\n- Logout\n"));
        assert!(request.ends_with("The goal:\n\nA cart"));
    }
}
