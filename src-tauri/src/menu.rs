//! The right-click menu of the dock. Its window has no title bar, so this is
//! also the way to open the panel and to quit the app. The page draws the menu
//! itself, see src/dock/menu.ts.

use std::sync::Mutex;

use serde::Serialize;
use tauri::State;

use crate::settings::{Language, Settings};

pub struct BotMenu {
    language: Mutex<Language>,
}

/// Matches `Menu` in src/dock/menu.ts.
#[derive(Serialize)]
pub struct MenuView {
    label: &'static str,
    open: &'static str,
    quit: &'static str,
}

impl BotMenu {
    pub fn new(settings: &Settings) -> Self {
        // Until the panel says which language the user reads.
        let language = settings.get().language.unwrap_or(Language::English);
        Self {
            language: Mutex::new(language),
        }
    }

    pub fn language(&self) -> Language {
        *self.language.lock().unwrap()
    }

    pub fn translate(&self, language: Language) {
        *self.language.lock().unwrap() = language;
    }
}

#[tauri::command]
pub fn bot_menu(menu: State<'_, BotMenu>) -> MenuView {
    match menu.language() {
        Language::Polish => MenuView {
            label: "Menu NobeBota",
            open: "Otwórz panel",
            quit: "Zamknij",
        },
        Language::English => MenuView {
            label: "NobeBot menu",
            open: "Open panel",
            quit: "Quit",
        },
    }
}
