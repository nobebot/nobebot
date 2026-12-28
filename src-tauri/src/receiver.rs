//! Receives events from coding agent plugins over HTTP, on this machine only.
//!
//! The app listens on a random port and writes the port and a random token to
//! a file that only the current user can read. See docs/events.md.

use std::{
    fs, io,
    io::Write as _,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
};

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Serialize;

use crate::event::Event;

const ENDPOINT_FILE: &str = "endpoint.json";
/// Increased when plugins have to change to keep working.
const PROTOCOL: u32 = 1;
const MAX_BODY: usize = 16 * 1024;

/// Tells plugins where to send events and how to prove that they may.
#[derive(Clone, Serialize)]
struct Endpoint {
    protocol: u32,
    port: u16,
    token: String,
}

/// Removes the endpoint file when dropped.
pub struct Receiver {
    file: PathBuf,
    endpoint: Endpoint,
}

impl Receiver {
    /// Starts listening and announces the endpoint in `dir`.
    pub fn start(
        dir: &Path,
        on_event: impl Fn(Event) + Clone + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let endpoint = Endpoint {
            protocol: PROTOCOL,
            port: listener.local_addr()?.port(),
            token: random_token()?,
        };

        let app = router(&endpoint, on_event);
        tauri::async_runtime::spawn(async move {
            let result = match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => axum::serve(listener, app).await,
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                eprintln!("the event receiver stopped: {error}");
            }
        });

        let file = dir.join(ENDPOINT_FILE);
        write_private(&file, &serde_json::to_vec_pretty(&endpoint)?)?;
        Ok(Self { file, endpoint })
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        // Another instance may have replaced the file with its own.
        let ours = fs::read_to_string(&self.file)
            .is_ok_and(|content| content.contains(&self.endpoint.token));
        if ours {
            let _ = fs::remove_file(&self.file);
        }
    }
}

fn router(endpoint: &Endpoint, on_event: impl Fn(Event) + Clone + Send + Sync + 'static) -> Router {
    let receive = move |body: Bytes| async move {
        match serde_json::from_slice(&body) {
            Ok(event) => {
                on_event(event);
                StatusCode::NO_CONTENT.into_response()
            }
            Err(error) => (StatusCode::BAD_REQUEST, error.to_string()).into_response(),
        }
    };
    Router::new()
        .route("/v1/events", post(receive))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(endpoint.clone(), authorize))
}

/// Runs before anything else, so strangers cannot even reach the parser.
async fn authorize(State(endpoint): State<Endpoint>, request: Request, next: Next) -> Response {
    match check(&endpoint, request.headers()) {
        Ok(()) => next.run(request).await,
        Err(status) => status.into_response(),
    }
}

fn check(endpoint: &Endpoint, headers: &HeaderMap) -> Result<(), StatusCode> {
    // Browsers send Origin with every cross-site POST. Plugins never do.
    if headers.contains_key(header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    // Stops websites that point their own domain at 127.0.0.1.
    let host = format!("127.0.0.1:{}", endpoint.port);
    if headers
        .get(header::HOST)
        .is_none_or(|value| value != &*host)
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "));
    match token {
        Some(token) if same_secret(token, endpoint.token.as_bytes()) => Ok(()),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

/// Takes the same time no matter where the first difference is.
fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
}

fn random_token() -> io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Replaces `path` in one step with a file that only the user can read. On
/// Windows, the user's profile folder already keeps other users out.
fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("tmp");
    // May be left over from a crash. `create_new` needs it gone.
    let _ = fs::remove_file(&temporary);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&temporary)?.write_all(content)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use std::{
        io::Read as _,
        net::TcpStream,
        sync::mpsc::{self, TryRecvError},
    };

    use super::*;

    const EVENT: &str = r#"{"source":"test","session":"s","event":"turn.started"}"#;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let dir = format!("nobebot-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(dir))
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Sends a raw request and returns the response status.
    fn send(port: u16, request: &str) -> u16 {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response.split(' ').nth(1).unwrap().parse().unwrap()
    }

    fn request(host: &str, headers: &str, body: &str) -> String {
        format!(
            "POST /v1/events HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\
             Content-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn accepts_only_valid_events_with_the_token() {
        let dir = TestDir::new("receiver");
        let (sender, events) = mpsc::channel();
        let receiver = Receiver::start(&dir.0, move |event| sender.send(event).unwrap()).unwrap();

        // Use the file, as a plugin would.
        let file = fs::read(dir.0.join(ENDPOINT_FILE)).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(file["protocol"], PROTOCOL);
        let port = u16::try_from(file["port"].as_u64().unwrap()).unwrap();
        let auth = format!(
            "Authorization: Bearer {}\r\n",
            file["token"].as_str().unwrap()
        );
        let host = format!("127.0.0.1:{port}");

        let origin = format!("{auth}Origin: https://example.com\r\n");
        let wrong = format!("Authorization: Bearer {}\r\n", "0".repeat(64));
        let large = " ".repeat(MAX_BODY + 1);
        for (expected, request) in [
            (401, request(&host, "", EVENT)),
            (401, request(&host, &wrong, EVENT)),
            (403, request(&host, &origin, EVENT)),
            (403, request("evil.example", &auth, EVENT)),
            (400, request(&host, &auth, "{}")),
            (413, request(&host, &auth, &large)),
        ] {
            assert_eq!(send(port, &request), expected, "{:.200}", request);
        }
        assert_eq!(events.try_recv(), Err(TryRecvError::Empty));

        assert_eq!(send(port, &request(&host, &auth, EVENT)), 204);
        assert_eq!(events.try_recv(), Ok(serde_json::from_str(EVENT).unwrap()));

        drop(receiver);
        assert!(!dir.0.join(ENDPOINT_FILE).exists());
    }

    #[test]
    fn keeps_the_endpoint_file_of_another_instance() {
        let dir = TestDir::new("instances");
        let first = Receiver::start(&dir.0, |_| {}).unwrap();
        let _second = Receiver::start(&dir.0, |_| {}).unwrap();
        drop(first);
        assert!(dir.0.join(ENDPOINT_FILE).exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_the_endpoint_file() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = TestDir::new("permissions");
        let _receiver = Receiver::start(&dir.0, |_| {}).unwrap();
        let mode = fs::metadata(dir.0.join(ENDPOINT_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
