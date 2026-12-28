//! The windows of the system for choosing folders and files. The panel has a window of
//! its own as well, see `browse`, and the settings say which one the user wants.

use serde::Deserialize;
use tauri::{Manager, WebviewWindow, async_runtime};

use super::browse::{Kind, PICTURES, folder_at};

/// What the window says at its top, and where it begins.
#[derive(Deserialize)]
pub struct Wish {
    kind: Kind,
    title: String,
    start: Option<String>,
}

/// Nothing if the user has changed their mind. Only files can be more than one.
#[tauri::command]
pub async fn pick(wish: Wish, window: WebviewWindow) -> Vec<String> {
    let (sender, mut receiver) = async_runtime::channel(1);
    let app = window.app_handle().clone();
    // macOS only opens windows there, and GTK only works there.
    let is_asked = app.run_on_main_thread(move || {
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(&wish.title)
            .set_parent(&window);
        // The panel knows it in the short form, like `~/projects/app`.
        let start = wish.start.and_then(|start| folder_at(&start).ok());
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        if wish.kind == Kind::Pictures {
            dialog = dialog.add_filter(&wish.title, &PICTURES);
        }
        let (folder, file, files) = match wish.kind {
            Kind::Folders => (Some(dialog.pick_folder()), None, None),
            Kind::Pictures => (None, Some(dialog.pick_file()), None),
            Kind::Files => (None, None, Some(dialog.pick_files())),
        };
        async_runtime::spawn(async move {
            let mut chosen = Vec::new();
            if let Some(folder) = folder {
                chosen.extend(folder.await);
            }
            if let Some(file) = file {
                chosen.extend(file.await);
            }
            if let Some(files) = files {
                chosen.extend(files.await.into_iter().flatten());
            }
            let _ = sender.send(chosen).await;
        });
    });
    if let Err(error) = is_asked {
        eprintln!("could not open a window of the system: {error}");
        return Vec::new();
    }
    let chosen = receiver.recv().await.unwrap_or_default();
    let paths = chosen.iter().filter_map(|file| file.path().to_str());
    paths.map(str::to_owned).collect()
}
