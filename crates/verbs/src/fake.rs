//! A stand-in MCP server on this computer, for tests: it answers as the
//! plan says and writes down what it was sent.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};

/// How the stand-in behaves.
#[derive(Clone)]
pub struct Plan {
    /// The protocol version it answers `initialize` with.
    pub version: &'static str,
    /// The session id it hands out, if any.
    pub session: Option<&'static str>,
    /// Answers as an event stream, with a notification before the answer.
    pub stream: bool,
    /// The token it requires, if any.
    pub token: Option<&'static str>,
    /// Pages of tools, each served for the cursor that the page before it names.
    pub pages: Vec<Vec<Value>>,
    /// Forgets the session once, on the first request after the handshake.
    pub forget_once: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            version: "2025-11-25",
            session: None,
            stream: false,
            token: None,
            pages: vec![vec![]],
            forget_once: false,
        }
    }
}

/// What one request carried.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub session: Option<String>,
    pub version: Option<String>,
    pub authorization: Option<String>,
    /// The path and query it was sent to.
    pub target: String,
    /// The `x-api-key` header, where a server takes its key.
    pub key: Option<String>,
    pub body: Value,
}

/// A running stand-in.
pub struct Fake {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl Fake {
    pub fn start(plan: Plan) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        thread::spawn(move || {
            let mut forgot = false;
            for stream in listener.incoming().flatten() {
                serve(stream, &plan, &kept, &mut forgot);
            }
        });
        Self { url, seen }
    }

    pub fn methods(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.method.clone())
            .collect()
    }
}

/// A tool as a server lists it.
pub fn tool(name: &str, hints: Value) -> Value {
    json!({
        "name": name,
        "description": format!("Does {name}."),
        "inputSchema": {"type": "object", "properties": {"title": {"type": "string"}}},
        "annotations": hints,
    })
}

fn serve(stream: TcpStream, plan: &Plan, seen: &Mutex<Vec<Seen>>, forgot: &mut bool) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    let mut length = 0;
    let (mut session, mut version, mut authorization, mut key) = (None, None, None, None);
    let mut target = None;
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if target.is_none() {
            target = Some(line.split(' ').nth(1).unwrap_or_default().to_owned());
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim().to_owned();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.parse().unwrap_or(0),
                "mcp-session-id" => session = Some(value),
                "mcp-protocol-version" => version = Some(value),
                "authorization" => authorization = Some(value),
                "x-api-key" => key = Some(value),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let method = body["method"].as_str().unwrap_or_default().to_owned();
    seen.lock().unwrap().push(Seen {
        method: method.clone(),
        session: session.clone(),
        version,
        authorization: authorization.clone(),
        target: target.unwrap_or_default(),
        key,
        body: body.clone(),
    });
    let mut out = stream;
    if let Some(token) = plan.token
        && authorization.as_deref() != Some(&format!("Bearer {token}"))
    {
        let _ = out.write_all(
            b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer resource_metadata=\"x\"\r\n\
              Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    if method == "notifications/initialized" {
        let _ = out
            .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    if method != "initialize" && plan.forget_once && !*forgot {
        *forgot = true;
        let _ = out
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let result = match method.as_str() {
        "initialize" => json!({
            "protocolVersion": plan.version,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fake", "version": "0"},
        }),
        "tools/list" => {
            let page = match body["params"]["cursor"].as_str() {
                Some(cursor) => cursor.trim_start_matches('p').parse().unwrap_or(0),
                None => 0,
            };
            let mut result = json!({"tools": plan.pages[page]});
            if page + 1 < plan.pages.len() {
                result["nextCursor"] = json!(format!("p{}", page + 1));
            }
            result
        }
        "tools/call" => call(&body["params"]),
        _ => json!({}),
    };
    let message = json!({"jsonrpc": "2.0", "id": body["id"], "result": result}).to_string();
    let head = |kind: &str, length: usize| {
        let session = match (method.as_str(), plan.session) {
            ("initialize", Some(id)) => format!("Mcp-Session-Id: {id}\r\n"),
            _ => String::new(),
        };
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\n{session}Content-Length: {length}\r\n\
             Connection: close\r\n\r\n"
        )
    };
    let reply = match plan.stream {
        true => {
            let note = json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {}});
            let events = format!("id: 1\ndata:\n\ndata: {note}\n\nid: 2\ndata: {message}\n\n");
            head("text/event-stream", events.len()) + &events
        }
        false => head("application/json", message.len()) + &message,
    };
    let _ = out.write_all(reply.as_bytes());
}

/// What a tool answers: a text that says what it got, unless it is one of
/// the tools that fail or answer with pictures.
fn call(params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or_default();
    match name {
        "fails" => {
            json!({"content": [{"type": "text", "text": "Title is required."}], "isError": true})
        }
        "pictures" => json!({"content": [
            {"type": "text", "text": "Here."},
            {"type": "image", "data": "AAAA", "mimeType": "image/png"},
            {"type": "image", "data": "AAAA", "mimeType": "image/png"},
            {"type": "audio", "data": "AAAA", "mimeType": "audio/wav"},
        ]}),
        _ => json!({"content": [
            {"type": "text", "text": format!("{name} got {}", params["arguments"])},
            {"type": "text", "text": "Second line."},
        ]}),
    }
}
