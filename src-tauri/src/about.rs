//! What the settings say about the app itself.

use std::{fs, process::Command};

use serde::Deserialize;
use tauri::{AppHandle, Manager, path::BaseDirectory};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The texts that come with the app. Names match `License` in src/panel/about.ts.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum License {
    Nobebot,
    Artwork,
    ThirdParty,
}

impl License {
    /// Must match `resources` in tauri.conf.json.
    fn file(self) -> &'static str {
        match self {
            Self::Nobebot => "licenses/nobebot.txt",
            Self::Artwork => "licenses/nobebot-artwork.md",
            Self::ThirdParty => "licenses/third-party.txt",
        }
    }
}

/// Nothing if the file is not there.
#[tauri::command(async)]
pub fn license(name: License, app: AppHandle) -> Option<String> {
    let file = app.path().resolve(name.file(), BaseDirectory::Resource);
    let file = file
        .inspect_err(|error| eprintln!("could not find a license: {error}"))
        .ok()?;
    fs::read_to_string(&file)
        .inspect_err(|error| eprintln!("could not read {}: {error}", file.display()))
        .ok()
}

#[tauri::command(async)]
pub fn open_repository() {
    open_page(REPOSITORY);
}

/// Opens an address in the browser of the user. The page of the panel may not do
/// that, so only addresses in this code get here.
pub fn open_page(address: &'static str) {
    let mut command = Command::new(if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    });
    if let Err(error) = command.arg(address).status() {
        eprintln!("could not open {address}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_license_comes_with_the_app() {
        let config = include_str!("../tauri.conf.json");
        for license in [License::Nobebot, License::Artwork, License::ThirdParty] {
            assert!(config.contains(&format!("\"{}\"", license.file())));
        }
    }
}
