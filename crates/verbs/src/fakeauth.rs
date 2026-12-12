//! A stand-in authorization server and protected MCP server on this
//! computer, for tests of the browser sign-in: one listener answers the
//! well-known documents, registration, the authorization endpoint, the
//! token endpoint and `/mcp`.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::fake::tool;

/// How the stand-in behaves.
#[derive(Clone)]
pub struct Opts {
    /// Offers registration at `/register`.
    pub registration: bool,
    /// Accepts client ID metadata documents.
    pub documents: bool,
    /// Says it sends `iss` and sends it.
    pub iss: bool,
    /// Sends `iss` that is not the issuer.
    pub wrong_iss: bool,
    /// Names `resource_metadata` in the challenge.
    pub header: bool,
    /// Lists PKCE `S256`.
    pub pkce: bool,
    /// Answers with another state than it was given.
    pub wrong_state: bool,
    /// Calls itself another resource than the one asked.
    pub wrong_resource: bool,
    /// Seconds an access token lives.
    pub expires_in: i64,
    /// Refuses every refresh.
    pub refuse_refresh: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            registration: true,
            documents: false,
            iss: false,
            wrong_iss: false,
            header: true,
            pkce: true,
            wrong_state: false,
            wrong_resource: false,
            expires_in: 3600,
            refuse_refresh: false,
        }
    }
}

/// One request the stand-in got.
#[derive(Debug, Clone)]
pub struct Logged {
    #[allow(dead_code)]
    pub method: String,
    pub path: String,
    /// The query, or the form or JSON body.
    pub fields: HashMap<String, String>,
    pub authorization: Option<String>,
}

#[derive(Default)]
pub struct State {
    pub log: Vec<Logged>,
    pub registrations: Vec<Value>,
    codes: HashMap<String, (String, String, String)>,
    pub valid: HashSet<String>,
    refresh: HashSet<String>,
    counter: u32,
}

/// A running stand-in.
pub struct Fake {
    pub base: String,
    pub state: Arc<Mutex<State>>,
}

impl Fake {
    pub fn start(opts: Opts) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let kept = Arc::clone(&state);
        let at = base.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (opts, state, base) = (opts.clone(), Arc::clone(&kept), at.clone());
                thread::spawn(move || serve(stream, &opts, &state, &base));
            }
        });
        Self { base, state }
    }

    pub fn mcp(&self) -> String {
        format!("{}/mcp", self.base)
    }

    /// What it was asked, by path.
    pub fn asked(&self, path: &str) -> Vec<Logged> {
        self.state
            .lock()
            .unwrap()
            .log
            .iter()
            .filter(|l| l.path == path)
            .cloned()
            .collect()
    }

    /// Makes every token it issued so far worthless, as an expiry does.
    pub fn forget_tokens(&self) {
        self.state.lock().unwrap().valid.clear();
    }

    /// Forgets the refresh tokens, as a revocation does.
    pub fn forget_refresh_tokens(&self) {
        self.state.lock().unwrap().refresh.clear();
    }
}

fn serve(stream: TcpStream, opts: &Opts, state: &Mutex<State>, base: &str) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap_or(0);
    let mut parts = line.split_whitespace();
    let (method, target) = (
        parts.next().unwrap_or_default().to_owned(),
        parts.next().unwrap_or_default().to_owned(),
    );
    let (mut length, mut authorization) = (0, None);
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap_or(0),
                "authorization" => authorization = Some(value.trim().to_owned()),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let url = Url::parse(&format!("http://x{target}")).unwrap();
    let mut fields: HashMap<String, String> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let json_body: Value = serde_json::from_slice(&body).unwrap_or_default();
    match json_body.as_object() {
        Some(map) => {
            for (key, value) in map {
                fields.insert(key.clone(), value.to_string());
            }
        }
        None => fields.extend(
            url::form_urlencoded::parse(&body).map(|(k, v)| (k.into_owned(), v.into_owned())),
        ),
    }
    let path = url.path().to_owned();
    state.lock().unwrap().log.push(Logged {
        method: method.clone(),
        path: path.clone(),
        fields: fields.clone(),
        authorization: authorization.clone(),
    });
    let mut out = stream;
    let reply = route(
        opts,
        state,
        base,
        &method,
        &path,
        &fields,
        &json_body,
        authorization.as_deref(),
    );
    let _ = out.write_all(reply.as_bytes());
}

fn reply(status: &str, extra: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[allow(clippy::too_many_arguments)]
fn route(
    opts: &Opts,
    state: &Mutex<State>,
    base: &str,
    method: &str,
    path: &str,
    fields: &HashMap<String, String>,
    json_body: &Value,
    authorization: Option<&str>,
) -> String {
    let resource = match opts.wrong_resource {
        true => "https://elsewhere.example/mcp".to_owned(),
        false => format!("{base}/mcp"),
    };
    let prm = json!({
        "resource": resource,
        "authorization_servers": [base],
        "scopes_supported": ["read", "write"],
    });
    match (method, path) {
        ("GET", "/.well-known/oauth-protected-resource/mcp" | "/prm") => {
            reply("200 OK", "", &prm.to_string())
        }
        ("GET", "/.well-known/oauth-authorization-server") => {
            let mut meta = json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "scopes_supported": ["read", "write", "offline_access"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "client_id_metadata_document_supported": opts.documents,
                "authorization_response_iss_parameter_supported": opts.iss,
            });
            if opts.pkce {
                meta["code_challenge_methods_supported"] = json!(["S256"]);
            }
            if opts.registration {
                meta["registration_endpoint"] = json!(format!("{base}/register"));
            }
            reply("200 OK", "", &meta.to_string())
        }
        ("POST", "/register") => {
            let mut state = state.lock().unwrap();
            state.registrations.push(json_body.clone());
            reply(
                "201 Created",
                "",
                &json!({"client_id": "client-1", "redirect_uris": json_body["redirect_uris"]})
                    .to_string(),
            )
        }
        ("GET", "/authorize") => {
            let mut state = state.lock().unwrap();
            let redirect = fields.get("redirect_uri").cloned().unwrap_or_default();
            state.counter += 1;
            let code = format!("code-{}", state.counter);
            state.codes.insert(
                code.clone(),
                (
                    fields.get("code_challenge").cloned().unwrap_or_default(),
                    redirect.clone(),
                    fields.get("resource").cloned().unwrap_or_default(),
                ),
            );
            let given = fields.get("state").cloned().unwrap_or_default();
            let given = match opts.wrong_state {
                true => format!("{given}-other"),
                false => given,
            };
            let mut location = Url::parse(&redirect).unwrap();
            location
                .query_pairs_mut()
                .append_pair("code", &code)
                .append_pair("state", &given);
            if opts.iss {
                let iss = match opts.wrong_iss {
                    true => "https://evil.example",
                    false => base,
                };
                location.query_pairs_mut().append_pair("iss", iss);
            }
            reply("302 Found", &format!("Location: {location}\r\n"), "{}")
        }
        ("POST", "/token") => {
            let mut state = state.lock().unwrap();
            let grant = fields.get("grant_type").map(String::as_str);
            let bad = |why: &str| reply("400 Bad Request", "", &json!({"error": why}).to_string());
            match grant {
                Some("authorization_code") => {
                    let code = fields.get("code").cloned().unwrap_or_default();
                    let Some((challenge, redirect, wanted)) = state.codes.remove(&code) else {
                        return bad("invalid_grant");
                    };
                    let verifier = fields.get("code_verifier").cloned().unwrap_or_default();
                    if challenge_of(&verifier) != challenge
                        || fields.get("redirect_uri") != Some(&redirect)
                        || fields.get("resource") != Some(&wanted)
                    {
                        return bad("invalid_grant");
                    }
                }
                Some("refresh_token") => {
                    let given = fields.get("refresh_token").cloned().unwrap_or_default();
                    if opts.refuse_refresh || !state.refresh.remove(&given) {
                        return bad("invalid_grant");
                    }
                    if fields.get("resource").is_none() {
                        return bad("invalid_request");
                    }
                }
                _ => return bad("unsupported_grant_type"),
            }
            state.counter += 1;
            let (access, refresh) = (
                format!("access-{}", state.counter),
                format!("refresh-{}", state.counter),
            );
            state.valid.insert(access.clone());
            state.refresh.insert(refresh.clone());
            reply(
                "200 OK",
                "",
                &json!({"access_token": access, "token_type": "Bearer",
                    "refresh_token": refresh, "expires_in": opts.expires_in})
                .to_string(),
            )
        }
        ("POST", "/mcp") => {
            let allowed = authorization
                .and_then(|a| a.strip_prefix("Bearer "))
                .is_some_and(|token| state.lock().unwrap().valid.contains(token));
            if !allowed {
                let header = match opts.header {
                    true => format!(
                        "WWW-Authenticate: Bearer resource_metadata=\"{base}/prm\", scope=\"read write\"\r\n"
                    ),
                    false => "WWW-Authenticate: Bearer\r\n".to_owned(),
                };
                return reply("401 Unauthorized", &header, "");
            }
            let id = json_body["id"].clone();
            let result = match json_body["method"].as_str().unwrap_or_default() {
                "notifications/initialized" => {
                    return "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_owned();
                }
                "initialize" => json!({"protocolVersion": "2025-11-25", "capabilities": {},
                    "serverInfo": {"name": "fake", "version": "0"}}),
                "tools/list" => {
                    json!({"tools": [tool("list_issues", json!({"readOnlyHint": true}))]})
                }
                _ => json!({"content": [{"type": "text", "text": "ok"}]}),
            };
            reply(
                "200 OK",
                "",
                &json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
            )
        }
        _ => reply("404 Not Found", "", "{}"),
    }
}
