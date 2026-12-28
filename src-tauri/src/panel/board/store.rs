//! The boards on the disk: every folder has a file of its own, which only the user can
//! read.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::Board;
use crate::{files, panel::secrets::redact};

pub struct Store {
    /// `None` if there is no place to save to.
    dir: Option<PathBuf>,
    /// Where the worktrees go.
    places: Option<PathBuf>,
}

impl Store {
    pub fn new(dir: Option<PathBuf>, places: Option<PathBuf>) -> Self {
        Self { dir, places }
    }

    pub fn load(&self) -> Vec<Board> {
        let Some(files) = self.dir.as_ref().and_then(|dir| fs::read_dir(dir).ok()) else {
            return Vec::new();
        };
        let files = files.flatten().map(|entry| entry.path());
        files.filter_map(|file| read(&file)).collect()
    }

    pub fn save(&self, board: &Board) {
        let Some(dir) = &self.dir else {
            return;
        };
        let name = format!("{}.json", key(&board.folder));
        let result = if board.cards.is_empty() {
            fs::remove_file(dir.join(name)).or_else(|error| {
                let is_gone = error.kind() == io::ErrorKind::NotFound;
                if is_gone { Ok(()) } else { Err(error) }
            })
        } else {
            let json = serde_json::to_vec(&without_secrets(board)).map_err(io::Error::other);
            json.and_then(|json| files::write(dir, &name, &json))
        };
        if let Err(error) = result {
            eprintln!("could not save a board: {error}");
        }
    }

    /// Where the worktrees of a board are. Not in the folder of the user, where they
    /// would be in the way, also for the tools of the project.
    pub fn home_of(&self, folder: &Path) -> Option<PathBuf> {
        Some(self.places.as_ref()?.join(key(folder)))
    }
}

fn key(folder: &Path) -> String {
    let digest = Sha256::digest(folder.as_os_str().as_encoded_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn without_secrets(board: &Board) -> Board {
    let mut board = board.clone();
    for card in &mut board.cards {
        card.title = redact(&card.title);
        card.text = redact(&card.text);
        card.wish = card.wish.as_deref().map(redact);
    }
    board
}

fn read(file: &Path) -> Option<Board> {
    if file.extension().is_none_or(|end| end != "json") {
        return None;
    }
    // Put aside before, by this very function.
    if file.to_string_lossy().ends_with(".broken.json") {
        return None;
    }
    let result = fs::read(file)
        .map_err(|error| error.to_string())
        .and_then(|json| serde_json::from_slice(&json).map_err(|error| error.to_string()));
    match result {
        Ok(board) => Some(board),
        Err(error) => {
            eprintln!("could not read a board: {error}");
            files::put_aside(file);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        panel::{board::Draft, folder::tests::TempDir},
        team::TeamId,
    };

    #[test]
    fn every_folder_has_its_own_file() {
        let dir = TempDir::new();
        let store = Store::new(Some(dir.0.join("boards")), Some(dir.0.join("worktrees")));
        assert!(store.load().is_empty());
        for folder in ["/shop", "/blog"] {
            let mut board = Board::new(folder.into());
            let title = format!("For {folder}");
            let draft = Draft {
                title,
                ..Draft::default()
            };
            board.add(draft, TeamId(1));
            store.save(&board);
        }
        let mut boards = store.load();
        boards.sort_by_key(|board| board.folder.clone());
        assert_eq!(boards.len(), 2);
        assert_eq!(boards[0].cards[0].title, "For /blog");
        assert_ne!(
            store.home_of(Path::new("/shop")),
            store.home_of(Path::new("/blog"))
        );
        // Nothing is left of an empty one.
        store.save(&Board::new("/blog".into()));
        assert_eq!(store.load().len(), 1);
        fs::write(dir.0.join("boards/broken.json"), "{").unwrap();
        assert_eq!(store.load().len(), 1);
        assert_eq!(store.load().len(), 1);
    }
}
