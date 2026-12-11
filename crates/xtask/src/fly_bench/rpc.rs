//! JSON-RPC 2.0 calls to the game's local debug channel (ADR 0027): one HTTP/1.1 POST per
//! connection over `std::net::TcpStream` to `127.0.0.1`, with the headers the channel requires
//! (`Host`, bearer token, `Content-Type`, `Content-Length`, no `Origin`). The token is read
//! from the game's token file and never printed.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use crate::Result;
use crate::json::Json;

/// Longest answer read, in bytes: answers are small JSON objects.
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

pub struct Client {
    port: u16,
    token: String,
    timeout: Duration,
    next_id: u64,
}

impl Client {
    pub fn new(port: u16, token: String, timeout: Duration) -> Self {
        Self {
            port,
            token,
            timeout,
            next_id: 1,
        }
    }

    /// Calls `method` with `params` (JSON text, `null` for none) and returns its `result`.
    pub fn call(&mut self, method: &str, params: &str) -> Result<Json> {
        let id = self.next_id;
        self.next_id += 1;
        let body =
            format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#);
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let mut stream = TcpStream::connect_timeout(&address, self.timeout)
            .map_err(|e| format!("{method}: cannot connect to {address}: {e}"))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .and_then(|()| stream.set_write_timeout(Some(self.timeout)))
            .map_err(|e| format!("{method}: {e}"))?;
        stream
            .write_all(request(self.port, &self.token, &body).as_bytes())
            .map_err(|e| format!("{method}: sending the request: {e}"))?;
        let mut response = Vec::new();
        (&mut stream)
            .take(MAX_RESPONSE_BYTES)
            .read_to_end(&mut response)
            .map_err(|e| format!("{method}: reading the answer: {e}"))?;
        let (status, body) = split_response(&response).map_err(|e| format!("{method}: {e}"))?;
        if status != 200 {
            return Err(format!("{method}: HTTP {status}: {}", body.trim()));
        }
        result_of(&Json::parse(body).map_err(|e| format!("{method}: {e}"))?)
            .map_err(|e| format!("{method}: {e}"))
    }
}

/// The HTTP request for `body`. `Connection: close`: the channel answers one request per
/// connection.
fn request(port: u16, token: &str, body: &str) -> String {
    format!(
        "POST / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The status code and the body of an HTTP/1.1 answer.
fn split_response(response: &[u8]) -> Result<(u16, &str)> {
    let text = std::str::from_utf8(response).map_err(|_| "the answer is not UTF-8".to_owned())?;
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "the answer has no header end".to_owned())?;
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("bad status line `{}`", head.lines().next().unwrap_or("")))?;
    Ok((status, body))
}

/// The `result` of a JSON-RPC answer, or its `error` as text.
fn result_of(answer: &Json) -> Result<Json> {
    if let Some(error) = answer.get("error") {
        let code = error.get("code").and_then(Json::as_f64).unwrap_or(0.0);
        let message = error.get("message").and_then(Json::as_str).unwrap_or("?");
        return Err(format!("error {code}: {message}"));
    }
    answer
        .get("result")
        .cloned()
        .ok_or_else(|| "the answer has neither `result` nor `error`".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_carries_every_header_the_channel_checks() {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"game/status","params":null}"#;
        let request = request(15742, "abc", body);
        let (head, sent) = request.split_once("\r\n\r\n").unwrap();
        let lines: Vec<&str> = head.split("\r\n").collect();
        assert_eq!(lines[0], "POST / HTTP/1.1");
        for header in [
            "Host: 127.0.0.1:15742",
            "Authorization: Bearer abc",
            "Content-Type: application/json",
            &format!("Content-Length: {}", body.len()),
        ] {
            assert!(lines.contains(&header), "missing {header}");
        }
        assert!(!head.to_ascii_lowercase().contains("origin"));
        assert_eq!(sent, body);
    }

    #[test]
    fn answers_are_split_and_unwrapped() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 30\r\n\r\n{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"a\":1}}";
        let (status, body) = split_response(ok).unwrap();
        assert_eq!(status, 200);
        let result = result_of(&Json::parse(body).unwrap()).unwrap();
        assert_eq!(result.get("a").and_then(Json::as_f64), Some(1.0));

        let refused = b"HTTP/1.1 401 Unauthorized\r\n\r\n{\"error\":\"bad token\"}";
        assert_eq!(split_response(refused).unwrap().0, 401);

        let error = Json::parse(
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"`frames` must be within 1..=600"}}"#,
        )
        .unwrap();
        assert_eq!(
            result_of(&error).unwrap_err(),
            "error -32602: `frames` must be within 1..=600"
        );
        assert!(split_response(b"garbage").is_err());
    }
}
