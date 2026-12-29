use std::{
    fs,
    io::{BufRead, BufReader, Cursor, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::Arc,
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use minisign::{KeyAlgorithm, KeyPair};
use serde_json::json;
use tauri::{
    App,
    async_runtime::block_on,
    test::{MockRuntime, mock_builder, mock_context, noop_assets},
};

use super::*;
use crate::panel::folder::tests::TempDir;

/// What the server says to a request.
#[derive(Clone)]
enum Answer {
    Whole(Vec<u8>),
    /// The connection ends after the first half.
    Half(Vec<u8>),
    /// Nothing comes after the first half.
    Stuck(Vec<u8>),
    Status(&'static str),
}

struct Server {
    address: String,
    answers: Arc<Mutex<Vec<(&'static str, Answer)>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers = Arc::<Mutex<Vec<(&str, Answer)>>>::default();
        let known = answers.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let known = known.clone();
                thread::spawn(move || serve(stream.unwrap(), &known));
            }
        });
        Self { address, answers }
    }

    fn answer(&self, path: &'static str, answer: Answer) {
        let mut answers = self.answers.lock().unwrap();
        answers.retain(|(known, _)| *known != path);
        answers.push((path, answer));
    }
}

fn serve(mut stream: TcpStream, known: &Mutex<Vec<(&'static str, Answer)>>) {
    let lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let head: Vec<String> = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let Some(path) = head.first().and_then(|line| line.split(' ').nth(1)) else {
        return;
    };
    let answers = known.lock().unwrap().clone();
    let answer = answers.into_iter().find(|(known, _)| *known == path);
    let answer = answer.map_or(Answer::Status("404 Not Found"), |(_, answer)| answer);
    let (status, content, sent) = match &answer {
        Answer::Whole(content) => ("200 OK", content.as_slice(), content.len()),
        Answer::Half(content) | Answer::Stuck(content) => {
            ("200 OK", content.as_slice(), content.len() / 2)
        }
        Answer::Status(status) => (*status, [].as_slice(), 0),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        content.len()
    );
    // The client may have heard enough.
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&content[..sent]);
    if matches!(answer, Answer::Stuck(_)) {
        thread::sleep(Duration::from_secs(60));
    }
}

/// Only lives as long as the test, and has nothing to do with the real one.
fn key() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

/// As `tauri signer sign` does it.
fn sign(key: &KeyPair, content: &[u8], comment: &str) -> String {
    let signature = minisign::sign(
        Some(&key.pk),
        &key.sk,
        Cursor::new(content),
        Some(comment),
        None,
    );
    BASE64_STANDARD.encode(signature.unwrap().into_string())
}

const FILE: &str = "/NobeBot.AppImage";
const LIST: &str = "/latest.json";

/// Something that looks like a program for Linux.
fn program(text: &str) -> Vec<u8> {
    let mut content = b"\x7fELF".to_vec();
    content.resize(300_000, b' ');
    content.extend(text.as_bytes());
    content
}

/// An installed version 0.1.0, and a server with a new version.
struct Sim {
    app: App<MockRuntime>,
    server: Server,
    key: KeyPair,
    temp: TempDir,
    installed: PathBuf,
}

impl Sim {
    fn new() -> Self {
        let (server, key, temp) = (Server::start(), key(), TempDir::new());
        let installed = temp.0.join("NobeBot.AppImage");
        fs::write(&installed, program("old")).unwrap();
        fs::write(temp.0.join("panel.json"), "teams").unwrap();
        let mut context = mock_context(noop_assets());
        let public = key.pk.to_box().unwrap().to_string();
        let config = json!({
            "pubkey": BASE64_STANDARD.encode(public),
            "endpoints": [format!("{}{LIST}", server.address)],
            "requireSignedVersion": true,
        });
        let plugins = &mut context.config_mut().plugins.0;
        plugins.insert("updater".into(), config);
        let app = mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        Self {
            app,
            server,
            key,
            temp,
            installed,
        }
    }

    fn list(&self, version: &str, signature: &str) {
        let target = tauri_plugin_updater::target().unwrap();
        let list = json!({
            "version": version,
            "notes": "- Bots can fly",
            "platforms": { target: {
                "url": format!("{}{FILE}", self.server.address),
                "signature": signature,
            } },
        });
        let list = Answer::Whole(list.to_string().into());
        self.server.answer(LIST, list);
    }

    /// Everything about it is right.
    fn release(&self, version: &str) -> Vec<u8> {
        let content = program(version);
        let comment = format!("timestamp:1\tfile:NobeBot.AppImage\tversion:{version}");
        self.list(version, &sign(&self.key, &content, &comment));
        self.server.answer(FILE, Answer::Whole(content.clone()));
        content
    }

    fn check(&self) -> Result<Option<Update>, Problem> {
        let builder = self.app.updater_builder();
        block_on(check(builder.executable_path(&self.installed), false))
    }

    fn download(&self) -> Result<Vec<u8>, Problem> {
        let update = self.check()?.expect("there is a new version");
        block_on(download(&update, &Stop::default(), || false, |_| ()))
    }

    /// The installed program and the files next to it are as they were.
    fn is_untouched(&self) -> bool {
        fs::read(&self.installed).unwrap() == program("old") && self.keeps_data()
    }

    fn keeps_data(&self) -> bool {
        fs::read_dir(&self.temp.0).unwrap().count() == 2
            && fs::read(self.temp.0.join("panel.json")).unwrap() == b"teams"
    }
}

#[test]
fn finds_downloads_and_checks_a_new_version() {
    let sim = Sim::new();
    let content = sim.release("0.2.0");
    let update = sim.check().unwrap().unwrap();
    let news = NewVersion::of(&update);
    assert_eq!(
        (news.version.as_str(), news.notes.as_str()),
        ("0.2.0", "- Bots can fly")
    );
    let seen = Mutex::new(Vec::new());
    let report = |progress| seen.lock().unwrap().push(progress);
    let bytes = block_on(download(&update, &Stop::default(), || false, report));
    assert!(bytes.unwrap() == content);
    let size = content.len() as u64;
    let last = Progress::Download {
        done: size,
        size: Some(size),
    };
    assert_eq!(seen.lock().unwrap().last(), Some(&last));
    assert!(sim.is_untouched(), "a download alone changes nothing");
}

/// The others get an installer instead, which only runs there.
#[cfg(target_os = "linux")]
#[test]
fn replaces_the_program_and_nothing_else() {
    use std::os::unix::fs::PermissionsExt;

    let sim = Sim::new();
    let mode = |mode| fs::Permissions::from_mode(mode);
    fs::set_permissions(&sim.installed, mode(0o755)).unwrap();
    let content = sim.release("0.2.0");
    let update = sim.check().unwrap().unwrap();
    let bytes = sim.download().unwrap();
    update.install(bytes).unwrap();
    assert!(fs::read(&sim.installed).unwrap() == content);
    let permissions = sim.installed.metadata().unwrap().permissions();
    assert_eq!(permissions.mode() & 0o777, 0o755);
    assert!(sim.keeps_data());
}

#[test]
fn refuses_a_file_with_a_wrong_signature() {
    let sim = Sim::new();
    let content = program("0.2.0");
    let right = "timestamp:1\tfile:NobeBot.AppImage\tversion:0.2.0";
    let refused = |signature: &str, content: &[u8], why: &str| {
        sim.list("0.2.0", signature);
        sim.server.answer(FILE, Answer::Whole(content.to_vec()));
        assert_eq!(sim.download(), Err(Problem::WrongSignature), "{why}");
        // Not even if it gets past the download.
        let update = sim.check().unwrap().unwrap();
        let result = update.install(content).map_err(Problem::from);
        assert_eq!(result, Err(Problem::WrongSignature), "{why}");
        assert!(sim.is_untouched(), "{why}");
    };
    refused(&sign(&key(), &content, right), &content, "of somebody else");
    let good = sign(&sim.key, &content, right);
    refused(&good, &program("0.2.O"), "the file was changed");
    refused("", &content, "without a signature");
    refused("?", &content, "not a signature");
    // An old file with a known hole must not come back as a new version.
    let old = sign(&sim.key, &content, "timestamp:1\tversion:0.1.0");
    refused(&old, &content, "of another version");
    let unknown = sign(&sim.key, &content, "timestamp:1");
    refused(&unknown, &content, "of an unknown version");

    sim.list("0.2.0", &good);
    sim.server.answer(FILE, Answer::Whole(content));
    assert!(sim.download().is_ok(), "only the right one passes");
}

#[test]
fn does_nothing_without_a_connection() {
    let mut sim = Sim::new();
    sim.release("0.2.0");
    let mut update = sim.check().unwrap().unwrap();
    // Nobody listens there.
    let nowhere = "http://127.0.0.1:1/latest.json".parse().unwrap();
    let builder = sim.app.updater_builder().endpoints(vec![nowhere]).unwrap();
    let result = block_on(check(builder, false)).map(|_| ());
    assert_eq!(result, Err(Problem::NoConnection));

    // It was there when the user has seen the new version, but not any more.
    update.download_url = "http://127.0.0.1:1/file".parse().unwrap();
    let result = block_on(download(&update, &Stop::default(), || false, |_| ()));
    assert_eq!(result, Err(Problem::NoConnection));
    assert!(sim.is_untouched());

    sim.server.address = "http://127.0.0.1:1".into();
    sim.release("0.3.0");
    assert_eq!(sim.download(), Err(Problem::NoConnection));
}

#[test]
fn an_interrupted_download_changes_nothing() {
    let sim = Sim::new();
    let content = sim.release("0.2.0");
    sim.server.answer(FILE, Answer::Half(content.clone()));
    assert_eq!(sim.download(), Err(Problem::NoConnection));
    sim.server
        .answer(FILE, Answer::Status("503 Service Unavailable"));
    assert_eq!(sim.download(), Err(Problem::NoConnection));
    assert!(sim.is_untouched());

    // The next try starts from the beginning.
    sim.server.answer(FILE, Answer::Whole(content.clone()));
    assert!(sim.download() == Ok(content));
}

#[test]
fn the_user_and_the_bots_can_stop_a_download() {
    let sim = Sim::new();
    let content = sim.release("0.2.0");
    sim.server.answer(FILE, Answer::Stuck(content));
    let update = sim.check().unwrap().unwrap();

    let stop = Stop::default();
    let cancel = |progress| {
        // As soon as something has arrived.
        if matches!(progress, Progress::Download { done: 1.., .. }) {
            stop.because_of(Problem::Cancelled);
        }
    };
    let result = block_on(download(&update, &stop, || false, cancel));
    assert_eq!(result, Err(Problem::Cancelled));

    let result = block_on(download(&update, &Stop::default(), || true, |_| ()));
    assert_eq!(result, Err(Problem::Busy), "a bot has begun to work");
    assert!(sim.is_untouched());
}

#[test]
fn says_why_there_is_nothing_to_download() {
    let sim = Sim::new();
    let check = || sim.check().map(|update| update.map(|_| ()));
    // There is no release yet, or only a draft.
    assert_eq!(check(), Err(Problem::NoRelease));
    for old in ["0.1.0", "0.0.9"] {
        sim.release(old);
        assert_eq!(check(), Ok(None), "{old}");
    }
    let list = json!({ "version": "0.2.0", "platforms": {} });
    let list = Answer::Whole(list.to_string().into());
    sim.server.answer(LIST, list);
    assert_eq!(check(), Err(Problem::NoFile));
    let page = Answer::Whole(b"{}".to_vec());
    sim.server.answer(LIST, page);
    assert_eq!(check(), Err(Problem::NoRelease));
}

#[test]
fn never_connects_without_encryption() {
    let sim = Sim::new();
    sim.release("0.2.0");
    let result = block_on(check(sim.app.updater_builder(), true)).map(|_| ());
    assert_eq!(result, Err(Problem::NoConnection));
}

#[test]
fn only_some_copies_replace_themselves() {
    for (bundle, is_appimage, expected) in [
        (Some(BundleType::AppImage), true, true),
        (Some(BundleType::AppImage), false, false),
        (Some(BundleType::Nsis), false, true),
        (Some(BundleType::App), false, true),
        // The variable may come from the terminal of another AppImage.
        (Some(BundleType::Deb), true, false),
        (None, true, false),
    ] {
        assert_eq!(replaces_itself(bundle, is_appimage), expected);
    }
}

#[test]
fn looks_at_the_start_and_then_once_a_day() {
    let start = SystemTime::now();
    assert!(is_due(None, start));
    for (hours, expected) in [(0, false), (23, false), (24, true), (300, true)] {
        let now = start + Duration::from_secs(hours * 60 * 60);
        assert_eq!(is_due(Some(start), now), expected, "{hours}");
    }
    let before = start - Duration::from_secs(60);
    assert!(is_due(Some(start), before), "the clock was set back");
}

#[test]
fn the_app_only_trusts_signed_versions_from_our_releases() {
    let config = include_str!("../tauri.conf.json");
    let config: serde_json::Value = serde_json::from_str(config).unwrap();
    let updater = &config["plugins"]["updater"];
    let latest = concat!(
        env!("CARGO_PKG_REPOSITORY"),
        "/releases/latest/download/latest.json"
    );
    assert_eq!(updater["endpoints"], json!([latest]));
    assert_eq!(updater["requireSignedVersion"], true);
    let names: Vec<_> = updater.as_object().unwrap().keys().collect();
    assert!(names.iter().all(|name| !name.contains("dangerous")));
}
