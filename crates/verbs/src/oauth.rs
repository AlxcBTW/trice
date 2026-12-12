//! Browser sign-in for remote MCP servers (ADR 0027), following the MCP
//! authorization specification (revisions 2025-11-25 and 2026-07-28):
//! protected resource metadata (RFC 9728), authorization server metadata
//! (RFC 8414 and OpenID Connect discovery), a client ID from a client ID
//! metadata document or dynamic registration (RFC 7591), the
//! authorization code flow with PKCE `S256`, resource indicators (RFC
//! 8707), issuer identification (RFC 9207) and token refresh.
//!
//! Tokens are only ever handed to a [`Store`]; they appear in no error,
//! no log and no file of this module.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::cut;
use crate::mcp::Auth;

/// How long one request to a metadata, registration or token endpoint may take.
const REQUEST: Duration = Duration::from_secs(20);

/// The most a metadata or token answer may hold.
const ANSWER: u64 = 1 << 20;

/// A token is renewed this long before it runs out.
const SKEW_MS: i64 = 30_000;

/// How much of an authorization server's own words reach an error.
const COMPLAINT: usize = 200;

/// What starts a kept sign-in in the keychain, so a token the user typed
/// is told from one Trice got.
const KEPT: &str = "oauth1:";

/// What the sign-in needs from the outside.
pub struct Settings<'a> {
    /// What the server shows the user as the client's name.
    pub client_name: &'a str,
    /// The address of Trice's client ID metadata document, if it has one:
    /// used when the authorization server accepts those.
    pub metadata_url: Option<&'a str>,
    /// Opens a page in the user's browser.
    pub open: &'a dyn Fn(&str) -> Result<(), String>,
    /// How long to wait for the user to sign in.
    pub wait: Duration,
}

/// What the keychain keeps of a sign-in: all of it secret.
#[derive(Clone, Serialize, Deserialize)]
pub struct Tokens {
    /// The MCP server's canonical address, the `resource`.
    pub resource: String,
    /// The authorization server's issuer.
    pub issuer: String,
    /// Where tokens are asked for.
    pub token_endpoint: String,
    /// What the authorization server knows Trice as.
    pub client_id: String,
    /// The client's secret, if registration gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// The token sent to the server.
    pub access_token: String,
    /// What renews it, if the server gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// When the access token runs out, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the tokens.
        f.debug_struct("Tokens")
            .field("resource", &self.resource)
            .finish_non_exhaustive()
    }
}

impl Tokens {
    /// As the keychain keeps it.
    pub fn to_kept(&self) -> String {
        format!("{KEPT}{}", serde_json::to_string(self).unwrap_or_default())
    }

    /// From what the keychain kept, if that is a sign-in and not a token
    /// the user typed.
    pub fn from_kept(kept: &str) -> Option<Self> {
        serde_json::from_str(kept.strip_prefix(KEPT)?).ok()
    }

    fn expired(&self) -> bool {
        self.expires_ms.is_some_and(|at| now_ms() + SKEW_MS >= at)
    }
}

fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

/// Where a sign-in is kept: the system keychain, or memory in tests.
pub trait Store: Send + Sync {
    /// What was kept.
    fn load(&self) -> Option<String>;
    /// Keeps `value`, replacing what was there.
    fn save(&self, value: &str) -> Result<(), String>;
}

// ---- the web -------------------------------------------------------------

struct Web {
    agent: ureq::Agent,
}

impl Web {
    fn new() -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .https_only(false)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(REQUEST))
                .build()
                .into(),
        }
    }

    /// The JSON at `url`, if it answers 200 with some.
    fn get_json(&self, url: &str) -> Result<Value, String> {
        let url = allowed(url)?;
        let mut response = self
            .agent
            .get(url.as_str())
            .header("Accept", "application/json")
            .call()
            .map_err(|e| format!("{} could not be reached: {e}", host(&url)))?;
        if response.status().as_u16() != 200 {
            return Err(format!(
                "{} answered {}",
                host(&url),
                response.status().as_u16()
            ));
        }
        read_json(&mut response, &url)
    }

    /// Posts a form; the status and the JSON answer, if it is some.
    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<(u16, Value), String> {
        let url = allowed(url)?;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let mut response = self
            .agent
            .post(url.as_str())
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .send(body)
            .map_err(|e| format!("{} could not be reached: {e}", host(&url)))?;
        let status = response.status().as_u16();
        Ok((
            status,
            read_json(&mut response, &url).unwrap_or(Value::Null),
        ))
    }

    fn post_json(&self, url: &str, body: &Value) -> Result<(u16, Value), String> {
        let url = allowed(url)?;
        let mut response = self
            .agent
            .post(url.as_str())
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send(body.to_string())
            .map_err(|e| format!("{} could not be reached: {e}", host(&url)))?;
        let status = response.status().as_u16();
        Ok((
            status,
            read_json(&mut response, &url).unwrap_or(Value::Null),
        ))
    }
}

fn read_json(response: &mut ureq::http::Response<ureq::Body>, url: &Url) -> Result<Value, String> {
    let text = response
        .body_mut()
        .with_config()
        .limit(ANSWER)
        .read_to_string()
        .map_err(|e| format!("{} sent something unreadable: {e}", host(url)))?;
    serde_json::from_str(&text).map_err(|_| format!("{} sent something unreadable.", host(url)))
}

fn host(url: &Url) -> String {
    url.host_str().unwrap_or("the server").to_owned()
}

/// `text` as an address Trice may reach: https, or http to this computer;
/// no user or password; no fragment.
fn allowed(text: &str) -> Result<Url, String> {
    let url = Url::parse(text).map_err(|_| format!("{text:?} is not an address."))?;
    let here = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    let fine = match url.scheme() {
        "https" => true,
        "http" => here,
        _ => false,
    };
    if !fine || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(format!(
            "{} is not an address Trice reaches (https only).",
            url.host_str().unwrap_or("the address")
        ));
    }
    if url.fragment().is_some() {
        return Err("An address with a fragment is not used.".into());
    }
    Ok(url)
}

/// What an authorization server said went wrong, cut and without
/// anything that looks like a secret field.
fn complaint(body: &Value) -> String {
    let error = body.get("error").and_then(Value::as_str).unwrap_or("");
    let said = body
        .get("error_description")
        .and_then(Value::as_str)
        .unwrap_or("");
    match (error.is_empty(), said.is_empty()) {
        (true, _) => String::new(),
        (false, true) => format!(": {}", cut(error, COMPLAINT)),
        (false, false) => format!(": {} ({})", cut(error, COMPLAINT), cut(said, COMPLAINT)),
    }
}

// ---- discovery -----------------------------------------------------------

/// What a `WWW-Authenticate` challenge tells.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Challenge {
    /// Where the protected resource metadata is.
    pub resource_metadata: Option<String>,
    /// The scopes the request needs.
    pub scope: Option<String>,
}

/// Reads `resource_metadata` and `scope` out of a `WWW-Authenticate`
/// header (RFC 9728 section 5.1, RFC 6750 section 3).
pub fn parse_challenge(header: &str) -> Challenge {
    let mut found = Challenge::default();
    let bytes = header.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // A parameter name: letters, digits, `_` or `-`, then `=`.
        let start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-'))
        {
            i += 1;
        }
        if i == start || bytes.get(i) != Some(&b'=') {
            i = start + (i - start).max(1);
            continue;
        }
        let name = header[start..i].to_ascii_lowercase();
        i += 1;
        let value = if bytes.get(i) == Some(&b'"') {
            i += 1;
            let mut value = String::new();
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 1;
                }
                value.push(bytes[i] as char);
                i += 1;
            }
            i += 1;
            value
        } else {
            let from = i;
            while i < bytes.len() && !matches!(bytes[i], b',' | b' ') {
                i += 1;
            }
            header[from..i].to_owned()
        };
        match name.as_str() {
            "resource_metadata" if found.resource_metadata.is_none() => {
                found.resource_metadata = Some(value);
            }
            "scope" if found.scope.is_none() => found.scope = Some(value),
            _ => {}
        }
    }
    found
}

/// What discovery found out about the server and its authorization server.
#[derive(Debug, Clone)]
pub struct Found {
    /// The canonical address of the MCP server, the `resource`.
    pub resource: String,
    /// The authorization server's issuer.
    pub issuer: String,
    /// Where the user signs in.
    pub authorization_endpoint: String,
    /// Where tokens are asked for.
    pub token_endpoint: String,
    /// Where clients register, if they may.
    pub registration_endpoint: Option<String>,
    /// Whether client ID metadata documents are accepted.
    pub metadata_documents: bool,
    /// Whether the authorization response carries `iss` for sure.
    pub iss_supported: bool,
    /// The scopes to ask for, if any.
    pub scope: Option<String>,
    /// Whether the authorization server lists `offline_access`, which
    /// asks for a refresh token.
    pub offline_access: bool,
}

/// The server's canonical address: no trailing slash, no query.
fn canonical(url: &Url) -> String {
    let mut origin = url.origin().ascii_serialization();
    origin.push_str(url.path().trim_end_matches('/'));
    origin
}

/// Finds the authorization server of the MCP server at `server_url`,
/// from its challenge or its well-known address.
pub fn discover(server_url: &str, challenge: &str) -> Result<Found, String> {
    let web = Web::new();
    let server = allowed(server_url)?;
    let resource = canonical(&server);
    let challenge = parse_challenge(challenge);
    let mut candidates = Vec::new();
    match &challenge.resource_metadata {
        Some(url) => candidates.push(url.clone()),
        None => {
            let origin = server.origin().ascii_serialization();
            let path = server.path().trim_end_matches('/');
            if !path.is_empty() {
                candidates.push(format!(
                    "{origin}/.well-known/oauth-protected-resource{path}"
                ));
            }
            candidates.push(format!("{origin}/.well-known/oauth-protected-resource"));
        }
    }
    let mut metadata = None;
    for url in &candidates {
        if let Ok(found) = web.get_json(url) {
            metadata = Some(found);
            break;
        }
    }
    let host = host(&server);
    let metadata = metadata.ok_or_else(|| {
        format!(
            "{host} wants a sign-in but does not say how: it has no protected resource metadata."
        )
    })?;
    let said = metadata
        .get("resource")
        .and_then(Value::as_str)
        .map(|said| said.trim_end_matches('/'));
    if said != Some(resource.as_str()) {
        return Err(format!(
            "{host} describes itself as another resource than the one asked, so Trice does not sign in."
        ));
    }
    let servers: Vec<&str> = metadata
        .get("authorization_servers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if servers.is_empty() {
        return Err(format!("{host} names no authorization server."));
    }
    let mut last = String::new();
    for issuer in servers {
        match server_metadata(&web, issuer) {
            Ok(mut found) => {
                found.resource = resource;
                found.scope = challenge.scope.clone().or_else(|| {
                    let all: Vec<&str> = metadata
                        .get("scopes_supported")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    (!all.is_empty()).then(|| all.join(" "))
                });
                return Ok(found);
            }
            Err(why) => last = why,
        }
    }
    Err(last)
}

/// The metadata of the authorization server `issuer`, from the well-known
/// addresses in the order the specification gives.
fn server_metadata(web: &Web, issuer: &str) -> Result<Found, String> {
    let url = allowed(issuer)?;
    let origin = url.origin().ascii_serialization();
    let path = url.path().trim_end_matches('/');
    let candidates = match path.is_empty() {
        true => vec![
            format!("{origin}/.well-known/oauth-authorization-server"),
            format!("{origin}/.well-known/openid-configuration"),
        ],
        false => vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ],
    };
    let host = host(&url);
    for candidate in candidates {
        let Ok(meta) = web.get_json(&candidate) else {
            continue;
        };
        // The issuer in the document must be the one asked about.
        if meta.get("issuer").and_then(Value::as_str) != Some(issuer) {
            continue;
        }
        let text = |key: &str| meta.get(key).and_then(Value::as_str).map(str::to_owned);
        let methods = meta
            .get("code_challenge_methods_supported")
            .and_then(Value::as_array);
        if !methods.is_some_and(|m| m.iter().any(|m| m.as_str() == Some("S256"))) {
            return Err(format!(
                "{host} does not say it supports PKCE with S256, so Trice does not sign in."
            ));
        }
        let (Some(authorization_endpoint), Some(token_endpoint)) =
            (text("authorization_endpoint"), text("token_endpoint"))
        else {
            continue;
        };
        allowed(&authorization_endpoint)?;
        allowed(&token_endpoint)?;
        let registration_endpoint = text("registration_endpoint");
        if let Some(endpoint) = &registration_endpoint {
            allowed(endpoint)?;
        }
        return Ok(Found {
            resource: String::new(),
            issuer: issuer.to_owned(),
            authorization_endpoint,
            token_endpoint,
            registration_endpoint,
            metadata_documents: meta
                .get("client_id_metadata_document_supported")
                .and_then(Value::as_bool)
                == Some(true),
            iss_supported: meta
                .get("authorization_response_iss_parameter_supported")
                .and_then(Value::as_bool)
                == Some(true),
            scope: None,
            offline_access: meta
                .get("scopes_supported")
                .and_then(Value::as_array)
                .is_some_and(|all| all.iter().any(|s| s.as_str() == Some("offline_access"))),
        });
    }
    Err(format!("{host} has no authorization server metadata."))
}

// ---- registration --------------------------------------------------------

struct Client {
    id: String,
    secret: Option<String>,
}

/// The client ID to use: Trice's metadata document if the server takes
/// those and Trice has one, else a dynamic registration.
fn register(
    web: &Web,
    found: &Found,
    settings: &Settings,
    redirect: &str,
) -> Result<Client, String> {
    if found.metadata_documents
        && let Some(url) = settings.metadata_url
    {
        return Ok(Client {
            id: url.to_owned(),
            secret: None,
        });
    }
    let host = host(&allowed(&found.issuer)?);
    let Some(endpoint) = &found.registration_endpoint else {
        return Err(format!(
            "{host} takes no client IDs that Trice can get on its own: it offers neither \
             client ID metadata documents nor registration."
        ));
    };
    let body = json!({
        "client_name": settings.client_name,
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    let (status, answer) = web.post_json(endpoint, &body)?;
    let id = answer.get("client_id").and_then(Value::as_str);
    match (status, id) {
        (200 | 201, Some(id)) => Ok(Client {
            id: id.to_owned(),
            secret: answer
                .get("client_secret")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        _ => Err(format!(
            "{host} refused to register Trice ({status}){}.",
            complaint(&answer)
        )),
    }
}

// ---- the sign-in ---------------------------------------------------------

fn random(bytes: usize) -> Result<String, String> {
    let mut buffer = vec![0; bytes];
    getrandom::fill(&mut buffer).map_err(|e| format!("no randomness for the sign-in: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// The PKCE challenge of a verifier: `BASE64URL(SHA256(verifier))`.
fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Signs in to the MCP server at `server_url` through the user's
/// browser, after the server answered 401 with `challenge`.
pub fn sign_in(server_url: &str, challenge: &str, settings: &Settings) -> Result<Tokens, String> {
    let found = discover(server_url, challenge)?;
    let web = Web::new();
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Trice cannot listen for the sign-in on this computer: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let client = register(&web, &found, settings, &redirect)?;
    let verifier = random(32)?;
    let state = random(16)?;
    let mut address = Url::parse(&found.authorization_endpoint).map_err(|e| e.to_string())?;
    {
        let mut query = address.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge_of(&verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &found.resource);
        let mut scope = found.scope.clone().unwrap_or_default();
        if found.offline_access && !scope.split(" ").any(|s| s == "offline_access") {
            scope = format!("{scope} offline_access").trim().to_owned();
        }
        if !scope.is_empty() {
            query.append_pair("scope", &scope);
        }
    }
    (settings.open)(address.as_str()).map_err(|why| {
        format!("Trice could not open your browser ({why}). Nothing was signed in.")
    })?;
    let code = await_redirect(&listener, settings.wait, &state, &found)?;
    let mut fields = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("client_id", client.id.as_str()),
        ("code_verifier", verifier.as_str()),
        ("resource", found.resource.as_str()),
    ];
    if let Some(secret) = &client.secret {
        fields.push(("client_secret", secret));
    }
    let (status, answer) = web.post_form(&found.token_endpoint, &fields)?;
    let host = host(&allowed(&found.issuer)?);
    if status != 200 {
        return Err(format!(
            "{host} did not give a token ({status}){}.",
            complaint(&answer)
        ));
    }
    let mut tokens = Tokens {
        resource: found.resource,
        issuer: found.issuer,
        token_endpoint: found.token_endpoint,
        client_id: client.id,
        client_secret: client.secret,
        access_token: String::new(),
        refresh_token: None,
        expires_ms: None,
    };
    take_tokens(&mut tokens, &answer, &host)?;
    Ok(tokens)
}

/// Puts what a token endpoint answered into `tokens`.
fn take_tokens(tokens: &mut Tokens, answer: &Value, host: &str) -> Result<(), String> {
    let access = answer
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| format!("{host} answered without a token."))?;
    if let Some(kind) = answer.get("token_type").and_then(Value::as_str)
        && !kind.eq_ignore_ascii_case("bearer")
    {
        return Err(format!("{host} gave a token of a kind Trice does not use."));
    }
    access.clone_into(&mut tokens.access_token);
    if let Some(refresh) = answer
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
    {
        tokens.refresh_token = Some(refresh.to_owned());
    }
    tokens.expires_ms = answer
        .get("expires_in")
        .and_then(|seconds| {
            seconds
                .as_i64()
                .or_else(|| seconds.as_str().and_then(|s| s.parse().ok()))
        })
        .map(|seconds| now_ms() + seconds.saturating_mul(1000));
    Ok(())
}

/// Waits for the browser to come back to the loopback address and
/// returns the authorization code, after checking `state` and, where the
/// server sends it, the issuer.
fn await_redirect(
    listener: &TcpListener,
    wait: Duration,
    state: &str,
    found: &Found,
) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let until = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = answer_redirect(stream, state, found) {
                    return result;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= until {
                    return Err(
                        "The sign-in was not finished in time, so nothing was signed in. \
                         Run the command again to try again."
                            .into(),
                    );
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("The sign-in could not be received: {e}")),
        }
    }
}

/// One connection to the loopback address: `None` if it was not the
/// redirect (a favicon, a probe), else what the redirect came to.
fn answer_redirect(
    mut stream: TcpStream,
    state: &str,
    found: &Found,
) -> Option<Result<String, String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut head = Vec::new();
    let mut chunk = [0; 1024];
    while head.len() < 8192 && !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
        }
    }
    let text = String::from_utf8_lossy(&head);
    let target = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|rest| rest.split(' ').next())
        .unwrap_or_default();
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        page(&mut stream, 400, "This is not a sign-in answer.");
        return None;
    };
    if url.path() != "/callback" {
        page(&mut stream, 404, "Nothing here.");
        return None;
    }
    let get = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if get("state").as_deref() != Some(state) {
        page(
            &mut stream,
            400,
            "This answer does not belong to the sign-in Trice started. Nothing was signed in.",
        );
        return Some(Err(
            "The answer to the sign-in did not belong to the sign-in Trice started (its state \
             did not match), so it was thrown away and nothing was signed in."
                .into(),
        ));
    }
    // RFC 9207: an issuer that is present must be the one expected, and
    // one that is promised must be there, before anything else is read.
    let issuer = get("iss");
    let wrong = match &issuer {
        Some(iss) => iss != &found.issuer,
        None => found.iss_supported,
    };
    if wrong {
        page(
            &mut stream,
            400,
            "The answer came from another authorization server. Nothing was signed in.",
        );
        return Some(Err(
            "The answer to the sign-in came from another authorization server than the one \
             Trice asked, so it was thrown away and nothing was signed in."
                .into(),
        ));
    }
    if let Some(error) = get("error") {
        page(
            &mut stream,
            200,
            "The sign-in was not completed. You can close this tab.",
        );
        let error: String = error
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' '))
            .take(60)
            .collect();
        return Some(Err(format!(
            "The sign-in was not completed ({error}). Nothing was signed in."
        )));
    }
    match get("code").filter(|code| !code.is_empty()) {
        Some(code) => {
            page(
                &mut stream,
                200,
                "Signed in. You can close this tab and go back to Trice.",
            );
            Some(Ok(code))
        }
        None => {
            page(&mut stream, 400, "The answer held no code.");
            Some(Err("The answer to the sign-in held no code.".into()))
        }
    }
}

fn page(stream: &mut TcpStream, status: u16, words: &str) {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Bad Request",
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Trice</title>\
         <body style=\"font:16px system-ui;margin:3em\"><p>{words}</p></body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

// ---- a kept sign-in ------------------------------------------------------

/// A sign-in that is kept and kept fresh: the [`Auth`] of a server.
pub struct Signed {
    name: String,
    store: Arc<dyn Store>,
    tokens: Mutex<Tokens>,
    web: Web,
}

impl Signed {
    /// The sign-in `store` keeps for the server called `name`, if it
    /// keeps one.
    pub fn open(name: &str, store: Arc<dyn Store>) -> Option<Self> {
        let tokens = Tokens::from_kept(&store.load()?)?;
        Some(Self {
            name: name.to_owned(),
            store,
            tokens: Mutex::new(tokens),
            web: Web::new(),
        })
    }

    fn ended(&self, tokens: &Tokens) -> String {
        format!(
            "The sign-in to {} has ended. Run trice add {} {} again to sign in.",
            self.name, tokens.resource, self.name
        )
    }

    /// Gets a new access token with the refresh token and keeps it.
    fn renew(&self, tokens: &mut Tokens) -> Result<String, String> {
        let Some(refresh) = tokens.refresh_token.clone() else {
            return Err(self.ended(tokens));
        };
        let mut fields = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", tokens.client_id.as_str()),
            ("resource", tokens.resource.as_str()),
        ];
        if let Some(secret) = &tokens.client_secret {
            fields.push(("client_secret", secret));
        }
        let (status, answer) = self
            .web
            .post_form(&tokens.token_endpoint, &fields)
            .map_err(|why| {
                format!(
                    "The sign-in to {} could not be renewed ({why}). Try again later.",
                    self.name
                )
            })?;
        match status {
            200 => {
                take_tokens(tokens, &answer, &self.name)?;
                let _ = self.store.save(&tokens.to_kept());
                Ok(tokens.access_token.clone())
            }
            400 | 401 | 403 => Err(self.ended(tokens)),
            _ => Err(format!(
                "The sign-in to {} could not be renewed ({status}). Try again later.",
                self.name
            )),
        }
    }
}

impl Auth for Signed {
    fn token(&self) -> Option<String> {
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        if tokens.expired() && tokens.refresh_token.is_some() {
            // A failure shows when the server refuses the old token.
            let _ = self.renew(&mut tokens);
        }
        Some(tokens.access_token.clone())
    }

    fn refresh(&self) -> Result<String, String> {
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        self.renew(&mut tokens)
    }
}

#[cfg(test)]
mod tests;
