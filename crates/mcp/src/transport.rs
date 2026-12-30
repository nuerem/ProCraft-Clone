//! Transports for [`crate::Server`]: newline-delimited stdio (with `Content-Length` framing
//! detection), Streamable HTTP with JSON responses and GET SSE keepalive streams, and a
//! pure-Rust WebSocket endpoint (`/ws`) for clients that prefer it. No TLS: bind to loopback
//! or a trusted LAN.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use crate::{SERVER_NAME, SERVER_VERSION, Server};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_WS_PAYLOAD: usize = 32 * 1024 * 1024;
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Read one JSON-RPC message from a stdio stream: either a single line (MCP stdio framing) or
/// an LSP-style `Content-Length: N` header block followed by N bytes.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.trim().is_empty() {
            continue;
        }
        if let Some(length) = content_length(trimmed) {
            // Consume the remaining headers through the blank line.
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header)? == 0 {
                    return Ok(None);
                }
                if header.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body)?;
            let text = String::from_utf8(body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            return Ok(Some(text));
        }
        return Ok(Some(trimmed.to_owned()));
    }
}

fn content_length(line: &str) -> Option<usize> {
    let (name, value) = line.split_once(':')?;
    if !name.trim().eq_ignore_ascii_case("content-length") {
        return None;
    }
    let length = value.trim().parse::<usize>().ok()?;
    if length > MAX_BODY_BYTES {
        return None;
    }
    Some(length)
}

/// Write one JSON-RPC message as a newline-delimited line (MCP stdio framing).
pub fn write_message(writer: &mut impl Write, text: &str) -> io::Result<()> {
    writer.write_all(text.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Serve JSON-RPC over any reader/writer pair with newline-delimited output, until EOF.
pub fn serve_stdio(server: Arc<Server>, mut reader: impl BufRead, mut writer: impl Write) -> io::Result<()> {
    while let Some(message) = read_message(&mut reader)? {
        if let Some(response) = server.handle_json(&message) {
            write_message(&mut writer, &response)?;
        }
    }
    Ok(())
}

/// Serve JSON-RPC over the process's stdin and stdout until stdin closes.
pub fn run_stdio(server: Arc<Server>) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = stdout.lock();
    serve_stdio(server, reader, writer)
}

/// A running HTTP/SSE/WebSocket listener. Dropping or calling [`HttpHandle::stop`] stops it.
pub struct HttpHandle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    local_addr: SocketAddr,
}

impl HttpHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn port(&self) -> u16 {
        self.local_addr.port()
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for HttpHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Bind `bind` (for example `127.0.0.1:8765` or `0.0.0.0:0` for an ephemeral LAN port) and serve
/// Streamable HTTP (`POST /mcp`), SSE keepalives (`GET /mcp`, `GET /sse`), WebSocket (`GET /ws`),
/// `DELETE /mcp` and an unauthenticated `GET /health`.
pub fn spawn_http(server: Arc<Server>, bind: SocketAddr) -> io::Result<HttpHandle> {
    let listener = TcpListener::bind(bind)?;
    let local_addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let join = thread::Builder::new().name("procraft-mcp-http".to_owned()).spawn(move || {
        while !stop_thread.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _peer)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_nodelay(true);
                    let srv = Arc::clone(&server);
                    let stop_conn = Arc::clone(&stop_thread);
                    let spawned = thread::Builder::new().name("procraft-mcp-conn".to_owned()).spawn(move || {
                        let _ = handle_connection(srv, stream, stop_conn);
                    });
                    if spawned.is_err() {
                        continue;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(20)),
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    })?;
    Ok(HttpHandle { stop, join: Some(join), local_addr })
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn path(&self) -> &str {
        self.target.split(['?', '#']).next().unwrap_or("/")
    }

    fn query_param(&self, name: &str) -> Option<&str> {
        let query = self.target.split_once('?')?.1;
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key == name).then_some(value)
        })
    }
}

fn read_request(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut parts = trimmed.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("/").to_owned();
    let mut headers = Vec::new();
    let mut header_bytes = line.len();
    loop {
        let mut header = String::new();
        let n = reader.read_line(&mut header)?;
        if n == 0 {
            break;
        }
        header_bytes += n;
        if header_bytes > MAX_HEADER_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "headers too large"));
        }
        let header = header.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let length =
        headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
    if length > MAX_BODY_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
    }
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body)?;
    }
    Ok(Some(Request { method, target, headers, body }))
}

const CORS_HEADERS: &[(&str, &str)] = &[
    ("Access-Control-Allow-Origin", "*"),
    ("Access-Control-Allow-Methods", "GET, POST, DELETE, OPTIONS"),
    ("Access-Control-Allow-Headers", "Authorization, Content-Type, X-MCP-Token, Mcp-Session-Id"),
];

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in CORS_HEADERS.iter().chain(extra.iter()) {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn json_response(stream: &mut TcpStream, status: &str, value: &Value, extra: &[(&str, &str)]) -> io::Result<()> {
    write_response(stream, status, "application/json", extra, value.to_string().as_bytes())
}

fn handle_connection(server: Arc<Server>, mut stream: TcpStream, stop: Arc<AtomicBool>) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let Some(request) = read_request(&mut reader)? else {
        return Ok(());
    };
    let path = request.path().to_owned();
    let method = request.method.as_str();

    if method == "OPTIONS" {
        write_response(&mut stream, "204 No Content", "text/plain", &[], b"")?;
        return Ok(());
    }
    if path == "/health" && method == "GET" {
        let body = json!({ "ok": true, "name": SERVER_NAME, "version": SERVER_VERSION });
        write_response(&mut stream, "200 OK", "application/json", &[], body.to_string().as_bytes())?;
        return Ok(());
    }

    let authorization = request.header("authorization");
    let x_token = request.header("x-mcp-token");
    let query_token = request.query_param("token");
    if !server.authorize_request(authorization, x_token, query_token) {
        let body = json!({ "error": "unauthorized", "message": "A valid Bearer token is required" });
        write_response(
            &mut stream,
            "401 Unauthorized",
            "application/json",
            &[("WWW-Authenticate", "Bearer realm=\"ProCraft MCP\"")],
            body.to_string().as_bytes(),
        )?;
        return Ok(());
    }

    if path == "/ws" && method == "GET" {
        return handle_websocket(server, &request, reader, stream, stop);
    }

    match (method, path.as_str()) {
        ("POST", "/mcp") | ("POST", "/") => {
            let Ok(text) = String::from_utf8(request.body.clone()) else {
                let body = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error: body is not UTF-8" } });
                json_response(&mut stream, "400 Bad Request", &body, &[])?;
                return Ok(());
            };
            match server.handle_json(&text) {
                Some(response) => {
                    write_response(&mut stream, "200 OK", "application/json", &[], response.as_bytes())?;
                }
                None => {
                    write_response(&mut stream, "202 Accepted", "text/plain", &[], b"")?;
                }
            }
            Ok(())
        }
        ("GET", "/mcp") | ("GET", "/sse") => serve_sse(&mut stream, &request, &stop),
        ("DELETE", "/mcp") | ("DELETE", "/") => write_response(&mut stream, "204 No Content", "text/plain", &[], b""),
        (_, "/mcp") | (_, "/") => {
            let body = json!({ "error": "method_not_allowed" });
            json_response(&mut stream, "405 Method Not Allowed", &body, &[("Allow", "GET, POST, DELETE, OPTIONS")])
        }
        _ => {
            let body = json!({ "error": "not_found" });
            json_response(&mut stream, "404 Not Found", &body, &[])
        }
    }
}

/// Server-Sent Events stream: an `endpoint` event on `/sse` and periodic keepalives until the
/// client disconnects or the listener stops.
fn serve_sse(stream: &mut TcpStream, request: &Request, stop: &AtomicBool) -> io::Result<()> {
    let mut head = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n",
    );
    for (k, v) in CORS_HEADERS {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    let endpoint = request.query_param("endpoint").unwrap_or("/mcp");
    write!(stream, "event: endpoint\ndata: {endpoint}\n\n")?;
    stream.flush()?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut ticks: u32 = 0;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(250));
        ticks = ticks.wrapping_add(1);
        if ticks.is_multiple_of(60)
            && (stream.write_all(b": keepalive\n\n").is_err() || stream.flush().is_err())
        {
            break;
        }
    }
    Ok(())
}

fn handle_websocket(
    server: Arc<Server>,
    request: &Request,
    mut reader: BufReader<TcpStream>,
    mut stream: TcpStream,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let upgrade = request.header("upgrade").unwrap_or("").to_ascii_lowercase();
    let Some(key) = request.header("sec-websocket-key") else {
        return write_response(&mut stream, "400 Bad Request", "text/plain", &[], b"missing Sec-WebSocket-Key");
    };
    if upgrade != "websocket" {
        return write_response(&mut stream, "400 Bad Request", "text/plain", &[], b"missing WebSocket upgrade");
    }
    let accept = websocket_accept(key);
    let mut head = String::from("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n");
    head.push_str("Sec-WebSocket-Accept: ");
    head.push_str(&accept);
    head.push_str("\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut fragmented: Option<(u8, Vec<u8>)> = None;
    while !stop.load(Ordering::Relaxed) {
        let frame = match read_ws_frame(&mut reader) {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        };
        match frame.opcode {
            0x1 | 0x2 => {
                if frame.fin {
                    if let Ok(text) = String::from_utf8(frame.payload)
                        && let Some(response) = server.handle_json(&text)
                    {
                        send_ws_text(&mut stream, &response)?;
                    }
                } else {
                    fragmented = Some((frame.opcode, frame.payload));
                }
            }
            0x0 => {
                if let Some((opcode, mut buffer)) = fragmented.take() {
                    if buffer.len().saturating_add(frame.payload.len()) > MAX_WS_PAYLOAD {
                        break;
                    }
                    buffer.extend_from_slice(&frame.payload);
                    if frame.fin {
                        if let Ok(text) = String::from_utf8(buffer)
                            && let Some(response) = server.handle_json(&text)
                        {
                            send_ws_text(&mut stream, &response)?;
                        }
                    } else {
                        fragmented = Some((opcode, buffer));
                    }
                }
            }
            0x8 => {
                let _ = send_ws_frame(&mut stream, 0x8, &[]);
                break;
            }
            0x9 => {
                send_ws_frame(&mut stream, 0xA, &frame.payload)?;
            }
            0xA => {}
            _ => {}
        }
    }
    Ok(())
}

struct WsFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

fn read_ws_frame(reader: &mut impl Read) -> io::Result<Option<WsFrame>> {
    let mut first_byte = [0u8; 1];
    match reader.read(&mut first_byte) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) => return Err(e),
    }
    let mut second_byte = [0u8; 1];
    reader.read_exact(&mut second_byte)?;
    let first = first_byte.first().copied().unwrap_or(0);
    let second = second_byte.first().copied().unwrap_or(0);
    let fin = first & 0x80 != 0;
    let opcode = first & 0x0f;
    let masked = second & 0x80 != 0;
    let mut length = u64::from(second & 0x7f);
    if length == 126 {
        let mut ext = [0u8; 2];
        reader.read_exact(&mut ext)?;
        length = u64::from(u16::from_be_bytes(ext));
    } else if length == 127 {
        let mut ext = [0u8; 8];
        reader.read_exact(&mut ext)?;
        length = u64::from_be_bytes(ext);
    }
    if length as usize > MAX_WS_PAYLOAD {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "WebSocket frame too large"));
    }
    let mask = if masked {
        let mut mask = [0u8; 4];
        reader.read_exact(&mut mask)?;
        Some(mask)
    } else {
        None
    };
    let mut payload = vec![0u8; length as usize];
    reader.read_exact(&mut payload)?;
    if let Some(mask) = mask {
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask.get(i % 4).copied().unwrap_or(0);
        }
    }
    Ok(Some(WsFrame { fin, opcode, payload }))
}

fn send_ws_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len < 126 {
        out.push(len as u8);
    } else if len <= 0xffff {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    writer.write_all(&out)?;
    writer.flush()
}

fn send_ws_text(writer: &mut impl Write, text: &str) -> io::Result<()> {
    send_ws_frame(writer, 0x1, text.as_bytes())
}

/// The `Sec-WebSocket-Accept` value for a client key: base64(SHA-1(key + GUID)).
pub fn websocket_accept(key: &str) -> String {
    let mut input = Vec::with_capacity(key.len() + WS_GUID.len());
    input.extend_from_slice(key.trim().as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    BASE64.encode(sha1(&input))
}

/// SHA-1 (FIPS 180-4) for the WebSocket handshake.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = Vec::with_capacity(data.len() + 72);
    message.extend_from_slice(data);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            let bytes = [
                chunk.first().copied().unwrap_or(0),
                chunk.get(1).copied().unwrap_or(0),
                chunk.get(2).copied().unwrap_or(0),
                chunk.get(3).copied().unwrap_or(0),
            ];
            if let Some(slot) = w.get_mut(i) {
                *slot = u32::from_be_bytes(bytes);
            }
        }
        for i in 16..80 {
            let mixed = w.get(i - 3).copied().unwrap_or(0)
                ^ w.get(i - 8).copied().unwrap_or(0)
                ^ w.get(i - 14).copied().unwrap_or(0)
                ^ w.get(i - 16).copied().unwrap_or(0);
            if let Some(slot) = w.get_mut(i) {
                *slot = mixed.rotate_left(1);
            }
        }
        let (mut a, mut b, mut c, mut d, mut e) = (
            h.first().copied().unwrap_or(0),
            h.get(1).copied().unwrap_or(0),
            h.get(2).copied().unwrap_or(0),
            h.get(3).copied().unwrap_or(0),
            h.get(4).copied().unwrap_or(0),
        );
        for i in 0..80 {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(w.get(i).copied().unwrap_or(0));
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        let add = |slot: &mut u32, value: u32| *slot = slot.wrapping_add(value);
        if let Some(slot) = h.first_mut() {
            add(slot, a);
        }
        if let Some(slot) = h.get_mut(1) {
            add(slot, b);
        }
        if let Some(slot) = h.get_mut(2) {
            add(slot, c);
        }
        if let Some(slot) = h.get_mut(3) {
            add(slot, d);
        }
        if let Some(slot) = h.get_mut(4) {
            add(slot, e);
        }
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        let bytes = word.to_be_bytes();
        for (j, byte) in bytes.iter().enumerate() {
            if let Some(slot) = out.get_mut(i * 4 + j) {
                *slot = *byte;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Backend, ResourceContent, ToolError, ToolOutput, ToolResult};
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU64;

    #[derive(Default)]
    struct Stub {
        calls: Mutex<Vec<(String, Value)>>,
        edits: AtomicU64,
    }

    impl Backend for Stub {
        fn call_tool(&self, name: &str, arguments: &Value) -> ToolResult {
            if let Ok(mut calls) = self.calls.lock() {
                calls.push((name.to_owned(), arguments.clone()));
            }
            match name {
                "history.undo" => {
                    self.edits.store(self.edits.load(Ordering::SeqCst).saturating_sub(1), Ordering::SeqCst);
                    Ok(ToolOutput::json(json!({ "undone": true })))
                }
                "boom" => Err(ToolError::new("boom")),
                _ => Ok(ToolOutput::json(json!({ "tool": name, "arguments": arguments }))),
            }
        }

        fn read_resource(&self, uri: &str) -> Result<ResourceContent, ToolError> {
            Ok(ResourceContent {
                uri: uri.to_owned(),
                mime_type: "application/json".to_owned(),
                body: crate::ResourceBody::Text(json!({ "uri": uri }).to_string()),
            })
        }

        fn snapshot(&self) -> Option<u64> {
            Some(self.edits.load(Ordering::SeqCst))
        }

        fn rollback(&self, token: u64) {
            self.edits.store(token, Ordering::SeqCst);
        }
    }

    fn stub_server(token: Option<&str>) -> Arc<Server> {
        Arc::new(Server::new(Arc::new(Stub::default())).with_token(token.map(str::to_owned)))
    }

    #[test]
    fn stdio_reads_lines_and_content_length_frames() {
        let mut lines = io::Cursor::new(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\n{\"id\":2}\n".to_vec());
        assert_eq!(
            read_message(&mut lines).unwrap().as_deref(),
            Some("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}")
        );
        assert_eq!(read_message(&mut lines).unwrap().as_deref(), Some("{\"id\":2}"));
        assert_eq!(read_message(&mut lines).unwrap(), None);
        let body = "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}";
        let framed = format!("Content-Length: {}\r\nContent-Type: application/json\r\n\r\n{}", body.len(), body);
        let mut reader = io::Cursor::new(framed.into_bytes());
        assert_eq!(read_message(&mut reader).unwrap().as_deref(), Some(body));
    }

    #[test]
    fn stdio_serves_requests_and_writes_newline_json() {
        let server = stub_server(Some("secret"));
        let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\"}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n".to_vec();
        let mut output = Vec::new();
        serve_stdio(server, io::Cursor::new(input), &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        let first: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(first["result"]["serverInfo"]["name"], "procraft");
        let second: Value = serde_json::from_str(lines[1]).unwrap();
        let tools = second["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "batch.execute"));
        assert!(tools.iter().any(|t| t["name"] == "canvas.screenshot"));
    }

    #[test]
    fn jsonrpc_errors_and_auth_checks() {
        let server = stub_server(Some("s3cret"));
        let parsed = server.handle_json("{nope").unwrap();
        let parsed: Value = serde_json::from_str(&parsed).unwrap();
        assert_eq!(parsed["error"]["code"], -32700);
        let unknown = server.handle_json("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"nope\"}").unwrap();
        let unknown: Value = serde_json::from_str(&unknown).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
        let unknown_tool = server
            .handle_json("{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/call\",\"params\":{\"name\":\"nope\"}}")
            .unwrap();
        let unknown_tool: Value = serde_json::from_str(&unknown_tool).unwrap();
        assert_eq!(unknown_tool["error"]["code"], -32602);
        assert!(!server.authorize(None) && !server.authorize(Some("wrong")) && server.authorize(Some("s3cret")));
        assert!(server.authorize_request(Some("Bearer s3cret"), None, None));
        assert!(server.authorize_request(None, Some("s3cret"), None));
        assert!(server.authorize_request(None, None, Some("s3cret")));
        assert!(!server.authorize_request(Some("Bearer nope"), None, None));
        assert!(stub_server(None).authorize_request(None, None, None));
    }

    #[test]
    fn batch_is_atomic_and_can_attach_screenshots() {
        let stub = Arc::new(Stub::default());
        stub.edits.store(5, Ordering::SeqCst);
        let backend: Arc<dyn Backend> = stub.clone();
        let server = Server::new(backend);
        let text = server
            .handle_json(
                &json!({
                    "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": { "name": "batch.execute", "arguments": {
                        "steps": [
                            { "tool": "color.set", "arguments": { "r": 1, "g": 0, "b": 0 } },
                            { "tool": "history.undo", "arguments": {} }
                        ],
                        "screenshot": { "max_side": 512 }
                    }}
                })
                .to_string(),
            )
            .unwrap();
        let response: Value = serde_json::from_str(&text).unwrap();
        let result = &response["result"];
        assert_eq!(result["isError"], false);
        let body: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(body["executed"], 2);
        assert_eq!(body["results"][0]["tool"], "color.set");
        assert_eq!(body["results"][1]["result"]["undone"], true);
        assert!(body["screenshot"].is_object());
        assert_eq!(stub.calls.lock().unwrap().last().unwrap().0, "canvas.screenshot");
        // failure rolls back
        stub.edits.store(9, Ordering::SeqCst);
        let failed =
            server.run_batch(&json!({ "steps": [ { "tool": "history.undo" }, { "tool": "boom" } ] })).unwrap_err();
        assert!(failed.message.contains("Step 2"), "{}", failed.message);
        assert_eq!(stub.edits.load(Ordering::SeqCst), 9);
        let data = failed.data.unwrap();
        assert_eq!(data["rolled_back"], true);
        // a screenshot is not taken when none is requested
        let calls_before = stub.calls.lock().unwrap().len();
        let _ = server.run_batch(&json!({ "steps": [ { "tool": "color.set" } ] })).unwrap();
        assert_eq!(stub.calls.lock().unwrap().len(), calls_before + 1);
    }

    #[test]
    fn resources_list_and_read() {
        let server = stub_server(None);
        let listed = server.handle_json("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"resources/list\"}").unwrap();
        let listed: Value = serde_json::from_str(&listed).unwrap();
        let uris: Vec<&str> =
            listed["result"]["resources"].as_array().unwrap().iter().filter_map(|r| r["uri"].as_str()).collect();
        for uri in [
            "procraft://canvas/state",
            "procraft://layers",
            "procraft://brushes",
            "procraft://palette",
            "procraft://gallery",
            "procraft://canvas/preview.png",
        ] {
            assert!(uris.contains(&uri), "missing resource {uri}");
        }
        let read = server
            .handle_json("{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"resources/read\",\"params\":{\"uri\":\"procraft://layers\"}}")
            .unwrap();
        let read: Value = serde_json::from_str(&read).unwrap();
        assert_eq!(read["result"]["contents"][0]["uri"], "procraft://layers");
        assert_eq!(read["result"]["contents"][0]["mimeType"], "application/json");
    }

    #[test]
    fn sha1_and_websocket_accept_match_rfc_examples() {
        assert_eq!(
            sha1(b"abc"),
            [
                0xa9, 0x99, 0x3e, 0x36, 0x47, 0x06, 0x81, 0x6a, 0xba, 0x3e, 0x25, 0x71, 0x78, 0x50, 0xc2, 0x6c, 0x9c,
                0xd0, 0xd8, 0x9d
            ]
        );
        assert_eq!(
            sha1(b""),
            [
                0xda, 0x39, 0xa3, 0xee, 0x5e, 0x6b, 0x4b, 0x0d, 0x32, 0x55, 0xbf, 0xef, 0x95, 0x60, 0x18, 0x90, 0xaf,
                0xd8, 0x07, 0x09
            ]
        );
        assert_eq!(websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    fn http_exchange(addr: SocketAddr, request: &str) -> (String, BTreeMap<String, String>, String) {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        let mut lines = head.lines();
        let status = lines.next().unwrap_or("").to_owned();
        let mut headers = BTreeMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
            }
        }
        (status, headers, body.to_owned())
    }

    #[test]
    fn http_transport_checks_auth_and_serves_json_rpc() {
        let server = stub_server(Some("tok"));
        let handle = spawn_http(Arc::clone(&server), "127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = handle.local_addr();
        let health = http_exchange(addr, "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(health.0.contains("200"), "{}", health.0);
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "color.set", "arguments": { "r": 1, "g": 0, "b": 0 } } }).to_string();
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let denied = http_exchange(addr, &req);
        assert!(denied.0.contains("401"), "{}", denied.0);
        assert_eq!(denied.1.get("www-authenticate").map(String::as_str), Some("Bearer realm=\"ProCraft MCP\""));
        let auth_req = format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer tok\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let allowed = http_exchange(addr, &auth_req);
        assert!(allowed.0.contains("200"), "{}", allowed.0);
        let parsed: Value = serde_json::from_str(&allowed.2).unwrap();
        assert_eq!(parsed["result"]["isError"], false);
        let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
        let inner: Value = serde_json::from_str(text).unwrap();
        assert_eq!(inner["tool"], "color.set");
        // notifications get 202 with an empty body
        let note = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}";
        let note_req = format!(
            "POST /mcp?token=tok HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            note.len(),
            note
        );
        let accepted = http_exchange(addr, &note_req);
        assert!(accepted.0.contains("202"), "{}", accepted.0);
        // GET /mcp without an SSE-friendly request still streams keepalive; read first bytes only
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let get = "GET /sse?token=tok HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n";
        stream.write_all(get.as_bytes()).unwrap();
        let mut buf = [0u8; 256];
        let n = stream.read(&mut buf).unwrap();
        let first = String::from_utf8_lossy(&buf[..n.min(buf.len())]).to_string();
        assert!(first.contains("text/event-stream") && first.contains("event: endpoint"), "{first}");
        handle.stop();
    }

    #[test]
    fn websocket_transport_round_trip() {
        let server = stub_server(None);
        let handle = spawn_http(server, "127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = handle.local_addr();
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let handshake = format!(
            "GET /ws HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(handshake.as_bytes()).unwrap();
        let mut response = Vec::new();
        let mut byte = [0u8; 1];
        while !response.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            response.push(byte[0]);
        }
        let head = String::from_utf8(response).unwrap();
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
        // masked text frame with {"jsonrpc":"2.0","id":1,"method":"ping"}
        let payload = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let mask = [1u8, 2, 3, 4];
        let mut frame = vec![0x81, 0x80 | payload.len() as u8];
        frame.extend_from_slice(&mask);
        for (i, b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        stream.write_all(&frame).unwrap();
        let mut hdr = [0u8; 2];
        stream.read_exact(&mut hdr).unwrap();
        assert_eq!(hdr[0], 0x81);
        let len = (hdr[1] & 0x7f) as usize;
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).unwrap();
        let reply: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(reply["id"], 1);
        assert!(reply["result"].is_object());
        handle.stop();
    }
}
