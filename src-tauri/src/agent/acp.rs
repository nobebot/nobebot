//! The transport of the [Agent Client Protocol]: JSON-RPC messages, one per
//! line, over the standard input and output of the agent.
//!
//! [Agent Client Protocol]: https://agentclientprotocol.com

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Value, json};

/// How long an agent may take to exit after we hang up.
const GRACE: Duration = Duration::from_secs(3);

/// A message from the agent.
#[derive(Debug)]
pub enum Message {
    /// Has to be answered with `Agent::respond` or `Agent::refuse`.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: u64,
        result: Result<Value, RpcError>,
    },
}

#[derive(Debug, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    /// What a turn has used that has failed, in the same form as in the result of a turn.
    /// Only from the engines that do not speak the protocol themselves, see `answer`.
    #[serde(skip)]
    pub used: Value,
}

pub fn problem(code: i64, message: impl Into<String>) -> RpcError {
    RpcError {
        code,
        message: message.into(),
        used: Value::Null,
    }
}

/// The answer to a prompt, with what the turn has used, also if it has failed.
pub fn answer(result: Result<&str, RpcError>, mut used: Value) -> Result<Value, RpcError> {
    match result {
        Ok(reason) => {
            used["stopReason"] = reason.into();
            Ok(used)
        }
        Err(error) => Err(RpcError { used, ..error }),
    }
}

/// The user has to sign in first.
pub const AUTH_REQUIRED: i64 = -32000;
pub const NOT_FOUND: i64 = -32601;
pub const BAD_VALUE: i64 = -32602;
pub const FAILED: i64 = -32603;

impl Message {
    fn parse(line: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Raw {
            id: Option<Value>,
            method: Option<String>,
            #[serde(default)]
            params: Value,
            #[serde(default)]
            result: Value,
            error: Option<RpcError>,
        }
        let raw: Raw = serde_json::from_str(line).ok()?;
        Some(match (raw.id, raw.method) {
            (Some(id), Some(method)) => Self::Request {
                id,
                method,
                params: raw.params,
            },
            (None, Some(method)) => Self::Notification {
                method,
                params: raw.params,
            },
            (Some(id), None) => Self::Response {
                id: id.as_u64()?,
                result: raw.error.map_or(Ok(raw.result), Err),
            },
            (None, None) => return None,
        })
    }
}

/// A running agent. Dropping it hangs up, and the agent exits.
#[derive(Debug)]
pub struct Agent {
    outbox: Sender<Value>,
    last_id: u64,
    process: Option<Child>,
}

impl Agent {
    /// Starts the agent. `receive` gets its messages, and `None` when it exits.
    pub fn spawn(
        mut command: Command,
        mut receive: impl FnMut(Option<Message>) + Send + 'static,
    ) -> io::Result<Self> {
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdin = process.stdin.take().expect("stdin is piped");
        let stdout = process.stdout.take().expect("stdout is piped");
        thread::spawn(move || {
            read(stdout, |message| receive(Some(message)));
            receive(None);
        });
        let (outbox, messages) = mpsc::channel();
        // Writing blocks while the agent is busy, so it gets its own thread.
        thread::spawn(move || write(stdin, messages));
        Ok(Self {
            outbox,
            last_id: 0,
            process: Some(process),
        })
    }

    /// An agent that is not a process of its own. What we tell it arrives in the
    /// receiver, until we hang up.
    pub fn without_process() -> (Self, mpsc::Receiver<Value>) {
        let (outbox, messages) = mpsc::channel();
        let agent = Self {
            outbox,
            last_id: 0,
            process: None,
        };
        (agent, messages)
    }

    /// Returns the ID that the response will have.
    pub fn request(&mut self, method: &str, params: Value) -> u64 {
        self.last_id += 1;
        self.send(json!({ "id": self.last_id, "method": method, "params": params }));
        self.last_id
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "method": method, "params": params }));
    }

    pub fn respond(&self, id: &Value, result: Value) {
        self.send(json!({ "id": id, "result": result }));
    }

    /// Answers a request that we do not support.
    pub fn refuse(&self, id: &Value) {
        let error = json!({ "code": -32601, "message": "Method not found" });
        self.send(json!({ "id": id, "error": error }));
    }

    /// Ends the agent at once, without waiting for it to finish anything.
    pub fn kill(mut self) {
        if let Some(mut process) = self.process.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
    }

    fn send(&self, mut message: Value) {
        message["jsonrpc"] = "2.0".into();
        // Fails when the agent is gone, and `receive` reports that.
        let _ = self.outbox.send(message);
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let Some(mut process) = self.process.take() else {
            return;
        };
        // `outbox` is dropped after this, which closes the agent's stdin.
        thread::spawn(move || {
            let deadline = Instant::now() + GRACE;
            while Instant::now() < deadline {
                if !matches!(process.try_wait(), Ok(None)) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = process.kill();
            let _ = process.wait();
        });
    }
}

/// Our own error code for a session that Claude Code or Codex does not know any more. The
/// others say so when the session is opened, but these only do in the first turn.
pub const FORGOTTEN: i64 = -32099;
/// Our own error code for an account that may not ask anything more for now. Nobody tries
/// that again before the user wants it.
pub const LIMIT: i64 = -32098;

/// The prompt that shortens the memory of a session to a summary. All engines
/// understand it. Nothing that the user writes gets there as it is.
pub const COMPACT: &str = "/compact";

/// An agent that only answers a few questions, one after the other.
pub struct Interview {
    agent: Agent,
    messages: Receiver<Option<Message>>,
    end: Instant,
}

impl Interview {
    /// Nobody waits longer than `time` for all answers together.
    pub fn start(command: Command, time: Duration) -> io::Result<Self> {
        let (sender, messages) = mpsc::channel();
        let agent = Agent::spawn(command, move |message| {
            let _ = sender.send(message);
        })?;
        Ok(Self {
            agent,
            messages,
            end: Instant::now() + time,
        })
    }

    /// `None` if there is no answer, or only an error.
    pub fn ask(&mut self, method: &str, params: Value) -> Option<Value> {
        let asked = self.agent.request(method, params);
        loop {
            let left = self.end.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left).ok()?? {
                Message::Response { id, result } if id == asked => return result.ok(),
                Message::Request { id, .. } => self.agent.refuse(&id),
                _ => {}
            }
        }
    }
}

fn read(stdout: impl Read, mut receive: impl FnMut(Message)) {
    let mut stdout = BufReader::new(stdout);
    let mut line = Vec::new();
    while matches!(stdout.read_until(b'\n', &mut line), Ok(length) if length > 0) {
        if let Some(message) = Message::parse(&String::from_utf8_lossy(&line)) {
            receive(message);
        }
        line.clear();
    }
}

fn write(mut stdin: impl Write, messages: mpsc::Receiver<Value>) {
    for message in messages {
        if writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_all_kinds_of_messages_and_skips_noise() {
        let lines = concat!(
            "starting up\n",
            r#"{"jsonrpc":"2.0","id":0,"method":"ask","params":{"a":1}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"tell","params":{}}"#,
            "\n\n",
            r#"{"jsonrpc":"2.0","id":3,"result":{"ok":true}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32000,"message":"no","data":{}}}"#,
        );
        let mut messages = Vec::new();
        read(lines.as_bytes(), |message| messages.push(message));
        assert!(matches!(
            messages.as_slice(),
            [
                Message::Request { .. },
                Message::Notification { .. },
                Message::Response { id: 3, result: Ok(_) },
                Message::Response { id: 4, result: Err(error) },
            ] if error.code == -32000
        ));
    }

    #[test]
    fn talks_to_a_process_and_notices_its_end() {
        // Node.js is needed to build the app, so it is there for tests as well.
        let mut command = Command::new("node");
        command.args([
            "-e",
            r#"require("readline").createInterface({ input: process.stdin }).on("line", (line) => {
                const { id, params } = JSON.parse(line);
                console.log(JSON.stringify({ jsonrpc: "2.0", id, result: params }));
            })"#,
        ]);
        let (sender, messages) = mpsc::channel();
        let mut agent = Agent::spawn(command, move |message| {
            let _ = sender.send(message);
        })
        .unwrap();
        let id = agent.request("echo", json!("zażółć"));
        let timeout = Duration::from_secs(20);
        match messages.recv_timeout(timeout).unwrap() {
            Some(Message::Response {
                id: answered,
                result,
            }) => {
                assert_eq!((answered, result.unwrap()), (id, json!("zażółć")));
            }
            other => panic!("unexpected {other:?}"),
        }
        drop(agent);
        assert!(messages.recv_timeout(timeout).unwrap().is_none());
    }
}
