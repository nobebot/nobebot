//! Shows and hides the panel and the dock. The dock is always there, unless the user
//! has turned it off. Then closing the panel ends the app.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use serde::Deserialize;
use tauri::{App, AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::{
    dock,
    panel::{self, Panel},
    settings::Settings,
};

/// Asks the user in the panel whether to stop the agent and quit.
const CONFIRM_QUIT: &str = "confirm-quit";
/// Minimizing a window causes several events, and the first ones come before
/// the window knows that it is minimized.
const SETTLE: Duration = Duration::from_millis(120);

pub struct Windows {
    changes: Sender<()>,
    /// The user has been asked whether to quit, and has not answered.
    asked: AtomicBool,
}

pub fn setup(app: &App) {
    let (changes, changed) = mpsc::channel();
    app.manage(Windows {
        changes,
        asked: AtomicBool::new(false),
    });
    let app = app.handle().clone();
    thread::spawn(move || {
        while wait_until_settled(&changed, SETTLE) {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || switch(&handle));
        }
    });
}

/// Has to be called when the panel may have been opened, closed or minimized, or when
/// the user has turned the dock on or off.
pub fn panel_changed(app: &AppHandle) {
    // Only fails when the app is shutting down.
    let _ = app.state::<Windows>().changes.send(());
}

fn switch(app: &AppHandle) {
    let has_dock = app.state::<Settings>().get().dock;
    let result = if has_dock {
        dock::show(app)
    } else {
        dock::hide(app)
    };
    if let Err(error) = result {
        eprintln!("could not show or hide the dock: {error}");
    }
}

/// The user closes the panel with its title bar.
pub fn close_panel(app: &AppHandle) {
    if app.state::<Settings>().get().dock {
        panel::hide(app);
        panel_changed(app);
    } else {
        // There would be nothing left to click on.
        quit(app);
    }
}

/// Ends the app. If the agent is working, the user has to confirm it, unless they do
/// not want to be asked. Trying again counts as well, in case the panel does not respond.
pub fn quit(app: &AppHandle) {
    let is_asked = app.state::<Settings>().get().confirm_quit;
    let is_busy = is_asked && app.state::<Panel>().is_busy();
    let was_asked = app.state::<Windows>().asked.swap(true, Ordering::Relaxed);
    if !is_busy || was_asked || app.get_webview_window(panel::LABEL).is_none() {
        app.exit(0);
        return;
    }
    panel::open(app);
    if app.emit_to(panel::LABEL, CONFIRM_QUIT, ()).is_err() {
        app.exit(0);
    }
}

/// What the user does with a title bar.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Follows the mouse until its button is up. The desktop does that, so snapping works.
    Move,
    Menu,
    Minimize,
    /// Or back to the size before.
    Maximize,
    Close,
}

/// For the title bar in the page, see src/panel/title-bar.ts.
#[tauri::command]
pub fn act_on_panel(window: WebviewWindow, action: Action) -> tauri::Result<()> {
    match action {
        #[cfg(target_os = "linux")]
        Action::Move => crate::title_bar::follow_mouse(&window),
        #[cfg(not(target_os = "linux"))]
        Action::Move => window.start_dragging(),
        #[cfg(target_os = "linux")]
        Action::Menu => crate::title_bar::show_menu(&window),
        #[cfg(not(target_os = "linux"))]
        Action::Menu => Ok(()),
        Action::Minimize => window.minimize(),
        Action::Maximize if window.is_maximized()? => window.unmaximize(),
        Action::Maximize => window.maximize(),
        Action::Close => window.close(),
    }
}

#[tauri::command]
pub fn is_maximized(window: WebviewWindow) -> tauri::Result<bool> {
    window.is_maximized()
}

#[tauri::command]
pub fn open_panel(app: AppHandle) {
    panel::open(&app);
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    quit(&app);
}

/// The user was asked whether to quit, and wants to stay.
#[tauri::command]
pub fn keep_running(windows: State<'_, Windows>) {
    windows.asked.store(false, Ordering::Relaxed);
}

/// The page of the panel was hidden or shown, for example by minimizing it.
#[tauri::command]
pub fn visibility_changed(app: AppHandle) {
    panel_changed(&app);
}

/// Blocks until at least one event arrives and then none for `delay`.
/// Returns `false` once the sender is gone.
pub fn wait_until_settled(events: &Receiver<()>, delay: Duration) -> bool {
    if events.recv().is_err() {
        return false;
    }
    while events.recv_timeout(delay).is_ok() {}
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_events_settles_once() {
        let (tx, rx) = mpsc::channel();
        for _ in 0..50 {
            tx.send(()).unwrap();
        }
        assert!(wait_until_settled(&rx, Duration::from_millis(1)));
        assert!(rx.try_recv().is_err(), "the whole burst was consumed");
    }

    #[test]
    fn stops_when_the_window_is_gone() {
        let (tx, rx) = mpsc::channel::<()>();
        drop(tx);
        assert!(!wait_until_settled(&rx, Duration::from_millis(1)));
    }
}
