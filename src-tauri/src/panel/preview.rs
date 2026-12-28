//! Shows files to the user: those in the folder of a tab, those that they have added to
//! a message, and no others. The page only gets what is in them, and draws it as a
//! picture, a sound, a video or plain text. So nothing in a file can run. That also goes
//! for SVG: as a picture, the browser neither runs its scripts nor loads anything for it.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
};

use serde::Serialize;
use tauri::{State, ipc::Response};

use super::{
    Desk, Panel,
    attach::{Chosen, File, Kind, Problem, SVG, look},
    chat,
};
use crate::team::TabId;

/// Matches `Shown` in src/panel/view.ts.
#[derive(Debug, Serialize)]
pub struct Shown {
    file: File,
    /// Whether the panel can draw it.
    can_show: bool,
    /// Whether a program of the system may open it.
    can_open: bool,
}

/// The page has to hold the whole file, in bytes.
fn limit(file: &File) -> u64 {
    match file.kind {
        Kind::Text if file.mime == SVG => 2_000_000,
        Kind::Text => 500_000,
        Kind::Image => 50_000_000,
        Kind::Audio | Kind::Video => 200_000_000,
        Kind::Pdf | Kind::Other => 0,
    }
}

/// The system goes by the name and would run some files, for example scripts and
/// launchers that a bot has written. So the name has to fit to what is in the file.
fn can_open(file: &File) -> bool {
    let endings: &[&str] = match file.kind {
        Kind::Text => &["txt", "md", "csv", "log"],
        Kind::Image => &["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp"],
        Kind::Audio => &["mp3", "wav", "ogg", "oga", "opus", "flac", "m4a", "aac"],
        Kind::Video => &["mp4", "m4v", "mov", "webm", "mkv", "ogv"],
        Kind::Pdf => &["pdf"],
        Kind::Other => &[],
    };
    let ending = file.path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| endings.contains(&ending.to_lowercase().as_str()))
}

impl Desk {
    /// Whether a message in the tab came with it.
    fn has_file(&self, tab: TabId, path: &Path) -> bool {
        let (sender, answer) = mpsc::channel();
        self.tell(tab, chat::Input::HasFile(path.to_owned(), sender));
        answer.recv().unwrap_or_default()
    }
}

impl Panel {
    /// The file, if the user may see it here. Changes come with paths inside the folder.
    fn file(&self, chosen: &Chosen, tab: TabId, path: &str) -> Result<File, Problem> {
        let path = Path::new(path);
        let desk = self.desk();
        if path.is_absolute() && (chosen.has(path) || desk.has_file(tab, path)) {
            return look(path);
        }
        let folder = desk.place_of(tab).0.ok_or(Problem::NoAccess)?;
        look(&inside(&folder, path)?)
    }
}

/// Links may lead out of the folder, so this is about where they end.
fn inside(folder: &Path, path: &Path) -> Result<PathBuf, Problem> {
    let folder = folder.canonicalize()?;
    let real = folder.join(path).canonicalize()?;
    real.starts_with(&folder)
        .then_some(real)
        .ok_or(Problem::NoAccess)
}

#[tauri::command(async)]
pub fn preview(
    tab: TabId,
    path: String,
    chosen: State<'_, Chosen>,
    panel: State<'_, Panel>,
) -> Result<Shown, Problem> {
    let file = panel.file(&chosen, tab, &path)?;
    Ok(Shown {
        can_show: file.size <= limit(&file),
        can_open: can_open(&file),
        file,
    })
}

/// What is in the file, as it is.
#[tauri::command(async)]
pub fn read_preview(
    tab: TabId,
    path: String,
    chosen: State<'_, Chosen>,
    panel: State<'_, Panel>,
) -> Result<Response, Problem> {
    let file = panel.file(&chosen, tab, &path)?;
    if file.size > limit(&file) {
        return Err(Problem::TooBig);
    }
    Ok(Response::new(fs::read(&file.path)?))
}

/// Shows it in the program that the user has for such files.
#[tauri::command(async)]
pub fn open_in_system(
    tab: TabId,
    path: String,
    chosen: State<'_, Chosen>,
    panel: State<'_, Panel>,
) -> Result<(), Problem> {
    let file = panel.file(&chosen, tab, &path)?;
    if !can_open(&file) {
        return Err(Problem::NoAccess);
    }
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let path = file.path.to_string_lossy();
    // Windows gives long paths a beginning that its Explorer does not know.
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let done = Command::new(program).arg(path).status()?;
    // The one of Windows always says that it has failed.
    (done.success() || cfg!(windows))
        .then_some(())
        .ok_or(Problem::Failed)
}

/// Matches `Media` in src/panel/view.ts.
#[derive(Debug, Serialize)]
pub struct Media {
    /// Whether the page may play anything at all.
    ready: bool,
    /// What the user can enter into a terminal to get more formats.
    command: Option<&'static str>,
}

/// What the system can play. The page has to ask before the first sound: without some
/// parts of GStreamer, WebKitGTK does not complain but crashes, and takes the whole
/// window with it.
#[tauri::command(async)]
pub fn media() -> Media {
    if !cfg!(target_os = "linux") {
        return Media {
            ready: true,
            command: None,
        };
    }
    let has = |program: &str| Path::new("/usr/bin").join(program).exists();
    Media {
        ready: has_sound_output(),
        command: command_for(has, env::var_os("APPIMAGE").is_some()),
    }
}

fn command_for(has: impl Fn(&str) -> bool, is_app_image: bool) -> Option<&'static str> {
    let commands = [
        (
            "apt",
            "sudo apt install gstreamer1.0-plugins-good gstreamer1.0-libav",
        ),
        (
            "dnf",
            "sudo dnf install gstreamer1-plugins-good gstreamer1-plugin-libav gstreamer1-plugin-openh264",
        ),
        ("pacman", "sudo pacman -S gst-plugins-good gst-libav"),
        (
            "zypper",
            "sudo zypper install gstreamer-plugins-good gstreamer-plugins-libav",
        ),
    ];
    let (manager, command) = commands.into_iter().find(|(manager, _)| has(manager))?;
    // An AppImage brings the GStreamer of Debian, which only looks where Debian has it.
    (!is_app_image || manager == "apt").then_some(command)
}

/// GStreamer is a part of the app already, because of WebKitGTK. Looking it up like
/// this needs none of its files for developers.
#[cfg(target_os = "linux")]
fn has_sound_output() -> bool {
    use std::{
        ffi::{CStr, c_char, c_int, c_void},
        mem, ptr,
    };

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    type Init = unsafe extern "C" fn(*mut c_int, *mut c_void, *mut c_void) -> c_int;
    type Find = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type Drop = unsafe extern "C" fn(*mut c_void);

    // SAFETY: Null stands for everything that is loaded already.
    let look_up = |name: &CStr| unsafe { dlsym(ptr::null_mut(), name.as_ptr()) };
    let init = look_up(c"gst_init_check");
    let find = look_up(c"gst_element_factory_find");
    let drop = look_up(c"gst_object_unref");
    if init.is_null() || find.is_null() || drop.is_null() {
        return false;
    }
    // SAFETY: These are the types in the documentation of GStreamer 1.x. It may be
    // started more than once and from any thread, and takes null for all three.
    unsafe {
        let init = mem::transmute::<*mut c_void, Init>(init);
        let find = mem::transmute::<*mut c_void, Find>(find);
        let drop = mem::transmute::<*mut c_void, Drop>(drop);
        if init(ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) == 0 {
            return false;
        }
        let found = find(c"autoaudiosink".as_ptr());
        if found.is_null() {
            return false;
        }
        drop(found);
    }
    true
}

#[cfg(not(target_os = "linux"))]
fn has_sound_output() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    #[test]
    fn stays_in_the_folder() {
        let dir = TempDir::new();
        let folder = dir.0.join("shop");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.png"), "").unwrap();
        fs::write(dir.0.join("private.png"), "").unwrap();
        assert!(inside(&folder, Path::new("a.png")).is_ok());
        assert!(inside(&folder, &folder.join("a.png")).is_ok());
        let out = [Path::new("../private.png"), &dir.0.join("private.png")];
        for path in out {
            assert_eq!(inside(&folder, path), Err(Problem::NoAccess));
        }
        #[cfg(unix)]
        {
            let link = folder.join("link.png");
            std::os::unix::fs::symlink(dir.0.join("private.png"), link).unwrap();
            let link = inside(&folder, Path::new("link.png"));
            assert_eq!(link, Err(Problem::NoAccess));
        }
        assert_eq!(
            inside(&folder, Path::new("gone.png")),
            Err(Problem::NotFound)
        );
    }

    #[test]
    fn the_system_gets_nothing_that_it_would_run() {
        let dir = TempDir::new();
        let may_open = |name: &str, content: &[u8]| {
            let path = dir.0.join(name);
            fs::write(&path, content).unwrap();
            can_open(&look(&path).unwrap())
        };
        assert!(may_open("a.png", b"\x89PNG\r\n\x1a\n"));
        assert!(may_open("a.MP3", b"ID3"));
        assert!(may_open("notes.txt", b"hello"));
        for (name, content) in [
            ("run.sh", &b"#!/bin/sh"[..]),
            ("x.desktop", b"[Desktop Entry]"),
            ("page.html", b"<script>"),
            ("page.svg", b"<svg/>"),
            // It says that it is a sound.
            ("sound.html", b"ID3<script>"),
            ("tool.exe", b"ID3"),
            // It says that it is a picture.
            ("tool.png", b"MZ\0\0"),
            ("nothing", b"ID3"),
        ] {
            assert!(!may_open(name, content), "{name}");
        }
    }

    #[test]
    fn knows_the_command_of_the_system() {
        let command = |known: &'static str, is_app_image| {
            command_for(|program| program == known, is_app_image).unwrap_or_default()
        };
        assert!(command("apt", false).contains("gstreamer1.0-libav"));
        assert!(command("pacman", false).starts_with("sudo pacman"));
        assert_eq!(command("pacman", true), "");
        assert_eq!(command("nix", false), "");
    }
}
