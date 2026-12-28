//! Tells the user through the system what has happened, when they are not looking at
//! the panel. It says who it is about and in which folder, but nothing of what was
//! said, because others may see the screen as well.

use std::{path::Path, thread};

use notify_rust::Notification;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    menu::BotMenu,
    panel,
    settings::{Language, Settings},
    team::{Bot, Role},
};

/// Asks the panel to play its sound, see src/panel/sound.ts.
const CHIME: &str = "chime";

/// Names match `News` in src/dock/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum News {
    /// The answer ends with a question.
    Question,
    /// Somebody may not go on without the user.
    Permission,
    Done,
    Failed,
}

/// Does nothing if the user sees it anyway, or does not want to know.
pub fn tell(app: &AppHandle, news: News, bot: &Bot, folder: Option<&Path>) {
    let wishes = app.state::<Settings>().get().notify;
    if !wishes.wants(news) || panel::is_looked_at(app) {
        return;
    }
    if wishes.sound {
        let _ = app.emit_to(panel::LABEL, CHIME, ());
    }
    let language = app.try_state::<BotMenu>().map(|menu| menu.language());
    let (title, body) = describe(news, bot, folder, language.unwrap_or(Language::English));
    let app = app.clone();
    // It waits for the user, and the system may take its time.
    thread::spawn(move || show(&app, &title, &body));
}

fn show(app: &AppHandle, title: &str, body: &str) {
    #[cfg(all(unix, not(target_os = "macos")))]
    use notify_rust::Hint;

    let mut notification = Notification::new();
    notification.summary(title).body(body);
    #[cfg(all(unix, not(target_os = "macos")))]
    notification
        .appname("NobeBot")
        .icon("nobebot")
        // The panel has one of its own, because many desktops never play any.
        .hint(Hint::SuppressSound(true))
        // What a click does. Most desktops do not show the name.
        .action("default", "NobeBot");
    // Only an installed app has a name for the system.
    #[cfg(windows)]
    if !cfg!(debug_assertions) {
        notification.app_id(&app.config().identifier);
    }
    #[cfg(target_os = "macos")]
    if !cfg!(debug_assertions) {
        let _ = notify_rust::set_application(&app.config().identifier);
    }
    match notification.show() {
        #[cfg(all(unix, not(target_os = "macos")))]
        Ok(shown) => shown.wait_for_action(|action| {
            if action == "default" {
                panel::open(app);
            }
        }),
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        Ok(_) => {}
        Err(error) => eprintln!("could not show a notification: {error}"),
    }
}

fn describe(news: News, bot: &Bot, folder: Option<&Path>, language: Language) -> (String, String) {
    let is_polish = language == Language::Polish;
    let what = match news {
        News::Question => ["Pytanie", "Question"],
        News::Permission => ["Potrzebna zgoda", "Permission needed"],
        News::Done => ["Gotowe", "Done"],
        News::Failed => ["Błąd", "Error"],
    };
    let who = match bot.name.as_str() {
        "" => name(bot.role)[usize::from(!is_polish)],
        name => name,
    };
    let title = format!("{}: {who}", what[usize::from(!is_polish)]);
    let folder = folder.and_then(Path::file_name);
    let body = folder.map(|folder| {
        let label = if is_polish { "Folder" } else { "In folder" };
        format!("{label}: {}", folder.display())
    });
    (title, body.unwrap_or_default())
}

/// Must match `roles` in src/panel/text.ts.
fn name(role: Role) -> [&'static str; 2] {
    match role {
        Role::Boss => ["Szef", "Boss"],
        Role::Builder => ["Budowniczy", "Builder"],
        Role::Tester => ["Tester", "Tester"],
        Role::Reviewer => ["Recenzent", "Reviewer"],
        Role::Designer => ["Grafik", "Designer"],
        Role::Custom => ["Agent", "Agent"],
    }
}

/// Whether the user is asked something. Only looks at the end, where a question for
/// them belongs.
pub fn is_question(text: &str) -> bool {
    let is_around = |c: char| c.is_whitespace() || "*_`~\"'”’»)]".contains(c);
    text.trim_end_matches(is_around).ends_with(['?', '？', '؟'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::BotId;

    #[test]
    fn says_who_and_where_but_not_what() {
        let mut bot = Bot::new(BotId(1), Role::Tester);
        let folder = Path::new("/home/me/shop");
        let say = |news, bot: &Bot, language| describe(news, bot, Some(folder), language);
        let polish = say(News::Permission, &bot, Language::Polish);
        assert_eq!(
            polish,
            ("Potrzebna zgoda: Tester".into(), "Folder: shop".into())
        );
        bot.name = "Ada".into();
        let english = say(News::Question, &bot, Language::English);
        assert_eq!(english, ("Question: Ada".into(), "In folder: shop".into()));
        let nowhere = describe(News::Done, &bot, None, Language::English);
        assert_eq!(nowhere, ("Done: Ada".into(), String::new()));
    }

    #[test]
    fn names_the_roles_like_the_panel() {
        let code = include_str!("../../src/panel/text.ts");
        for role in Role::STANDARD.into_iter().chain([Role::Designer]) {
            for name in name(role) {
                assert!(code.contains(&format!(": \"{name}\"")), "{name}");
            }
        }
    }

    #[test]
    fn finds_questions_at_the_end() {
        for text in ["Which one?", "Done.\n\n**Co dalej?**\n", "(ok?)"] {
            assert!(is_question(text), "{text}");
        }
        for text in ["", "Why? Because.", "See /search?q", "Done."] {
            assert!(!is_question(text), "{text}");
        }
    }
}
