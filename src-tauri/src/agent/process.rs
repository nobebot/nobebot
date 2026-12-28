//! One run of an engine that works for a single turn and then exits, such as Claude Code
//! or Codex.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

/// How long it may take to exit when it has nothing to do any more.
const GRACE: Duration = Duration::from_secs(3);
/// And when we have interrupted it. Normally, this takes no time.
const HURRY: Duration = Duration::from_secs(1);
/// How much of its complaints we remember.
const MAX_ERRORS: usize = 2000;

/// All that are running now. The end of the app does not end them on its own.
static RUNNING: Mutex<Vec<Arc<Inner>>> = Mutex::new(Vec::new());

/// How to end a turn before it is done. If we just killed the engine, its commands would
/// go on.
pub enum Interrupt {
    /// It listens for a message.
    Message(Value),
    /// It listens for Ctrl+C. Windows has nothing like that for a program without a
    /// window, so it is killed there.
    Signal,
}

struct Inner {
    child: Mutex<Child>,
    /// Without it, Claude Code exits after the current turn.
    stdin: Mutex<Option<ChildStdin>>,
    interrupt: Interrupt,
}

/// Ends when it is dropped, together with the commands that it runs.
pub struct Process {
    inner: Arc<Inner>,
    errors: Arc<Mutex<String>>,
}

impl Process {
    /// `receive` gets every line, and `None` at the end.
    pub fn start(
        mut command: Command,
        interrupt: Interrupt,
        mut receive: impl FnMut(Option<Value>) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let errors = Arc::<Mutex<String>>::default();
        let inner = Arc::new(Inner {
            stdin: Mutex::new(child.stdin.take()),
            child: Mutex::new(child),
            interrupt,
        });
        RUNNING.lock().unwrap().push(inner.clone());

        let complaints = errors.clone();
        let listener = thread::spawn(move || remember(stderr, &complaints));
        thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            let mut line = Vec::new();
            while matches!(stdout.read_until(b'\n', &mut line), Ok(length) if length > 0) {
                if let Ok(message) = serde_json::from_slice(&line) {
                    receive(Some(message));
                }
                line.clear();
            }
            let _ = listener.join();
            receive(None);
        });
        Ok(Self { inner, errors })
    }

    pub fn send(&self, message: &Value) {
        self.inner.send(message);
    }

    /// Everything that it gets to know. It begins when it has read all of it.
    pub fn tell(&self, text: String) {
        let stdin = self.inner.stdin.lock().unwrap().take();
        // It may not read before it has done something else.
        thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                // Fails when it is gone, and `receive` reports that.
                let _ = stdin.write_all(text.as_bytes());
            }
        });
    }

    /// Ends the turn and the commands that run in it.
    pub fn interrupt(&self) {
        self.inner.interrupt();
    }

    /// Lets it write down the conversation, and waits until it is gone.
    pub fn finish(self) {
        self.inner.end(GRACE);
    }

    /// What it has complained about.
    pub fn errors(&self) -> String {
        self.errors.lock().unwrap().trim().to_owned()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.inner.stop();
        let is_it = |other: &Arc<Inner>| Arc::ptr_eq(other, &self.inner);
        RUNNING.lock().unwrap().retain(|other| !is_it(other));
    }
}

impl Inner {
    fn send(&self, message: &Value) {
        if let Some(stdin) = &mut *self.stdin.lock().unwrap() {
            // Fails when it is gone, and `receive` reports that.
            let _ = writeln!(stdin, "{message}").and_then(|()| stdin.flush());
        }
    }

    fn interrupt(&self) {
        match &self.interrupt {
            Interrupt::Message(message) => self.send(message),
            Interrupt::Signal => signal(&mut self.child.lock().unwrap()),
        }
    }

    fn is_gone(&self) -> bool {
        !matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    fn stop(&self) {
        if !self.is_gone() {
            self.interrupt();
            self.end(HURRY);
        }
    }

    fn end(&self, time: Duration) {
        self.stdin.lock().unwrap().take();
        let end = Instant::now() + time;
        while !self.is_gone() {
            if Instant::now() > end {
                let mut child = self.child.lock().unwrap();
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(unix)]
fn signal(child: &mut Child) {
    // Once somebody has asked for its end, the number may belong to another program.
    if let (Ok(None), Ok(id)) = (child.try_wait(), i32::try_from(child.id())) {
        // SAFETY: This only sends a signal, to a child that nobody has waited for yet.
        unsafe { libc::kill(id, libc::SIGINT) };
    }
}

#[cfg(not(unix))]
fn signal(child: &mut Child) {
    let _ = child.kill();
}

/// Before the app exits.
pub fn stop_all() {
    let running = std::mem::take(&mut *RUNNING.lock().unwrap());
    let ends = running
        .into_iter()
        .map(|inner| thread::spawn(move || inner.stop()));
    for end in ends.collect::<Vec<_>>() {
        let _ = end.join();
    }
}

fn remember(mut stderr: impl Read, errors: &Mutex<String>) {
    let mut part = [0; 1024];
    while let Ok(length @ 1..) = stderr.read(&mut part) {
        let mut errors = errors.lock().unwrap();
        if errors.len() < MAX_ERRORS {
            errors.push_str(&String::from_utf8_lossy(&part[..length]));
        }
    }
}
