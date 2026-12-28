//! Files that the user adds to a message. They stay where they are: nothing is copied
//! into the project or anywhere else. The engine gets what is in them together with the
//! message, and the conversation remembers only their paths.

use std::{
    collections::HashSet,
    fs::{self, File as Open},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::State;

use super::changes::is_secret;
use crate::agent::engine::Engine;

/// How much of a file says what it is.
const START: usize = 8 * 1024;
/// A picture that is written as text.
pub const SVG: &str = "image/svg+xml";
/// A message with more would hardly fit into the memory of a model.
const MAX_FILES: usize = 10;

/// Names match `FileKind` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Image,
    Audio,
    Video,
    Pdf,
    /// Something that no model can read.
    Other,
}

impl Kind {
    /// The biggest file of this kind that the engines take, in bytes.
    fn limit(self) -> u64 {
        match self {
            Self::Text => 200_000,
            // The API of Claude takes 5 MB, and a picture gets longer on its way.
            Self::Image => 3_700_000,
            Self::Audio => 15_000_000,
            Self::Pdf => 20_000_000,
            Self::Video | Self::Other => 0,
        }
    }
}

/// Matches `Attachment` in src/panel/view.ts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    /// For example `image/png`.
    pub mime: String,
    pub size: u64,
}

/// Why a file cannot be part of a message. Names match `FileProblem` in
/// src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    NotFound,
    NoAccess,
    /// A folder or something else that is no file.
    NotAFile,
    /// It probably contains passwords or keys, and the app never reads those.
    Secret,
    TooBig,
    TooMany,
    Failed,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::NoAccess,
            _ => Self::Failed,
        }
    }
}

/// A file with what is in it, ready for an engine.
#[derive(Clone, Debug)]
pub struct Part {
    pub file: File,
    /// Text as it is, and everything else in Base64.
    data: Arc<str>,
}

/// Finds out what a file is. Its name alone does not say it.
pub fn look(path: &Path) -> Result<File, Problem> {
    if !path.is_absolute() {
        return Err(Problem::NotFound);
    }
    // Also where a link leads to.
    let real = path.canonicalize()?;
    if is_secret(path) || is_secret(&real) {
        return Err(Problem::Secret);
    }
    let about = fs::metadata(&real)?;
    if !about.is_file() {
        return Err(Problem::NotAFile);
    }
    let mut start = Vec::new();
    Open::open(&real)?
        .take(START as u64)
        .read_to_end(&mut start)?;
    let ending = path.extension().and_then(|ending| ending.to_str());
    let ending = ending.unwrap_or_default().to_lowercase();
    let (kind, mut mime) = kind_of(&start, &ending);
    // The models read it as text, and the panel can draw it.
    if kind == Kind::Text && ending == "svg" {
        mime = SVG;
    }
    let name = path.file_name().ok_or(Problem::NotAFile)?;
    Ok(File {
        path: path.to_owned(),
        name: name.to_string_lossy().into_owned(),
        kind,
        mime: mime.to_owned(),
        size: about.len(),
    })
}

fn kind_of(start: &[u8], ending: &str) -> (Kind, &'static str) {
    let is_at = |at: usize, what: &[u8]| start.get(at..at + what.len()) == Some(what);
    let is_riff = |what: &[u8]| is_at(0, b"RIFF") && is_at(8, what);
    match () {
        () if is_at(0, b"\x89PNG\r\n\x1a\n") => (Kind::Image, "image/png"),
        () if is_at(0, b"\xff\xd8\xff") => (Kind::Image, "image/jpeg"),
        () if is_at(0, b"GIF8") => (Kind::Image, "image/gif"),
        () if is_riff(b"WEBP") => (Kind::Image, "image/webp"),
        () if is_at(4, b"ftypavif") => (Kind::Image, "image/avif"),
        () if is_at(0, b"BM") && ending == "bmp" => (Kind::Image, "image/bmp"),
        () if is_at(0, b"%PDF-") => (Kind::Pdf, "application/pdf"),
        () if is_riff(b"WAVE") => (Kind::Audio, "audio/wav"),
        () if is_at(0, b"fLaC") => (Kind::Audio, "audio/flac"),
        () if is_at(0, b"ID3") => (Kind::Audio, "audio/mpeg"),
        // Without a tag, it begins with the first piece of sound.
        () if ending == "mp3" && is_at(0, b"\xff") => (Kind::Audio, "audio/mpeg"),
        () if ending == "aac" && is_at(0, b"\xff") => (Kind::Audio, "audio/aac"),
        () if is_at(0, b"OggS") && ending == "ogv" => (Kind::Video, "video/ogg"),
        () if is_at(0, b"OggS") => (Kind::Audio, "audio/ogg"),
        () if is_at(4, b"ftypM4A") || (is_at(4, b"ftyp") && ending == "m4a") => {
            (Kind::Audio, "audio/mp4")
        }
        () if is_at(4, b"ftypqt") => (Kind::Video, "video/quicktime"),
        () if is_at(4, b"ftyp") => (Kind::Video, "video/mp4"),
        () if is_at(0, b"\x1a\x45\xdf\xa3") && ending == "webm" => (Kind::Video, "video/webm"),
        () if is_at(0, b"\x1a\x45\xdf\xa3") => (Kind::Video, "video/x-matroska"),
        () if is_text(start) => (Kind::Text, "text/plain"),
        () => (Kind::Other, "application/octet-stream"),
    }
}

/// The end may be in the middle of a letter.
fn is_text(start: &[u8]) -> bool {
    let is_whole = match std::str::from_utf8(start) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none() && start.len() == START,
    };
    is_whole && !start.contains(&0)
}

/// Reads it for a message. It may have changed since the user has chosen it.
pub fn read(path: &Path) -> Result<Part, Problem> {
    let file = look(path)?;
    if file.size > file.kind.limit() {
        return Err(Problem::TooBig);
    }
    let bytes = fs::read(path)?;
    if bytes.len() as u64 > file.kind.limit() {
        return Err(Problem::TooBig);
    }
    let data = if file.kind == Kind::Text {
        String::from_utf8(bytes).map_err(|_| Problem::Failed)?
    } else {
        STANDARD.encode(bytes)
    };
    Ok(Part {
        file,
        data: data.into(),
    })
}

impl Part {
    /// As the protocol wants it.
    pub fn block(&self) -> Value {
        let File {
            name, kind, mime, ..
        } = &self.file;
        match kind {
            Kind::Image => json!({ "type": "image", "mimeType": mime, "data": *self.data }),
            Kind::Audio => json!({ "type": "audio", "mimeType": mime, "data": *self.data }),
            Kind::Text => {
                // Nobody has to look for it on the disk, so it says no more than the name.
                let name = name.replace(['"', '\n', '<', '>'], "_");
                let text = format!(
                    "The user has added the file \"{name}\" to the message. This is in it:\n\n<file name=\"{name}\">\n{}\n</file>",
                    self.data
                );
                json!({ "type": "text", "text": text })
            }
            Kind::Pdf | Kind::Video | Kind::Other => json!({
                "type": "resource",
                "resource": { "uri": uri(name), "mimeType": mime, "blob": *self.data },
            }),
        }
    }
}

fn uri(name: &str) -> String {
    let mut uri = "attachment:///".to_owned();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            uri.push(byte.into());
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Whether a model can do something with a kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Yes,
    /// Nobody tells, so the user should know that.
    Unknown,
    No,
}

/// Text always works. Matches `Takes` in src/panel/view.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Takes {
    pub image: Support,
    pub audio: Support,
    pub video: Support,
    pub pdf: Support,
}

/// What a bot can do with files. `inputs` is what OpenCode says about its model.
///
/// Tried with OpenCode 2.6: it passes on pictures and PDF files, leaves out sounds
/// without a word, and does not know videos.
pub fn takes(engine: Engine, model: Option<&str>, inputs: Option<&[String]>) -> Takes {
    let (no, unknown) = (Support::No, Support::Unknown);
    match engine {
        Engine::Claude => Takes {
            image: Support::Yes,
            pdf: Support::Yes,
            audio: no,
            video: no,
        },
        Engine::OpenCode => {
            let knows = |what: &str| match inputs {
                None => unknown,
                Some(all) if all.iter().any(|input| input == what) => Support::Yes,
                Some(_) => no,
            };
            Takes {
                image: knows("image"),
                pdf: knows("pdf"),
                audio: no,
                video: no,
            }
        }
        // It only takes pictures, and that from every model that it offers.
        Engine::Codex => Takes {
            image: Support::Yes,
            audio: no,
            pdf: no,
            video: no,
        },
        // It says that it takes both, but not which of its models do.
        Engine::Antigravity => {
            let is_gemini = model.is_some_and(|model| model.to_lowercase().contains("gemini"));
            let both = if is_gemini { Support::Yes } else { unknown };
            Takes {
                image: both,
                audio: both,
                pdf: no,
                video: no,
            }
        }
    }
}

/// The files that the user has chosen since the start of the app. The panel can only
/// send and show these, and those in the conversations.
#[derive(Default)]
pub struct Chosen(Mutex<HashSet<PathBuf>>);

impl Chosen {
    pub fn has(&self, path: &Path) -> bool {
        self.0.lock().unwrap().contains(path)
    }
}

/// Matches `Added` in src/panel/view.ts.
#[derive(Debug, Serialize)]
pub struct Added {
    path: String,
    file: Option<File>,
    problem: Option<Problem>,
}

/// The user has chosen these files for a message. Nothing is sent yet.
#[tauri::command(async)]
pub fn attach(paths: Vec<String>, chosen: State<'_, Chosen>) -> Vec<Added> {
    let files = paths.into_iter().map(|path| {
        let found = look(Path::new(&path)).and_then(|file| {
            let is_small = file.kind.limit() == 0 || file.size <= file.kind.limit();
            is_small.then_some(file).ok_or(Problem::TooBig)
        });
        if let Ok(file) = &found {
            chosen.0.lock().unwrap().insert(file.path.clone());
        }
        let problem = found.as_ref().err().copied();
        Added {
            path,
            file: found.ok(),
            problem,
        }
    });
    files.collect()
}

/// Matches `Refused` in src/panel/view.ts.
#[derive(Debug, Serialize)]
pub struct Refused {
    path: String,
    problem: Problem,
}

/// Reads everything for a message, or says which file is in the way.
pub fn read_all(paths: Vec<String>, chosen: &Chosen) -> Result<Vec<Part>, Refused> {
    let refuse = |path: &str, problem| Refused {
        path: path.to_owned(),
        problem,
    };
    if let Some(path) = paths.get(MAX_FILES) {
        return Err(refuse(path, Problem::TooMany));
    }
    let parts = paths.iter().map(|path| {
        let file = Path::new(path);
        let part = if chosen.has(file) {
            read(file)
        } else {
            Err(Problem::NoAccess)
        };
        part.map_err(|problem| refuse(path, problem))
    });
    parts.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::folder::tests::TempDir;

    fn put(dir: &TempDir, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn looks_into_a_file_to_know_what_it_is() {
        let dir = TempDir::new();
        for (name, content, kind, mime) in [
            (
                "a.txt",
                &b"za\xc5\xbc\xc3\xb3\xc5\x82\xc4\x87"[..],
                Kind::Text,
                "text/plain",
            ),
            ("empty", b"", Kind::Text, "text/plain"),
            // The name says something else.
            ("b.txt", b"\x89PNG\r\n\x1a\n", Kind::Image, "image/png"),
            ("c.jpg", b"\xff\xd8\xff\xe0", Kind::Image, "image/jpeg"),
            ("d.mp3", b"ID3\x04", Kind::Audio, "audio/mpeg"),
            ("e.mp3", b"\xff\xfb\x90\x00", Kind::Audio, "audio/mpeg"),
            ("f.wav", b"RIFF1234WAVEfmt ", Kind::Audio, "audio/wav"),
            ("g.mp4", b"\0\0\0\x20ftypisom", Kind::Video, "video/mp4"),
            ("h.m4a", b"\0\0\0\x20ftypM4A ", Kind::Audio, "audio/mp4"),
            ("i.webm", b"\x1a\x45\xdf\xa3", Kind::Video, "video/webm"),
            ("j.pdf", b"%PDF-1.7", Kind::Pdf, "application/pdf"),
            (
                "k.png",
                b"\0\x01\x02",
                Kind::Other,
                "application/octet-stream",
            ),
            ("l.svg", b"<svg/>", Kind::Text, SVG),
            ("m.html", b"<svg/>", Kind::Text, "text/plain"),
        ] {
            let file = look(&put(&dir, name, content)).unwrap();
            assert_eq!((file.kind, file.mime.as_str()), (kind, mime), "{name}");
        }
        let mut long = vec![b'a'; START - 1];
        long.extend("ż".as_bytes());
        assert_eq!(look(&put(&dir, "long", &long)).unwrap().kind, Kind::Text);
    }

    #[test]
    fn never_reads_secrets_folders_or_what_nobody_has_chosen() {
        let dir = TempDir::new();
        let secret = put(&dir, ".env", b"KEY=1");
        assert_eq!(look(&secret), Err(Problem::Secret));
        #[cfg(unix)]
        {
            let link = dir.0.join("harmless.txt");
            std::os::unix::fs::symlink(&secret, &link).unwrap();
            assert_eq!(look(&link), Err(Problem::Secret));
        }
        assert_eq!(look(&dir.0), Err(Problem::NotAFile));
        assert_eq!(look(&dir.0.join("nothing")), Err(Problem::NotFound));
        assert_eq!(look(Path::new("Cargo.toml")), Err(Problem::NotFound));

        let notes = put(&dir, "notes.txt", b"hello");
        let path = notes.to_str().unwrap().to_owned();
        let chosen = Chosen::default();
        let refused = read_all(vec![path.clone()], &chosen).unwrap_err();
        assert_eq!(refused.problem, Problem::NoAccess);
        chosen.0.lock().unwrap().insert(notes.clone());
        assert_eq!(read_all(vec![path.clone()], &chosen).unwrap().len(), 1);
        let many = vec![path; MAX_FILES + 1];
        assert_eq!(
            read_all(many, &chosen).unwrap_err().problem,
            Problem::TooMany
        );
        // It has changed since then.
        fs::write(&notes, vec![b'a'; 200_001]).unwrap();
        assert_eq!(read(&notes).unwrap_err(), Problem::TooBig);
    }

    #[test]
    fn tells_the_engine_the_name_but_not_the_place() {
        let dir = TempDir::new();
        let mut notes = read(&put(&dir, "notes.txt", b"hello")).unwrap();
        // Windows has no such names, but others do.
        notes.file.name = "my \"notes\".txt".to_owned();
        let text = notes.block();
        let said = text["text"].as_str().unwrap();
        assert!(said.contains("my _notes_.txt") && said.contains("\nhello\n"));
        let picture = read(&put(&dir, "a.png", b"\x89PNG\r\n\x1a\n"))
            .unwrap()
            .block();
        assert_eq!(picture["mimeType"], "image/png");
        assert_eq!(picture["data"], "iVBORw0KGgo=");
        let pdf = read(&put(&dir, "ż 1.pdf", b"%PDF-")).unwrap().block();
        assert_eq!(pdf["resource"]["uri"], "attachment:///%C5%BC%201.pdf");
        for block in [text, picture, pdf] {
            assert!(!block.to_string().contains(dir.0.to_str().unwrap()));
        }
    }

    #[test]
    fn only_promises_what_the_model_can_do() {
        use Support::{No, Unknown, Yes};
        let inputs = ["text", "image"].map(str::to_owned);
        let known = takes(Engine::OpenCode, Some("x/y"), Some(&inputs));
        assert_eq!((known.image, known.pdf, known.audio), (Yes, No, No));
        let unknown = takes(Engine::OpenCode, None, None);
        assert_eq!(
            (unknown.image, unknown.pdf, unknown.audio),
            (Unknown, Unknown, No)
        );
        let gemini = takes(Engine::Antigravity, Some("gemini-3-pro"), None);
        assert_eq!((gemini.image, gemini.audio, gemini.video), (Yes, Yes, No));
        assert_eq!(takes(Engine::Antigravity, None, None).image, Unknown);
        assert_eq!(takes(Engine::Claude, None, None).audio, No);
    }
}
