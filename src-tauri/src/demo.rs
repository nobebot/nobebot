//! Demo mode: shows the animations without a coding agent. Only for working on NobeBot,
//! with `--demo`.

use std::{thread, time::Duration};

use tauri::AppHandle;

use crate::state::{self, BotState};

/// How long each state is shown.
const STEP: Duration = Duration::from_secs(5);

/// All bots in the dock show one state after the other, until the app ends.
pub fn play(app: AppHandle) {
    thread::spawn(move || {
        for state in BotState::ALL.into_iter().cycle() {
            state::set_demo(&app, state);
            thread::sleep(STEP);
        }
    });
}
