// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod agent;
mod awake;
mod crew;
mod demo;
mod director;
mod dock;
mod event;
mod files;
mod install;
mod menu;
mod news;
mod panel;
mod picture;
mod profiles;
mod receiver;
mod settings;
mod skills;
mod state;
mod stats;
mod team;
#[cfg(target_os = "linux")]
mod title_bar;
mod update;
mod uuid;
#[cfg(target_os = "linux")]
mod window_icon;
mod windows;

use std::{io, sync::Mutex};

use tauri::{App, AppHandle, Manager, RunEvent};

use crate::{
    awake::Awake,
    director::Director,
    install::Installer,
    menu::BotMenu,
    profiles::{Dirs, Profiles},
    receiver::Receiver,
    settings::Settings,
};

fn main() {
    let has_flag = |flag: &str| std::env::args().skip(1).any(|arg| arg == flag);
    let play_demo = has_flag("--demo");
    // Shows what new users see. It reads and saves no settings, but installing a
    // program is real.
    let is_first_start = has_flag("--first-start");

    let mut context = tauri::generate_context!();
    dock::configure(context.config_mut(), has_flag("--solid-background"));
    // The windows get the logo in many sizes instead, see `window_icon`.
    #[cfg(target_os = "linux")]
    context.set_default_window_icon(None);

    tauri::Builder::default()
        // Its own name, because the package for Linux is called `nobebot`.
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("NobeBot")
                .build(),
        )
        // Its commands are in no capability, so only src/update.rs uses it.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state::CurrentState::default())
        .invoke_handler(tauri::generate_handler![
            menu::bot_menu,
            dock::place_dock,
            dock::set_dock_parts,
            dock::focus_dock,
            dock::drag_dock,
            dock::drop_dock,
            state::guest_state,
            state::demo_state,
            state::team_state,
            panel::panel_ready,
            panel::dock_ready,
            panel::mark_seen,
            panel::open_talk,
            panel::browse::look_into,
            panel::browse::create_folder,
            panel::browse::read_picture,
            panel::pick::pick,
            panel::attach::attach,
            panel::preview::preview,
            panel::preview::read_preview,
            panel::preview::open_in_system,
            panel::preview::media,
            panel::takes,
            panel::choose_folder,
            panel::known_folders,
            panel::forget_folder,
            panel::refresh_folder,
            panel::set_access,
            panel::forget_command,
            panel::trust_folder,
            panel::select_team,
            panel::select_team_here,
            panel::select_tab,
            panel::add_tab,
            panel::rename_tab,
            panel::remove_tab,
            panel::create_team,
            panel::rename_team,
            panel::remove_team,
            panel::add_bot,
            panel::change_bot,
            panel::remove_bot,
            panel::catalog,
            panel::show_talk,
            panel::send_message,
            panel::give_task,
            panel::compact,
            panel::stop_agent,
            panel::answer_question,
            panel::new_chat,
            panel::file_changes,
            panel::plan_undo,
            panel::undo,
            panel::approvals,
            panel::remove_approval,
            panel::bring_back_tabs,
            panel::clear_history,
            panel::switch_profile,
            panel::stats,
            panel::writer::write_role,
            panel::recruit::propose_team,
            panel::recruit::found_team,
            panel::recruit::ask_about_folder,
            panel::recruit::agree_to_folder,
            panel::board::commands::change_board,
            panel::board::commands::card_changes,
            panel::board::commands::card_diff,
            panel::board::commands::uncommitted_diff,
            panel::board::commands::card_output,
            panel::board::commands::history,
            panel::board::commands::moment_changes,
            panel::board::commands::moment_diff,
            panel::board::split::split_goal,
            panel::writer::cancel_writing,
            profiles::profiles,
            profiles::create_profile,
            profiles::change_profile,
            profiles::remove_profile,
            profiles::set_picture,
            profiles::remove_picture,
            profiles::profile_picture,
            windows::open_panel,
            windows::act_on_panel,
            windows::is_maximized,
            windows::quit_app,
            windows::keep_running,
            windows::visibility_changed,
            skills::commands::skills,
            skills::commands::read_skill,
            skills::commands::edit_skill,
            skills::commands::write_skill,
            skills::commands::create_skill,
            skills::commands::remove_skill,
            skills::commands::accept_skill,
            skills::commands::assign_skill,
            skills::commands::look_for_skills,
            skills::commands::review_skill,
            skills::commands::read_draft,
            skills::commands::install_skills,
            skills::commands::cancel_skills,
            skills::commands::look_for_update,
            skills::commands::update_diff,
            skills::commands::update_skill,
            settings::settings,
            settings::set_preference,
            settings::use_language,
            settings::autostart,
            settings::set_autostart,
            settings::set_provider,
            install::providers,
            install::install_provider,
            install::cancel_install,
            install::open_sign_in,
            install::finish_first_start,
            agent::claude::open_claude_rules,
            about::license,
            about::open_repository,
            update::new_version,
            update::check_for_update,
            update::set_update_checks,
            update::install_update,
            update::cancel_update,
            update::open_downloads,
        ])
        .setup(move |app| Ok(setup(app, play_demo, is_first_start)?))
        .build(context)
        .expect("error while starting NobeBot")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<panel::Panel>().save();
                stop_all(app);
            }
        });
}

/// Before the app ends, after the teams were saved.
fn stop_all(app: &AppHandle) {
    agent::process::stop_all();
    install::stop_all();
    // The process ends without dropping managed state.
    app.state::<RunningReceiver>().0.lock().unwrap().take();
}

struct RunningReceiver(Mutex<Option<Receiver>>);

fn setup(app: &App, play_demo: bool, is_first_start: bool) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    window_icon::set_up();

    let director = Director::new(app.handle().clone());
    // The events still go to the copy that the user works with.
    let receiver = (!is_first_start).then(|| start_receiver(app, director.clone()));
    app.manage(RunningReceiver(Mutex::new(receiver.flatten())));

    let dirs = (!is_first_start).then(|| dirs(app)).flatten();
    let profiles = Profiles::load(dirs)?;
    app.manage(Settings::load(profiles.current_place().settings()));
    app.manage(profiles);
    app.manage(Installer::default());
    app.manage(Awake::new());
    windows::setup(app);
    panel::setup(app, director);
    update::setup(app.handle());

    app.manage(BotMenu::new(&app.state::<Settings>()));
    dock::setup(app);
    if play_demo {
        demo::play(app.handle().clone());
        dock::show(app.handle())
    } else {
        panel::open(app.handle());
        Ok(())
    }
}

/// Without them, the app still works, but remembers nothing.
fn dirs(app: &App) -> Option<Dirs> {
    let path = app.path();
    let dirs = path.app_config_dir().and_then(|config| {
        let data = path.app_local_data_dir()?;
        Ok(Dirs { config, data })
    });
    dirs.inspect_err(|error| eprintln!("could not find the folders of the app: {error}"))
        .ok()
}

/// Without the receiver the bot is still nice to look at, so keep going.
fn start_receiver(app: &App, director: Director) -> Option<Receiver> {
    app.path()
        .app_local_data_dir()
        .map_err(io::Error::other)
        .and_then(|dir| Receiver::start(&dir, move |event| director.event(event)))
        .inspect_err(|error| eprintln!("could not start the event receiver: {error}"))
        .ok()
}
