//! The debug channel's HTTP transport, hand-written: bevy_remote's own `RemoteHttpPlugin`
//! (0.20.1, `src/http.rs`) has no request hook, so it cannot check headers, and it reads the
//! whole body without a limit. This one is a `std::net::TcpListener` on its own thread, bound
//! to [`ADDRESS`] only, that forwards each accepted request to bevy_remote's mailbox
//! (`BrpSender`): the method table, the allowlist and the handlers stay bevy_remote's.
//!
//! Every request must pass, in this order (ADR 0027), or gets an HTTP error and never reaches
//! the game:
//!
//! 1. `POST` (405 otherwise);
//! 2. no `Origin` header (403): browsers send one on cross-origin requests, curl does not;
//! 3. `Host` exactly `127.0.0.1:<port>` or `localhost:<port>` (403): blocks DNS rebinding;
//! 4. `Authorization: Bearer <token>` (401), the per-session token from the token file;
//! 5. `Content-Type: application/json` (415): a page cannot send it cross-origin without a
//!    CORS preflight, which this server never answers;
//! 6. a `Content-Length` (411) of at most `RemoteSettings::max_body_bytes` (413), no
//!    `Transfer-Encoding` (400).
//!
//! One request per connection (`Connection: close`), handled one at a time, with socket
//! timeouts. No batches, no `+watch` streams. The token is written to
//! `RemoteSettings::token_file` at startup and never logged.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::{Sender, TryRecvError, TrySendError};
use bevy::prelude::*;
use bevy_remote::{
    BrpError, BrpMessage, BrpRequest, BrpResponse, BrpResult, BrpSender, RemoteMethods, error_codes,
};
use serde_json::Value;

use super::RemoteSettings;

/// Loopback only, never configurable (INV-20).
pub const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
/// Longest request line plus headers. Not a tunable: an HTTP framing bound.
pub const MAX_HEAD_BYTES: usize = 8 * 1024;

pub fn plugin(app: &mut App) {
    // `Startup`: after bevy_remote's `PreStartup` mailbox, after every method is added.
    app.add_systems(Startup, start);
}

/// Stops the listener thread when dropped (with the app).
#[derive(Resource)]
pub struct HttpServer {
    stop: Arc<AtomicBool>,
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the listener checks requests against.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub port: u16,
    pub token: String,
    pub max_body_bytes: usize,
    /// How long a request waits for the game's answer (a frame, normally).
    pub request_timeout: Duration,
    /// Socket read and write timeout, so a stalled client cannot hold the listener.
    pub socket_timeout: Duration,
}

fn start(
    mut commands: Commands<'_, '_>,
    settings: Res<'_, RemoteSettings>,
    sender: Res<'_, BrpSender>,
    methods: Res<'_, RemoteMethods>,
) {
    let token = match new_token() {
        Ok(token) => token,
        Err(error) => {
            warn!("debug remote: no token ({error}); the channel is off");
            return;
        }
    };
    if let Err(error) = write_token(&settings.token_file, &token) {
        warn!(
            "debug remote: cannot write {} ({error}); the channel is off",
            settings.token_file.display()
        );
        return;
    }
    let listener = match TcpListener::bind((ADDRESS, settings.port)) {
        Ok(listener) => listener,
        Err(error) => {
            warn!(
                "debug remote: cannot listen on {ADDRESS}:{} ({error}); the channel is off",
                settings.port
            );
            return;
        }
    };
    let config = ServerConfig {
        port: settings.port,
        token,
        max_body_bytes: settings.max_body_bytes,
        request_timeout: Duration::from_millis(settings.request_timeout_ms),
        socket_timeout: Duration::from_millis(settings.socket_timeout_ms),
    };
    let stop = Arc::new(AtomicBool::new(false));
    if let Err(error) = spawn_server(listener, config, Sender::clone(&sender), stop.clone()) {
        warn!("debug remote: cannot start the listener thread ({error})");
        return;
    }
    commands.insert_resource(HttpServer { stop });
    let mut names = methods.methods();
    names.sort();
    info!(
        "debug remote listening on http://{ADDRESS}:{} (dev only, JSON-RPC 2.0 POST, bearer token in {}); methods: {}",
        settings.port,
        settings.token_file.display(),
        names.join(", ")
    );
}

/// 32 bytes from the OS CSPRNG (lightyear's netcode key generator, `OsRng`), as hex.
pub fn new_token() -> Result<String, String> {
    let bytes = lightyear::netcode::try_generate_key().map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes the token, replacing the previous session's. Owner-only on Unix; on Windows the
/// file inherits the folder's permissions (the user's checkout).
pub fn write_token(path: &Path, token: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(token.as_bytes())
}

/// Serves `listener` on a new thread until `stop` is raised.
pub fn spawn_server(
    listener: TcpListener,
    config: ServerConfig,
    mailbox: Sender<BrpMessage>,
    stop: Arc<AtomicBool>,
) -> io::Result<JoinHandle<()>> {
    // Non-blocking accept, so the thread notices `stop`.
    listener.set_nonblocking(true)?;
    std::thread::Builder::new()
        .name("debug-remote-http".to_owned())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Err(error) = serve(stream, &config, &mailbox) {
                            debug!("debug remote: connection error: {error}");
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => {
                        warn!("debug remote: accept failed: {error}");
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        })
}

/// Why a request is refused before reaching the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    BadRequest(&'static str),
    MethodNotAllowed,
    OriginPresent,
    BadHost,
    Unauthorized,
    UnsupportedMediaType,
    LengthRequired,
    PayloadTooLarge,
    Busy,
}

impl Rejection {
    pub fn status(&self) -> (u16, &'static str) {
        match self {
            Self::BadRequest(_) => (400, "Bad Request"),
            Self::MethodNotAllowed => (405, "Method Not Allowed"),
            Self::OriginPresent | Self::BadHost => (403, "Forbidden"),
            Self::Unauthorized => (401, "Unauthorized"),
            Self::UnsupportedMediaType => (415, "Unsupported Media Type"),
            Self::LengthRequired => (411, "Length Required"),
            Self::PayloadTooLarge => (413, "Payload Too Large"),
            Self::Busy => (503, "Service Unavailable"),
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::BadRequest(why) => why,
            Self::MethodNotAllowed => "only POST",
            Self::OriginPresent => "requests from web pages are refused (Origin header)",
            Self::BadHost => "Host must be 127.0.0.1:<port> or localhost:<port>",
            Self::Unauthorized => "missing or wrong `Authorization: Bearer <token>`",
            Self::UnsupportedMediaType => "Content-Type must be application/json",
            Self::LengthRequired => "Content-Length required",
            Self::PayloadTooLarge => "body too large",
            Self::Busy => "the game's request queue is full; retry",
        }
    }
}

/// The request line and headers (names lowercased).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestHead {
    pub method: String,
    pub headers: Vec<(String, String)>,
}

impl RequestHead {
    /// Parses the bytes before the blank line.
    pub fn parse(bytes: &[u8]) -> Result<Self, Rejection> {
        let text = std::str::from_utf8(bytes).map_err(|_| Rejection::BadRequest("not UTF-8"))?;
        let mut lines = text.split("\r\n");
        let request_line = lines.next().unwrap_or_default();
        let mut parts = request_line.split(' ');
        let (Some(method), Some(_target), Some(version), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Rejection::BadRequest("malformed request line"));
        };
        if !version.starts_with("HTTP/1.") {
            return Err(Rejection::BadRequest("HTTP/1.x only"));
        }
        let mut headers = Vec::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let (name, value) = line
                .split_once(':')
                .ok_or(Rejection::BadRequest("malformed header"))?;
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
        Ok(Self {
            method: method.to_owned(),
            headers,
        })
    }

    /// The header's value; a repeated header is refused (ambiguous).
    fn header(&self, name: &str) -> Result<Option<&str>, Rejection> {
        let mut values = self.headers.iter().filter(|(n, _)| n == name);
        let first = values.next().map(|(_, v)| v.as_str());
        if values.next().is_some() {
            return Err(Rejection::BadRequest("repeated header"));
        }
        Ok(first)
    }

    /// Checks everything but the body; returns the body length to read.
    pub fn check(&self, config: &ServerConfig) -> Result<usize, Rejection> {
        if self.method != "POST" {
            return Err(Rejection::MethodNotAllowed);
        }
        if self.header("origin")?.is_some() {
            return Err(Rejection::OriginPresent);
        }
        let host = self.header("host")?.ok_or(Rejection::BadHost)?;
        let port = config.port;
        let host_ok = [format!("127.0.0.1:{port}"), format!("localhost:{port}")]
            .iter()
            .any(|allowed| host.eq_ignore_ascii_case(allowed));
        if !host_ok {
            return Err(Rejection::BadHost);
        }
        let authorized = self
            .header("authorization")?
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|token| constant_time_eq(token.as_bytes(), config.token.as_bytes()));
        if !authorized {
            return Err(Rejection::Unauthorized);
        }
        let json = self.header("content-type")?.is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
        });
        if !json {
            return Err(Rejection::UnsupportedMediaType);
        }
        if self.header("transfer-encoding")?.is_some() {
            return Err(Rejection::BadRequest("Transfer-Encoding is not supported"));
        }
        let length: usize = self
            .header("content-length")?
            .ok_or(Rejection::LengthRequired)?
            .parse()
            .map_err(|_| Rejection::BadRequest("bad Content-Length"))?;
        if length > config.max_body_bytes {
            return Err(Rejection::PayloadTooLarge);
        }
        Ok(length)
    }
}

/// Compares without stopping at the first difference (the token never leaks by timing).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Reads the head (up to the blank line), bounded by [`MAX_HEAD_BYTES`]. Returns the head
/// bytes and whatever body bytes came with them.
fn read_head(stream: &mut TcpStream) -> Result<(Vec<u8>, Vec<u8>), Rejection> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let body = buffer.split_off(end + 4);
            buffer.truncate(end);
            return Ok((buffer, body));
        }
        if buffer.len() > MAX_HEAD_BYTES {
            return Err(Rejection::BadRequest("headers too large"));
        }
        let read = stream
            .read(&mut chunk)
            .map_err(|_| Rejection::BadRequest("read failed"))?;
        if read == 0 {
            return Err(Rejection::BadRequest("connection closed"));
        }
        buffer.extend_from_slice(chunk.get(..read).unwrap_or_default());
    }
}

/// Handles one connection: checks, forwards, answers.
fn serve(
    mut stream: TcpStream,
    config: &ServerConfig,
    mailbox: &Sender<BrpMessage>,
) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(config.socket_timeout))?;
    stream.set_write_timeout(Some(config.socket_timeout))?;
    let answer = match read_request(&mut stream, config) {
        Ok(body) => dispatch(&body, mailbox, config.request_timeout),
        Err(rejection) => Err(rejection),
    };
    let (status, body) = match answer {
        Ok(body) => ((200, "OK"), body),
        Err(rejection) => {
            let error = serde_json::json!({ "error": rejection.message() });
            (rejection.status(), error.to_string())
        }
    };
    write!(
        stream,
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        status.0,
        status.1,
        body.len()
    )?;
    stream.flush()?;
    // A refused request may leave its body unread; closing a socket with unread data resets
    // the connection (on Windows at least) and the client could lose the answer. Half-close,
    // then drain what the client still sends (bounded) until it closes.
    stream.shutdown(std::net::Shutdown::Write)?;
    let limit = u64::try_from(config.max_body_bytes + MAX_HEAD_BYTES).unwrap_or(u64::MAX);
    let _ = io::copy(&mut (&stream).take(limit), &mut io::sink());
    Ok(())
}

fn read_request(stream: &mut TcpStream, config: &ServerConfig) -> Result<Vec<u8>, Rejection> {
    let (head, mut body) = read_head(stream)?;
    let length = RequestHead::parse(&head)?.check(config)?;
    if body.len() > length {
        return Err(Rejection::BadRequest("body longer than Content-Length"));
    }
    let start = body.len();
    body.resize(length, 0);
    if let Some(rest) = body.get_mut(start..) {
        stream
            .read_exact(rest)
            .map_err(|_| Rejection::BadRequest("body shorter than Content-Length"))?;
    }
    Ok(body)
}

/// Hands one JSON-RPC request to the game and waits (bounded) for its answer. JSON-RPC
/// errors are answered with HTTP 200, like bevy_remote's own transport.
pub fn dispatch(
    body: &[u8],
    mailbox: &Sender<BrpMessage>,
    timeout: Duration,
) -> Result<String, Rejection> {
    let error = |code, message: &str| BrpError {
        code,
        message: message.to_owned(),
        data: None,
    };
    let response = match serde_json::from_slice::<Value>(body) {
        Err(e) => BrpResponse::new(None, Err(error(error_codes::PARSE_ERROR, &e.to_string()))),
        Ok(Value::Array(_)) => BrpResponse::new(
            None,
            Err(error(
                error_codes::INVALID_REQUEST,
                "batches are not supported",
            )),
        ),
        Ok(value) => {
            let id = value.get("id").cloned();
            match serde_json::from_value::<BrpRequest>(value) {
                Err(e) => {
                    BrpResponse::new(id, Err(error(error_codes::INVALID_REQUEST, &e.to_string())))
                }
                Ok(request) => BrpResponse::new(
                    request.id,
                    call(request.method, request.params, mailbox, timeout)?,
                ),
            }
        }
    };
    serde_json::to_string(&response).map_err(|_| Rejection::BadRequest("unserializable answer"))
}

fn call(
    method: String,
    params: Option<Value>,
    mailbox: &Sender<BrpMessage>,
    timeout: Duration,
) -> Result<BrpResult, Rejection> {
    let (sender, receiver) = async_channel::bounded(1);
    match mailbox.try_send(BrpMessage {
        method,
        params,
        sender,
    }) {
        Ok(()) => {}
        Err(TrySendError::Full(_) | TrySendError::Closed(_)) => return Err(Rejection::Busy),
    }
    let deadline = Instant::now() + timeout;
    loop {
        match receiver.try_recv() {
            Ok(result) => return Ok(result),
            Err(TryRecvError::Closed) => {
                return Ok(Err(BrpError::internal("the game dropped the request")));
            }
            Err(TryRecvError::Empty) if Instant::now() >= deadline => {
                return Ok(Err(BrpError::internal(
                    "the game did not answer in time (minimized window, or a frame stuck?)",
                )));
            }
            Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TOKEN: &str = "0123abcd";

    fn config(port: u16) -> ServerConfig {
        ServerConfig {
            port,
            token: TOKEN.to_owned(),
            max_body_bytes: 64,
            request_timeout: Duration::from_millis(500),
            socket_timeout: Duration::from_secs(2),
        }
    }

    fn head(lines: &[&str]) -> RequestHead {
        RequestHead::parse(lines.join("\r\n").as_bytes()).unwrap()
    }

    fn good(port: u16) -> Vec<String> {
        vec![
            "POST / HTTP/1.1".to_owned(),
            format!("Host: 127.0.0.1:{port}"),
            format!("Authorization: Bearer {TOKEN}"),
            "Content-Type: application/json".to_owned(),
            "Content-Length: 10".to_owned(),
        ]
    }

    fn check(lines: &[String]) -> Result<usize, Rejection> {
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        head(&lines).check(&config(15742))
    }

    fn with(mut lines: Vec<String>, index: usize, line: &str) -> Vec<String> {
        lines[index] = line.to_owned();
        lines
    }

    #[test]
    fn a_well_formed_request_passes() {
        assert_eq!(check(&good(15742)), Ok(10));
        // `localhost`, a charset parameter.
        let lines = with(good(15742), 1, "Host: localhost:15742");
        let lines = with(lines, 3, "Content-Type: application/json; charset=utf-8");
        assert_eq!(check(&lines), Ok(10));
    }

    #[test]
    fn each_header_rule_rejects() {
        let port = 15742;
        let cases = [
            (
                with(good(port), 0, "GET / HTTP/1.1"),
                Rejection::MethodNotAllowed,
            ),
            (
                with(good(port), 1, "Host: evil.example:15742"),
                Rejection::BadHost,
            ),
            (
                with(good(port), 1, "Host: 127.0.0.1:80"),
                Rejection::BadHost,
            ),
            (with(good(port), 1, "Host: 127.0.0.1"), Rejection::BadHost),
            (
                with(good(port), 2, "Authorization: Bearer wrong"),
                Rejection::Unauthorized,
            ),
            (
                with(good(port), 2, &format!("Authorization: {TOKEN}")),
                Rejection::Unauthorized,
            ),
            (with(good(port), 2, "X-Nothing: 1"), Rejection::Unauthorized),
            (
                with(good(port), 3, "Content-Type: text/plain"),
                Rejection::UnsupportedMediaType,
            ),
            (
                with(good(port), 3, "X-Nothing: 1"),
                Rejection::UnsupportedMediaType,
            ),
            (
                with(good(port), 4, "X-Nothing: 1"),
                Rejection::LengthRequired,
            ),
            (
                with(good(port), 4, "Content-Length: 65"),
                Rejection::PayloadTooLarge,
            ),
        ];
        for (lines, expected) in cases {
            assert_eq!(check(&lines), Err(expected), "{lines:?}");
        }
        let mut origin = good(port);
        origin.push("Origin: https://evil.example".to_owned());
        assert_eq!(check(&origin), Err(Rejection::OriginPresent));
        let mut chunked = good(port);
        chunked.push("Transfer-Encoding: chunked".to_owned());
        assert!(matches!(check(&chunked), Err(Rejection::BadRequest(_))));
        let mut two_hosts = good(port);
        two_hosts.push("Host: evil.example".to_owned());
        assert!(matches!(check(&two_hosts), Err(Rejection::BadRequest(_))));
        // Missing host.
        let no_host = with(good(port), 1, "X-Nothing: 1");
        assert_eq!(check(&no_host), Err(Rejection::BadHost));
    }

    #[test]
    fn tokens_are_long_random_hex_and_written_to_the_file() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        let dir = std::env::temp_dir().join(format!("voxel-token-test-{}", std::process::id()));
        let path = dir.join("sub").join("token");
        write_token(&path, &a).unwrap();
        write_token(&path, &b).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), b);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A real listener on an ephemeral port, with a fake game that echoes the method.
    struct Server {
        port: u16,
        stop: Arc<AtomicBool>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    fn server(answer: bool) -> Server {
        let listener = TcpListener::bind((ADDRESS, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (mailbox, requests) = async_channel::bounded::<BrpMessage>(4);
        let stop = Arc::new(AtomicBool::new(false));
        spawn_server(listener, config(port), mailbox, stop.clone()).unwrap();
        std::thread::spawn(move || {
            while let Ok(message) = requests.recv_blocking() {
                if answer {
                    let _ = message
                        .sender
                        .try_send(Ok(json!({ "echo": message.method })));
                } else {
                    // Keep the request unanswered until the test ends.
                    std::thread::sleep(Duration::from_secs(2));
                    drop(message);
                }
            }
        });
        Server { port, stop }
    }

    /// Sends `head` (with `\r\n` added) and `body`; returns the status code and body.
    fn send(port: u16, head: &[String], body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect((ADDRESS, port)).unwrap();
        let request = format!("{}\r\n\r\n{body}", head.join("\r\n"));
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap();
        let body = response
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or_default()
            .to_owned();
        (status, body)
    }

    fn request_head(port: u16, body: &str) -> Vec<String> {
        let mut lines = good(port);
        lines[4] = format!("Content-Length: {}", body.len());
        lines
    }

    #[test]
    fn requests_reach_the_game_only_through_every_check() {
        let server = server(true);
        let port = server.port;
        let body = r#"{"jsonrpc":"2.0","id":7,"method":"game/status"}"#;
        let (status, answer) = send(port, &request_head(port, body), body);
        assert_eq!(status, 200);
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], json!(7));
        assert_eq!(answer["result"], json!({"echo": "game/status"}));

        let cases = [
            (
                with(request_head(port, body), 1, "Host: rebind.example"),
                403,
            ),
            (
                with(request_head(port, body), 2, "Authorization: Bearer nope"),
                401,
            ),
            (with(request_head(port, body), 2, "X-Nothing: 1"), 401),
            (
                with(request_head(port, body), 3, "Content-Type: text/plain"),
                415,
            ),
        ];
        for (lines, expected) in cases {
            assert_eq!(send(port, &lines, body).0, expected, "{lines:?}");
        }
        let mut origin = request_head(port, body);
        origin.push("Origin: http://evil.example".to_owned());
        assert_eq!(send(port, &origin, body).0, 403);
        let big = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"{}"}}"#,
            "x".repeat(64)
        );
        assert_eq!(send(port, &request_head(port, &big), &big).0, 413);
    }

    #[test]
    fn bad_json_and_batches_are_json_rpc_errors() {
        let server = server(true);
        let port = server.port;
        for (body, code) in [
            ("{nope", error_codes::PARSE_ERROR),
            (r#"[{"jsonrpc":"2.0"}]"#, error_codes::INVALID_REQUEST),
            (r#"{"id":1,"method":"m"}"#, error_codes::INVALID_REQUEST),
        ] {
            let (status, answer) = send(port, &request_head(port, body), body);
            assert_eq!(status, 200);
            let answer: Value = serde_json::from_str(&answer).unwrap();
            assert_eq!(answer["error"]["code"], json!(code), "{body}");
        }
    }

    #[test]
    fn a_game_that_does_not_answer_times_out() {
        let server = server(false);
        let port = server.port;
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"game/status"}"#;
        let (status, answer) = send(port, &request_head(port, body), body);
        assert_eq!(status, 200);
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["error"]["code"], json!(error_codes::INTERNAL_ERROR));
    }
}
