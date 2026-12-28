//! Lets the user look for a folder or a file in the panel, if they do not want the
//! windows of the system, see `pick`. No names of files leave this module while the
//! user looks for a folder.

use std::{
    env, fs, io,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, ipc::Response};

pub const PICTURES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// More than a camera makes.
const MAX_PICTURE: u64 = 40 * 1024 * 1024;

/// What the user looks for. Names match `Wanted` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folders,
    Pictures,
    Files,
}

/// Names match `FolderProblem` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    NotFound,
    NoAccess,
    Exists,
    BadName,
    /// Not a picture that we can use.
    BadPicture,
    Failed,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::NoAccess,
            io::ErrorKind::AlreadyExists => Self::Exists,
            io::ErrorKind::InvalidInput | io::ErrorKind::InvalidFilename => Self::BadName,
            _ => Self::Failed,
        }
    }
}

/// A folder that the user looks into. Matches `Place` in src/panel/view.ts.
#[derive(Debug, PartialEq, Serialize)]
pub struct Place {
    /// Empty for the list of all drives on Windows, which is no folder.
    path: String,
    parent: Option<String>,
    folders: Vec<Inside>,
    /// Empty if the user looks for a folder.
    files: Vec<Inside>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Inside {
    name: String,
    path: String,
}

/// Without a path, it is the home folder, or the one for pictures.
#[tauri::command(async)]
pub fn look_into(path: Option<String>, kind: Kind, app: AppHandle) -> Result<Place, Problem> {
    let first = app.path().picture_dir().ok();
    let first = first.filter(|folder| kind == Kind::Pictures && folder.is_dir());
    look_at(path, kind, first)
}

fn look_at(path: Option<String>, kind: Kind, first: Option<PathBuf>) -> Result<Place, Problem> {
    match path {
        Some(path) if path.is_empty() && cfg!(windows) => Ok(drives()),
        Some(path) => look(&folder_at(&path)?, kind),
        None => {
            let folder = first.or_else(env::home_dir).ok_or(Problem::NotFound)?;
            look(&folder, kind)
        }
    }
}

/// The file that the user has chosen, as it is. The panel makes it small.
#[tauri::command(async)]
pub fn read_picture(path: String) -> Result<Response, Problem> {
    read(Path::new(&path)).map(Response::new)
}

fn read(path: &Path) -> Result<Vec<u8>, Problem> {
    if !path.is_absolute() || !is_picture(path) {
        return Err(Problem::BadPicture);
    }
    let about = fs::metadata(path)?;
    if !about.is_file() || about.len() > MAX_PICTURE {
        return Err(Problem::BadPicture);
    }
    let file = fs::read(path)?;
    // Whatever the name says.
    let is_webp = file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WEBP");
    let is_known = file.starts_with(b"\x89PNG\r\n\x1a\n") || file.starts_with(b"\xff\xd8\xff");
    (is_known || is_webp)
        .then_some(file)
        .ok_or(Problem::BadPicture)
}

fn is_picture(path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| PICTURES.contains(&ending.to_lowercase().as_str()))
}

/// Returns the path of the new folder.
#[tauri::command(async)]
pub fn create_folder(inside: String, name: String) -> Result<String, Problem> {
    create(&folder_at(&inside)?, &name)
}

/// Reads a path as the panel shows it, or as the user has typed it.
pub fn folder_at(path: &str) -> Result<PathBuf, Problem> {
    let path = Path::new(path.trim());
    let path = match (path.strip_prefix("~"), env::home_dir()) {
        // With a slash at the end only if there is something else.
        (Ok(rest), Some(home)) if rest.as_os_str().is_empty() => home,
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_owned(),
    };
    // It would depend on where the app was started.
    if !path.is_absolute() {
        return Err(Problem::NotFound);
    }
    let path = if cfg!(windows) {
        // `canonicalize` would turn it into another kind of path.
        std::path::absolute(path)?
    } else if path.components().any(|part| part == Component::ParentDir) {
        path.canonicalize()?
    } else {
        // Without a slash at the end.
        path.components().collect()
    };
    if fs::metadata(&path)?.is_dir() {
        Ok(path)
    } else {
        Err(Problem::NotFound)
    }
}

fn look(folder: &Path, kind: Kind) -> Result<Place, Problem> {
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(folder)?.filter_map(Result::ok) {
        let path = entry.path();
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // Hidden ones are seldom projects. The user can still type their path.
        if name.starts_with('.') {
            continue;
        }
        let is_wanted = match kind {
            Kind::Folders => false,
            Kind::Pictures => is_picture(&path),
            Kind::Files => true,
        };
        let list = if path.is_dir() {
            &mut folders
        } else if is_wanted && path.is_file() {
            &mut files
        } else {
            continue;
        };
        if let Ok(path) = path.into_os_string().into_string() {
            list.push(Inside { name, path });
        }
    }
    for list in [&mut folders, &mut files] {
        list.sort_by_cached_key(|inside| (inside.name.to_lowercase(), inside.name.clone()));
    }
    let parent = match folder.parent() {
        Some(parent) => Some(parent.display().to_string()),
        None => cfg!(windows).then(String::new),
    };
    Ok(Place {
        path: folder.to_str().ok_or(Problem::Failed)?.to_owned(),
        parent,
        folders,
        files,
    })
}

/// Windows has no folder that contains everything.
fn drives() -> Place {
    let drives = ('A'..='Z').map(|letter| format!("{letter}:\\"));
    Place {
        path: String::new(),
        parent: None,
        folders: drives
            .filter(|drive| Path::new(drive).is_dir())
            .map(|drive| Inside {
                name: drive.clone(),
                path: drive,
            })
            .collect(),
        files: Vec::new(),
    }
}

fn create(inside: &Path, name: &str) -> Result<String, Problem> {
    let name = name.trim();
    // Exactly one new folder, right here.
    let mut parts = Path::new(name).components();
    let is_name = matches!(parts.next(), Some(Component::Normal(part)) if part == name);
    if !is_name || parts.next().is_some() || name.contains(['/', '\\', ':', '\0']) {
        return Err(Problem::BadName);
    }
    let path = inside.join(name);
    fs::create_dir(&path)?;
    path.into_os_string()
        .into_string()
        .map_err(|_| Problem::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn names(place: &Place) -> Vec<&str> {
        place.folders.iter().map(|it| it.name.as_str()).collect()
    }

    #[test]
    fn shows_folders_but_neither_files_nor_hidden_ones() {
        let dir = TempDir::new();
        for name in ["beta", "Alfa", ".git"] {
            fs::create_dir(dir.0.join(name)).unwrap();
        }
        fs::write(dir.0.join("secret.txt"), "").unwrap();
        let place = look(&dir.0, Kind::Folders).unwrap();
        assert!(place.files.is_empty());
        assert_eq!(names(&place), ["Alfa", "beta"]);
        let parent = dir.0.parent().unwrap().display().to_string();
        assert_eq!(place.parent, Some(parent));
        // Everything that the panel gets can be opened again.
        assert!(look_at(Some(place.folders[0].path.clone()), Kind::Folders, None).is_ok());
    }

    #[test]
    fn shows_and_reads_only_pictures() {
        let dir = TempDir::new();
        let put = |name: &str, content: &[u8]| {
            let file = dir.0.join(name);
            fs::write(&file, content).unwrap();
            file
        };
        let photo = put("Me.JPG", b"\xff\xd8\xff and so on");
        let web = put("me.webp", b"RIFF1234WEBPVP8 ");
        let secret = put("secret.txt", b"\x89PNG\r\n\x1a\n");
        let fake = put("fake.png", b"root:x:0:0");
        put(".hidden.png", b"");
        let place = look_at(None, Kind::Pictures, Some(dir.0.clone())).unwrap();
        let shown: Vec<_> = place.files.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(shown, ["fake.png", "Me.JPG", "me.webp"]);
        let all = look(&dir.0, Kind::Files).unwrap().files;
        assert_eq!(all.len(), 4, "a hidden file stays hidden");
        assert!(read(&photo).is_ok() && read(&web).is_ok());
        for bad in [&secret, &fake, &dir.0, Path::new("Me.JPG")] {
            assert_eq!(read(bad), Err(Problem::BadPicture), "{}", bad.display());
        }
    }

    #[test]
    fn only_opens_folders_with_a_full_path() {
        let dir = TempDir::new();
        let file = dir.0.join("file");
        fs::write(&file, "").unwrap();
        for path in [&file, &dir.0.join("nothing"), Path::new("src")] {
            assert_eq!(folder_at(path.to_str().unwrap()), Err(Problem::NotFound));
        }
        assert_eq!(folder_at("~"), Ok(env::home_dir().unwrap()));
    }

    #[test]
    fn creates_exactly_one_folder_and_never_replaces_anything() {
        let dir = TempDir::new();
        let made = create(&dir.0, " sklep ").unwrap();
        assert_eq!(Path::new(&made), dir.0.join("sklep"));
        assert_eq!(create(&dir.0, "sklep"), Err(Problem::Exists));
        for name in ["", ".", "..", "a/b", "../x", "/x", "a\\b", "C:x"] {
            assert_eq!(create(&dir.0, name), Err(Problem::BadName), "{name}");
        }
        assert_eq!(names(&look(&dir.0, Kind::Folders).unwrap()), ["sklep"]);
    }
}
