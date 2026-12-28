use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    sync::Mutex,
    thread,
};

use super::*;
use crate::panel::folder::tests::TempDir;

/// Answers every request in the same way.
fn serve(status: &'static str, content: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
            let length = content.len();
            let head = format!(
                "HTTP/1.1 {status}\r\nLocation: /elsewhere\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            // The client may have heard enough.
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&content);
        }
    });
    format!("http://{address}/")
}

fn sha512(content: &[u8]) -> String {
    let mut hash = Hash::for_length(128);
    hash.update(content);
    hash.finish()
}

fn fetch(url: String, hash: String, size: usize, is_cancelled: bool) -> Result<Vec<u8>, Problem> {
    let temp = TempDir::new();
    let to = temp.0.join("file");
    let seen = Mutex::new(Vec::new());
    let job = Job {
        engine: Engine::OpenCode,
        folder: &temp.0,
        cancelled: &AtomicBool::new(is_cancelled),
        report: &|progress| seen.lock().unwrap().push(progress),
    };
    let size = size as u64;
    job.fetch(&agent(false), &File { url, hash, size }, &to)?;
    let last = Progress::Download { done: size, size };
    assert_eq!(seen.lock().unwrap().last(), Some(&last));
    Ok(fs::read(to).unwrap())
}

#[test]
fn downloads_only_the_file_that_was_tested() {
    let content = b"a program".repeat(50_000);
    let size = content.len();
    let hash = sha512(&content);
    let good = serve("200 OK", content.clone());
    let fetch_good = |hash, size, cancel| fetch(good.clone(), hash, size, cancel);

    assert_eq!(fetch_good(hash.clone(), size, false), Ok(content.clone()));
    let mut short = Hash::for_length(64);
    short.update(&content);
    assert_eq!(fetch_good(short.finish(), size, false), Ok(content.clone()));

    let wrong = Err(Problem::WrongFile);
    assert_eq!(fetch_good(sha512(b"another"), size, false), wrong);
    // It does not read more than it has to.
    assert_eq!(fetch_good(hash.clone(), size - 1, false), wrong);
    assert_eq!(
        fetch_good(hash.clone(), size, true),
        Err(Problem::Cancelled)
    );

    let half = serve("200 OK", content[..size / 2].to_vec());
    assert_eq!(fetch(half, hash.clone(), size, false), wrong);

    let nothing = Err(Problem::NoConnection);
    for status in ["404 Not Found", "302 Found", "500 Error"] {
        let url = serve(status, content.clone());
        assert_eq!(fetch(url, hash.clone(), size, false), nothing, "{status}");
    }
    let nobody = "http://127.0.0.1:1/".to_owned();
    assert_eq!(fetch(nobody, hash, size, false), nothing);
}

#[test]
fn does_not_download_without_encryption() {
    let url = serve("200 OK", b"hello".to_vec());
    assert!(agent(true).get(&url).call().is_err());
    assert!(agent(false).get(&url).call().is_ok());
}

#[test]
fn asks_npm_for_its_checksum() {
    let answer = br#"{"name":"x","dist":{"integrity":"sha512-abc"}}"#;
    let ask = |content: &[u8]| {
        let registry = serve("200 OK", content.to_vec());
        integrity(&agent(false), &registry, "@a/b", "1.2.3")
    };
    assert_eq!(ask(answer).as_deref(), Ok("sha512-abc"));
    // Not the same as anything in the list.
    assert_eq!(ask(b"<html>").as_deref(), Ok(""));
}

#[test]
fn takes_npm_packages_only_from_the_official_registry() {
    let arguments = npm_arguments(Path::new("/a b"), "@opencode/cli", "2.6.7");
    let arguments: Vec<_> = arguments
        .iter()
        .map(|part| part.to_str().unwrap())
        .collect();
    assert_eq!(arguments[..4], ["install", "--global", "--prefix", "/a b"]);
    assert!(arguments.contains(&"--registry=https://registry.npmjs.org/"));
    assert!(arguments.contains(&"--@opencode:registry=https://registry.npmjs.org/"));
    assert_eq!(arguments.last(), Some(&"@opencode/cli@2.6.7"));
}

#[test]
fn unpacks_only_the_program() {
    let temp = TempDir::new();
    let archive = temp.0.join("archive.tgz");
    let file = Output::create(&archive).unwrap();
    let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for (name, content) in [("package/README", "no"), ("package/bin/x", "yes")] {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        builder
            .append_data(&mut header, name, content.as_bytes())
            .unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();

    let new = temp.0.join("new");
    unpack(&archive, "package/bin/x", &new).unwrap();
    assert_eq!(fs::read(&new).unwrap(), b"yes");
    assert!(unpack(&archive, "package/bin/y", &temp.0.join("other")).is_err());
    assert!(!temp.0.join("other").exists());

    // It takes the place of the old one, also when there was none.
    let target = temp.0.join("program");
    replace(&new, &target).unwrap();
    fs::write(&new, "newer").unwrap();
    replace(&new, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"newer");
    assert!(!new.exists() && !old_name(&target).exists());
}

/// Downloads hundreds of megabytes and installs them, so give it another home:
/// `HOME=$(mktemp -d) cargo test real_install -- --ignored`
#[test]
#[ignore = "needs the network and an empty home folder"]
fn real_install() {
    // For Codex, there is no list.
    for engine in [Engine::OpenCode, Engine::Antigravity, Engine::Claude] {
        let target = engine.program().official().unwrap();
        assert!(!target.exists(), "{} is there already", target.display());
        let temp = TempDir::new();
        let job = Job {
            engine,
            folder: &temp.0.join("install"),
            cancelled: &AtomicBool::new(false),
            report: &|_| {},
        };
        let start = std::time::Instant::now();
        job.download().unwrap();
        assert!(!job.folder.exists());
        let mut command = Command::new(&target);
        command.arg("--version");
        let (_, text) = program::output(command, SILENCE).unwrap();
        let version = Tested::of(engine).version();
        let text = String::from_utf8_lossy(&text).into_owned();
        assert!(text.contains(&version.to_string()), "{text}");
        assert_eq!(
            super::super::found::origin(engine, &target),
            super::super::found::Origin::Official
        );
        println!("{}: {text} after {:?}", target.display(), start.elapsed());
    }
}

/// Needs older programs from npm at the beginning of the search path, in a folder
/// that may change:
/// `npm install --global --prefix /somewhere @anthropic-ai/claude-code@2.1.352`
#[test]
#[ignore = "needs the network and a program to replace"]
fn real_update_with_npm() {
    use super::super::found::{Standing, look_at_all};

    let old = look_at_all().into_iter();
    let old: Vec<_> = old
        .filter_map(|(engine, look)| Some((engine, look.npm?)))
        .collect();
    assert!(!old.is_empty(), "there is nothing to update with npm");
    for (engine, npm) in &old {
        let job = Job {
            engine: *engine,
            folder: Path::new("not used"),
            cancelled: &AtomicBool::new(false),
            report: &|_| {},
        };
        job.update_with_npm(npm).unwrap();
        println!("updated {engine:?} in {}", npm.prefix.display());
    }
    for (engine, look) in look_at_all() {
        if old.iter().any(|(updated, _)| *updated == engine) {
            let standing = look.installed.map(|installed| installed.standing);
            assert_eq!(standing, Some(Standing::Tested));
        }
    }
}
