//! What the models of OpenCode can read apart from text. Its protocol does not tell, but
//! its server does.
//!
//! The server knows the models only a moment after it has started, so a single call like
//! in `opencode::api` would get an empty list.

use std::{
    collections::HashMap,
    fmt::Write,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;

use super::opencode::PROGRAM;

/// How long to wait for the server and for the model.
const PATIENCE: Duration = Duration::from_secs(12);
const PAUSE: Duration = Duration::from_millis(250);

type Inputs = HashMap<String, Vec<String>>;

/// What was found out since the start of the app, for every folder.
static KNOWN: Mutex<Option<HashMap<PathBuf, Inputs>>> = Mutex::new(None);

/// For example `text`, `image` and `pdf`. Nothing if OpenCode does not tell. May take
/// some seconds.
pub fn of(folder: &Path, model: &str) -> Option<Vec<String>> {
    let known =
        |all: &Option<HashMap<PathBuf, Inputs>>| all.as_ref()?.get(folder)?.get(model).cloned();
    // Whoever asks at the same time gets the same answer.
    let mut all = KNOWN.lock().unwrap();
    if let Some(inputs) = known(&all) {
        return Some(inputs);
    }
    let found = ask(folder, model)?;
    let all = all.get_or_insert_default();
    all.insert(folder.to_owned(), found);
    all[folder].get(model).cloned()
}

/// A server that ends together with this.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ask(folder: &Path, model: &str) -> Option<Inputs> {
    let end = Instant::now() + PATIENCE;
    let mut random = [0; 24];
    getrandom::fill(&mut random).ok()?;
    let password = random.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    });
    let mut command = PROGRAM.command(folder)?;
    command
        .args(["serve", "--hostname", "127.0.0.1", "--port", "0"])
        // Nobody else on this computer can use it.
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut server = Server(command.spawn().ok()?);
    let output = server.0.stdout.take()?;
    let (sender, address) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(address) = address_in(&line) {
                let _ = sender.send(address);
            }
        }
    });
    let address = address.recv_timeout(PATIENCE).ok()?;
    let login = STANDARD.encode(format!("opencode:{password}"));
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(3)))
            .proxy(None)
            .build(),
    );
    let mut found = None;
    while Instant::now() < end {
        let answer = agent
            .get(format!("{address}/api/model"))
            .header("Authorization", format!("Basic {login}"))
            .call();
        if let Ok(mut answer) = answer
            && let Ok(text) = answer.body_mut().read_to_string()
            && let Ok(json) = serde_json::from_str(&text)
        {
            let inputs = read(&json);
            let is_there = inputs.contains_key(model);
            found = Some(inputs);
            if is_there {
                break;
            }
        }
        thread::sleep(PAUSE);
    }
    found
}

/// Only of this computer.
fn address_in(line: &str) -> Option<String> {
    let start = line.find("http://127.0.0.1:")?;
    line[start..].split_whitespace().next().map(str::to_owned)
}

fn read(answer: &Value) -> Inputs {
    let models = answer["data"].as_array().into_iter().flatten();
    let inputs = models.filter_map(|model| {
        let id = format!(
            "{}/{}",
            model["providerID"].as_str()?,
            model["id"].as_str()?
        );
        let inputs = model["capabilities"]["input"].as_array()?.iter();
        let inputs = inputs.filter_map(|input| input.as_str().map(str::to_owned));
        Some((id, inputs.collect()))
    });
    inputs.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_what_every_model_takes() {
        let answer = json!({ "data": [
            { "providerID": "x", "id": "a/b", "capabilities": { "input": ["text", "pdf"] } },
            { "providerID": "x", "id": "c" },
        ] });
        let inputs = read(&answer);
        assert_eq!(inputs["x/a/b"], ["text", "pdf"]);
        assert_eq!(inputs.len(), 1, "nobody knows about the other one");
    }

    #[test]
    fn only_talks_to_this_computer() {
        let line = "server listening on http://127.0.0.1:4599";
        assert_eq!(address_in(line).as_deref(), Some("http://127.0.0.1:4599"));
        assert_eq!(address_in("see http://example.com:80"), None);
    }

    #[test]
    #[ignore = "needs OpenCode"]
    fn real_opencode_tells() {
        let home = std::env::home_dir().unwrap();
        let inputs = of(&home, "opencode/big-pickle").unwrap();
        assert!(inputs.iter().any(|input| input == "text"));
    }
}
