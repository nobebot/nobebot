//! What the bot is currently doing.

use std::{collections::HashMap, sync::Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    dock, panel,
    team::{BotId, TabId},
};

/// Sent to the dock when agents outside of the panel do something.
const GUEST_EVENT: &str = "guest-state";
/// Sent to the panel and to the dock.
const TEAM_EVENT: &str = "team-state";
/// Sent to the dock.
const DEMO_EVENT: &str = "demo-state";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BotState {
    #[default]
    Idle,
    Sleeping,
    Reading,
    Writing,
    Testing,
    /// The user has to decide something.
    Waiting,
    Error,
    Success,
}

impl BotState {
    pub const ALL: [Self; 8] = [
        Self::Idle,
        Self::Sleeping,
        Self::Reading,
        Self::Writing,
        Self::Testing,
        Self::Waiting,
        Self::Error,
        Self::Success,
    ];
}

/// The bots that the user can see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bot {
    /// Shows what all agents outside of the panel are doing, for example in a
    /// terminal. Sleeps if there are none.
    Guest,
    /// One of the team in a tab of the panel.
    Team(TabId, BotId),
}

/// What everyone in the panel is doing, in every tab.
pub type Team = HashMap<TabId, HashMap<BotId, BotState>>;

#[derive(Default)]
pub struct CurrentState {
    /// `None` is the same as sleeping.
    guest: Mutex<Option<BotState>>,
    team: Mutex<Team>,
    demo: Mutex<Option<BotState>>,
}

pub fn set(app: &AppHandle, bot: Bot, state: BotState) {
    let current = app.state::<CurrentState>();
    let result = match bot {
        Bot::Guest => {
            *current.guest.lock().unwrap() = Some(state);
            app.emit_to(dock::LABEL, GUEST_EVENT, state)
        }
        Bot::Team(tab, id) => {
            let mut team = current.team.lock().unwrap();
            team.entry(tab).or_default().insert(id, state);
            app.emit_to(panel::LABEL, TEAM_EVENT, &*team)
                .and_then(|()| app.emit_to(dock::LABEL, TEAM_EVENT, &*team))
        }
    };
    if let Err(error) = result {
        eprintln!("could not update the bot: {error}");
    }
}

/// All bots in the dock show `state` instead of what they are doing.
pub fn set_demo(app: &AppHandle, state: BotState) {
    *app.state::<CurrentState>().demo.lock().unwrap() = Some(state);
    if let Err(error) = app.emit_to(dock::LABEL, DEMO_EVENT, state) {
        eprintln!("could not update the bots: {error}");
    }
}

/// Lets the dock catch up on changes made before it was listening.
#[tauri::command]
pub fn guest_state(current: State<'_, CurrentState>) -> BotState {
    current.guest.lock().unwrap().unwrap_or(BotState::Sleeping)
}

#[tauri::command]
pub fn demo_state(current: State<'_, CurrentState>) -> Option<BotState> {
    *current.demo.lock().unwrap()
}

/// The bots of another profile come.
pub fn forget_team(app: &AppHandle) {
    app.state::<CurrentState>().team.lock().unwrap().clear();
}

#[tauri::command]
pub fn team_state(current: State<'_, CurrentState>) -> Team {
    current.team.lock().unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TypeScript makes sure that all of them are drawn.
    #[test]
    fn the_frontend_knows_every_state() {
        let code = include_str!("../../src/animation.ts");
        let (_, list) = code.split_once("export type BotState =").unwrap();
        let (list, _) = list.split_once(';').unwrap();
        let known: Vec<&str> = list.split('|').map(str::trim).skip(1).collect();
        let states = BotState::ALL.map(|state| serde_json::to_string(&state).unwrap());
        assert_eq!(known, states);
    }
}
