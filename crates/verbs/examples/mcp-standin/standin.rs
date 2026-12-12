//! The stand-in MCP server: tools named like those of a real service, a
//! little state seeded from a file, and a record of every call.
//!
//! It is shared by the example binary and by the tests of `trice-verbs`
//! (which include this file), so everything here is plain `std` and
//! `serde_json`.

#![allow(dead_code, missing_docs)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

use serde_json::{Value, json};

/// The services it can stand in for.
pub const SERVICES: [&str; 5] = ["linear", "stripe", "github", "atlassian", "zapier"];

/// How much a tool may do, which becomes its hints.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    Write,
    Destroy,
}

struct Def {
    name: &'static str,
    does: &'static str,
    kind: Kind,
    /// Input fields, as (name, JSON type).
    fields: &'static [(&'static str, &'static str)],
    required: &'static [&'static str],
}

const fn def(
    name: &'static str,
    does: &'static str,
    kind: Kind,
    fields: &'static [(&'static str, &'static str)],
    required: &'static [&'static str],
) -> Def {
    Def {
        name,
        does,
        kind,
        fields,
        required,
    }
}

use Kind::{Destroy, Read, Write};

const LINEAR: &[Def] = &[
    def(
        "list_issues",
        "List issues, filtered by assignee, team, state or a search text.",
        Read,
        &[
            ("query", "string"),
            ("team", "string"),
            ("assignee", "string"),
            ("state", "string"),
            ("limit", "number"),
        ],
        &[],
    ),
    def(
        "get_issue",
        "Get one issue by its id, such as ENG-1.",
        Read,
        &[("id", "string")],
        &["id"],
    ),
    def(
        "save_issue",
        "Create an issue (title and team are needed), or update the one named by id.",
        Write,
        &[
            ("id", "string"),
            ("title", "string"),
            ("team", "string"),
            ("description", "string"),
            ("assignee", "string"),
            ("state", "string"),
            ("priority", "number"),
        ],
        &[],
    ),
    def(
        "list_comments",
        "List the comments of an issue.",
        Read,
        &[("issueId", "string")],
        &["issueId"],
    ),
    def(
        "save_comment",
        "Create a comment on an issue (issueId and body), or update the one named by id.",
        Write,
        &[("id", "string"), ("issueId", "string"), ("body", "string")],
        &[],
    ),
    def(
        "delete_comment",
        "Delete a comment.",
        Destroy,
        &[("id", "string")],
        &["id"],
    ),
    def("list_teams", "List the teams.", Read, &[], &[]),
    def("list_users", "List the users.", Read, &[], &[]),
    def(
        "list_issue_statuses",
        "List the workflow states of a team.",
        Read,
        &[("team", "string")],
        &["team"],
    ),
    def("list_projects", "List the projects.", Read, &[], &[]),
    def(
        "search_documentation",
        "Search Linear's documentation.",
        Read,
        &[("query", "string")],
        &["query"],
    ),
];

const STRIPE: &[Def] = &[
    def(
        "stripe_api_search",
        "Search the Stripe API methods this server supports by keyword.",
        Read,
        &[("query", "string")],
        &["query"],
    ),
    def(
        "stripe_api_details",
        "Describe one API method and its parameters.",
        Read,
        &[("method", "string")],
        &["method"],
    ),
    def(
        "stripe_api_read",
        "Call a read method of the Stripe API, such as 'List all customers'.",
        Read,
        &[("method", "string"), ("params", "object")],
        &["method"],
    ),
    def(
        "stripe_api_write",
        "Call a write method of the Stripe API, such as 'Create a customer'.",
        Destroy,
        &[("method", "string"), ("params", "object")],
        &["method"],
    ),
    def(
        "get_stripe_account_info",
        "Get the account the key belongs to.",
        Read,
        &[],
        &[],
    ),
    def(
        "search_stripe_documentation",
        "Search Stripe's documentation.",
        Read,
        &[("question", "string")],
        &["question"],
    ),
];

const GITHUB: &[Def] = &[
    def(
        "issue_read",
        "Read an issue (method get) or its comments (method get_comments).",
        Read,
        &[
            ("method", "string"),
            ("owner", "string"),
            ("repo", "string"),
            ("issue_number", "number"),
        ],
        &["method", "owner", "repo", "issue_number"],
    ),
    def(
        "list_issues",
        "List the issues of a repository.",
        Read,
        &[("owner", "string"), ("repo", "string"), ("state", "string")],
        &["owner", "repo"],
    ),
    def(
        "search_issues",
        "Search issues by a text.",
        Read,
        &[("query", "string")],
        &["query"],
    ),
    def(
        "issue_write",
        "Create (method create) or update (method update) an issue.",
        Write,
        &[
            ("method", "string"),
            ("owner", "string"),
            ("repo", "string"),
            ("issue_number", "number"),
            ("title", "string"),
            ("body", "string"),
            ("state", "string"),
            ("labels", "array"),
            ("assignees", "array"),
        ],
        &["method", "owner", "repo"],
    ),
    def(
        "add_issue_comment",
        "Comment on an issue.",
        Write,
        &[
            ("owner", "string"),
            ("repo", "string"),
            ("issue_number", "number"),
            ("body", "string"),
        ],
        &["owner", "repo", "issue_number", "body"],
    ),
    def(
        "create_pull_request",
        "Open a pull request.",
        Write,
        &[
            ("owner", "string"),
            ("repo", "string"),
            ("title", "string"),
            ("head", "string"),
            ("base", "string"),
            ("body", "string"),
        ],
        &["owner", "repo", "title", "head", "base"],
    ),
    def(
        "list_pull_requests",
        "List the pull requests of a repository.",
        Read,
        &[("owner", "string"), ("repo", "string"), ("state", "string")],
        &["owner", "repo"],
    ),
    def(
        "pull_request_read",
        "Read a pull request (method get).",
        Read,
        &[
            ("method", "string"),
            ("owner", "string"),
            ("repo", "string"),
            ("pullNumber", "number"),
        ],
        &["method", "owner", "repo", "pullNumber"],
    ),
    def(
        "merge_pull_request",
        "Merge a pull request.",
        Destroy,
        &[
            ("owner", "string"),
            ("repo", "string"),
            ("pullNumber", "number"),
            ("merge_method", "string"),
        ],
        &["owner", "repo", "pullNumber"],
    ),
    def(
        "get_file_contents",
        "Get a file of a repository.",
        Read,
        &[("owner", "string"), ("repo", "string"), ("path", "string")],
        &["owner", "repo", "path"],
    ),
    def(
        "create_or_update_file",
        "Create or replace a file.",
        Destroy,
        &[
            ("owner", "string"),
            ("repo", "string"),
            ("path", "string"),
            ("content", "string"),
            ("message", "string"),
            ("branch", "string"),
        ],
        &["owner", "repo", "path", "content", "message", "branch"],
    ),
    def(
        "create_branch",
        "Create a branch.",
        Write,
        &[
            ("owner", "string"),
            ("repo", "string"),
            ("branch", "string"),
        ],
        &["owner", "repo", "branch"],
    ),
    def(
        "search_repositories",
        "Search repositories by name.",
        Read,
        &[("query", "string")],
        &["query"],
    ),
];

const ATLASSIAN: &[Def] = &[
    def(
        "atlassianUserInfo",
        "Get the signed-in user.",
        Read,
        &[],
        &[],
    ),
    def(
        "getAccessibleAtlassianResources",
        "List the sites the user can reach.",
        Read,
        &[],
        &[],
    ),
    def(
        "listJiraProjects",
        "List Jira projects.",
        Read,
        &[("cloudId", "string")],
        &[],
    ),
    def(
        "getJiraIssue",
        "Get a Jira issue by key.",
        Read,
        &[("cloudId", "string"), ("issueIdOrKey", "string")],
        &["issueIdOrKey"],
    ),
    def(
        "searchJiraIssuesUsingJql",
        "Search Jira issues with JQL (only text ~ \"...\", project = X and status = Y are understood).",
        Read,
        &[("cloudId", "string"), ("jql", "string")],
        &["jql"],
    ),
    def(
        "createJiraIssue",
        "Create a Jira issue.",
        Write,
        &[
            ("cloudId", "string"),
            ("projectKey", "string"),
            ("issueTypeName", "string"),
            ("summary", "string"),
            ("description", "string"),
        ],
        &["projectKey", "issueTypeName", "summary"],
    ),
    def(
        "editJiraIssue",
        "Edit fields of a Jira issue.",
        Write,
        &[
            ("cloudId", "string"),
            ("issueIdOrKey", "string"),
            ("fields", "object"),
        ],
        &["issueIdOrKey", "fields"],
    ),
    def(
        "transitionJiraIssue",
        "Move a Jira issue to another status.",
        Write,
        &[
            ("cloudId", "string"),
            ("issueIdOrKey", "string"),
            ("status", "string"),
        ],
        &["issueIdOrKey", "status"],
    ),
    def(
        "addOrEditJiraIssueComment",
        "Comment on a Jira issue.",
        Write,
        &[
            ("cloudId", "string"),
            ("issueIdOrKey", "string"),
            ("commentBody", "string"),
        ],
        &["issueIdOrKey", "commentBody"],
    ),
    def(
        "deleteJiraIssue",
        "Delete a Jira issue.",
        Destroy,
        &[("cloudId", "string"), ("issueIdOrKey", "string")],
        &["issueIdOrKey"],
    ),
    def(
        "listConfluenceSpaces",
        "List Confluence spaces.",
        Read,
        &[("cloudId", "string")],
        &[],
    ),
    def(
        "searchConfluence",
        "Search Confluence pages by text.",
        Read,
        &[("cloudId", "string"), ("query", "string")],
        &["query"],
    ),
    def(
        "getConfluenceContent",
        "Get a Confluence page by id.",
        Read,
        &[("cloudId", "string"), ("contentId", "string")],
        &["contentId"],
    ),
    def(
        "createConfluenceContent",
        "Create a Confluence page.",
        Write,
        &[
            ("cloudId", "string"),
            ("spaceKey", "string"),
            ("title", "string"),
            ("body", "string"),
        ],
        &["spaceKey", "title", "body"],
    ),
    def(
        "updateConfluenceContent",
        "Replace the title and body of a Confluence page.",
        Write,
        &[
            ("cloudId", "string"),
            ("contentId", "string"),
            ("title", "string"),
            ("body", "string"),
        ],
        &["contentId"],
    ),
];

const ZAPIER: &[Def] = &[
    def(
        "hubspot_create_contact",
        "HubSpot: create a contact.",
        Write,
        &[
            ("email", "string"),
            ("firstname", "string"),
            ("lastname", "string"),
            ("company", "string"),
        ],
        &["email"],
    ),
    def(
        "hubspot_find_contact",
        "HubSpot: find contacts by email or a text.",
        Read,
        &[("email", "string"), ("query", "string")],
        &[],
    ),
    def(
        "hubspot_update_contact",
        "HubSpot: update the contact with this id or email.",
        Write,
        &[
            ("id", "string"),
            ("email", "string"),
            ("firstname", "string"),
            ("lastname", "string"),
            ("company", "string"),
        ],
        &[],
    ),
    def(
        "hubspot_create_company",
        "HubSpot: create a company.",
        Write,
        &[("name", "string"), ("domain", "string")],
        &["name"],
    ),
    def(
        "hubspot_find_company",
        "HubSpot: find companies by name.",
        Read,
        &[("name", "string")],
        &[],
    ),
    def(
        "hubspot_create_deal",
        "HubSpot: create a deal.",
        Write,
        &[
            ("dealname", "string"),
            ("amount", "number"),
            ("contact", "string"),
        ],
        &["dealname"],
    ),
    def(
        "hubspot_find_deal",
        "HubSpot: find deals by name.",
        Read,
        &[("dealname", "string")],
        &[],
    ),
];

fn defs(service: &str) -> &'static [Def] {
    match service {
        "linear" => LINEAR,
        "stripe" => STRIPE,
        "github" => GITHUB,
        "atlassian" => ATLASSIAN,
        _ => ZAPIER,
    }
}

/// The tools as `tools/list` gives them. The hints are the stand-in's
/// own choice (vendors do not publish theirs): a read is read-only, a
/// change says it destroys nothing, what may overwrite or send money
/// says it destroys.
pub fn tools(service: &str) -> Vec<Value> {
    defs(service)
        .iter()
        .map(|d| {
            let properties: serde_json::Map<String, Value> = d
                .fields
                .iter()
                .map(|(name, kind)| ((*name).to_owned(), json!({"type": kind})))
                .collect();
            let hints = match d.kind {
                Kind::Read => json!({"readOnlyHint": true}),
                Kind::Write => json!({"readOnlyHint": false, "destructiveHint": false}),
                Kind::Destroy => json!({"readOnlyHint": false, "destructiveHint": true}),
            };
            json!({
                "name": d.name,
                "description": d.does,
                "inputSchema": {"type": "object", "properties": properties, "required": d.required},
                "annotations": hints,
            })
        })
        .collect()
}

/// What each service starts with when no state file is given.
pub fn seed(service: &str) -> Value {
    match service {
        "linear" => json!({
            "teams": [{"id": "team-eng", "name": "Engineering", "key": "ENG"}],
            "users": [{"id": "user-1", "name": "Alex Rivera", "email": "alex@example.com"}],
            "projects": [{"id": "proj-1", "name": "Launch"}],
            "statuses": ["Backlog", "Todo", "In Progress", "Done", "Canceled"],
            "issues": [
                {"id": "ENG-1", "title": "Login fails on Safari", "description": "Users cannot log in.", "state": "Todo", "assignee": "Alex Rivera", "team": "Engineering", "priority": 2},
                {"id": "ENG-2", "title": "Update the pricing page", "description": "", "state": "In Progress", "assignee": "Alex Rivera", "team": "Engineering", "priority": 3}
            ],
            "comments": [],
        }),
        "stripe" => json!({
            "customers": [{"id": "cus_1", "name": "Acme GmbH", "email": "billing@acme.example"}],
            "payment_intents": [
                {"id": "pi_1", "amount": 4900, "currency": "eur", "status": "succeeded", "customer": "cus_1"},
                {"id": "pi_2", "amount": 12000, "currency": "eur", "status": "succeeded", "customer": "cus_1"}
            ],
            "charges": [{"id": "ch_1", "amount": 4900, "currency": "eur", "payment_intent": "pi_1"}],
            "invoices": [], "invoice_items": [], "payment_links": [], "refunds": [],
        }),
        "github" => json!({
            "repos": [{"id": "repo-1", "owner": "acme", "name": "web"}],
            "issues": [{"id": "iss-1", "owner": "acme", "repo": "web", "number": 1, "title": "Typo on the home page", "body": "", "state": "open", "labels": [], "assignees": [], "comments": []}],
            "pulls": [], "branches": [{"id": "br-1", "owner": "acme", "repo": "web", "name": "main"}],
            "files": [{"id": "file-1", "owner": "acme", "repo": "web", "path": "README.md", "content": "# web\n"}],
        }),
        "atlassian" => json!({
            "sites": [{"id": "cloud-1", "name": "acme", "url": "https://acme.atlassian.example"}],
            "projects": [{"id": "10000", "key": "PROJ", "name": "Project"}],
            "jira_issues": [{"id": "10001", "key": "PROJ-1", "summary": "Set up the staging environment", "description": "", "status": "To Do", "issuetype": "Task", "project": "PROJ", "comments": []}],
            "spaces": [{"id": "sp-1", "key": "ENG", "name": "Engineering"}],
            "pages": [{"id": "9001", "space": "ENG", "title": "Runbook", "body": "Restart the service."}],
        }),
        _ => json!({
            "contacts": [{"id": "hs-1", "email": "sam@example.com", "firstname": "Sam", "lastname": "Lee", "company": "Example Inc"}],
            "companies": [{"id": "co-1", "name": "Example Inc", "domain": "example.com"}],
            "deals": [],
        }),
    }
}

/// One stand-in: a service, its state and its record.
pub struct Standin {
    service: String,
    state: Value,
    state_file: Option<PathBuf>,
    record_file: Option<PathBuf>,
    record: Vec<Value>,
    token: Option<String>,
}

impl Standin {
    pub fn new(
        service: &str,
        record: Option<PathBuf>,
        state: Option<PathBuf>,
        token: Option<String>,
    ) -> Result<Self, String> {
        if !SERVICES.contains(&service) {
            return Err(format!(
                "unknown service {service}; known: {}",
                SERVICES.join(", ")
            ));
        }
        let state_value = match &state {
            Some(path) if path.exists() => {
                let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?
            }
            _ => seed(service),
        };
        let this = Self {
            service: service.to_owned(),
            state: state_value,
            state_file: state,
            record_file: record,
            record: Vec::new(),
            token,
        };
        this.save()?;
        Ok(this)
    }

    /// The token a request must carry, if any.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// The state now.
    pub fn state(&self) -> &Value {
        &self.state
    }

    fn save(&self) -> Result<(), String> {
        let write = |path: &PathBuf, value: &Value| {
            fs::write(
                path,
                serde_json::to_string_pretty(value).unwrap_or_default() + "\n",
            )
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
        };
        if let Some(path) = &self.state_file {
            write(path, &self.state)?;
        }
        if let Some(path) = &self.record_file {
            write(path, &Value::Array(self.record.clone()))?;
        }
        Ok(())
    }

    /// Answers one JSON-RPC message, or nothing for a notification.
    pub fn handle(&mut self, message: &Value) -> Option<Value> {
        let id = message.get("id")?.clone();
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": format!("standin-{}", self.service), "version": "0"},
            }),
            "tools/list" => json!({"tools": tools(&self.service)}),
            "tools/call" => self.call(&message["params"]),
            "ping" => json!({}),
            other => {
                return Some(json!({"jsonrpc": "2.0", "id": id, "error":
                    {"code": -32601, "message": format!("no method {other}")}}));
            }
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn call(&mut self, params: &Value) -> Value {
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
        let known = defs(&self.service).iter().find(|d| d.name == name);
        let outcome = match known {
            None => Err(format!("There is no tool {name}.")),
            Some(d) => match d.required.iter().find(|r| arguments.get(**r).is_none()) {
                Some(missing) => Err(format!("{missing} is required.")),
                None => {
                    let before = self.state.clone();
                    let outcome = run(&self.service, &mut self.state, &name, &arguments);
                    if outcome.is_err() {
                        self.state = before;
                    }
                    outcome
                }
            },
        };
        let (text, failed) = match &outcome {
            Ok(value) => (
                serde_json::to_string_pretty(value).unwrap_or_default(),
                false,
            ),
            Err(why) => (why.clone(), true),
        };
        self.record.push(json!({
            "seq": self.record.len() + 1,
            "service": self.service,
            "tool": name,
            "arguments": arguments,
            "ok": !failed,
            "result": text,
        }));
        let _ = self.save();
        json!({"content": [{"type": "text", "text": text}], "isError": failed})
    }

    // ---- the HTTP and stdio loops -------------------------------------

    /// Serves MCP over HTTP on `listener`, one request at a time, for ever.
    pub fn serve_http(mut self, listener: &TcpListener) {
        for stream in listener.incoming().flatten() {
            self.http_one(stream);
        }
    }

    fn http_one(&mut self, stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        let (mut length, mut authorization) = (0, None);
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let post = line.starts_with("POST ");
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
        let _ = reader.read_exact(&mut body);
        let mut out = stream;
        let send = |out: &mut TcpStream, status: &str, kind: &str, body: &str| {
            let _ = write!(
                out,
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        };
        if !post {
            return send(&mut out, "405 Method Not Allowed", "text/plain", "");
        }
        if let Some(token) = &self.token
            && authorization.as_deref() != Some(&format!("Bearer {token}"))
        {
            return send(&mut out, "401 Unauthorized", "text/plain", "");
        }
        let message: Value = serde_json::from_slice(&body).unwrap_or_default();
        match self.handle(&message) {
            Some(answer) => send(&mut out, "200 OK", "application/json", &answer.to_string()),
            None => send(&mut out, "202 Accepted", "text/plain", ""),
        }
    }

    /// Serves MCP over standard input and output until input ends.
    pub fn serve_stdio(mut self) {
        let stdin = std::io::stdin();
        let mut stdout = std::io::stdout();
        for line in stdin.lock().lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(answer) = self.handle(&message) {
                let _ = writeln!(stdout, "{answer}");
                let _ = stdout.flush();
            }
        }
    }
}

// ---- the services ------------------------------------------------------

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn has(haystack: &Value, needle: &str) -> bool {
    let needle = needle.to_lowercase();
    haystack.to_string().to_lowercase().contains(&needle)
}

fn rows<'a>(state: &'a mut Value, name: &str) -> &'a mut Vec<Value> {
    if !state[name].is_array() {
        state[name] = json!([]);
    }
    state[name].as_array_mut().expect("an array")
}

fn found<'a>(
    state: &'a mut Value,
    name: &str,
    key: &str,
    value: &str,
) -> Result<&'a mut Value, String> {
    rows(state, name)
        .iter_mut()
        .find(|row| row[key].as_str() == Some(value))
        .ok_or_else(|| format!("{value} was not found."))
}

fn put(row: &mut Value, args: &Value, keys: &[&str]) {
    for key in keys {
        if let Some(value) = args.get(*key) {
            row[*key] = value.clone();
        }
    }
}

fn run(service: &str, state: &mut Value, tool: &str, args: &Value) -> Result<Value, String> {
    match service {
        "linear" => linear(state, tool, args),
        "stripe" => stripe(state, tool, args),
        "github" => github(state, tool, args),
        "atlassian" => atlassian(state, tool, args),
        _ => zapier(state, tool, args),
    }
}

fn linear(state: &mut Value, tool: &str, args: &Value) -> Result<Value, String> {
    match tool {
        "list_issues" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let hits: Vec<Value> = rows(state, "issues")
                .iter()
                .filter(|i| {
                    (text(args, "query").is_empty() || has(i, text(args, "query")))
                        && (text(args, "team").is_empty() || has(&i["team"], text(args, "team")))
                        && (text(args, "state").is_empty() || has(&i["state"], text(args, "state")))
                        && (text(args, "assignee").is_empty()
                            || has(&i["assignee"], text(args, "assignee"))
                            || text(args, "assignee") == "me")
                })
                .take(limit)
                .cloned()
                .collect();
            Ok(json!({"issues": hits}))
        }
        "get_issue" => found(state, "issues", "id", text(args, "id")).map(|i| i.clone()),
        "save_issue" => {
            let keys = [
                "title",
                "description",
                "assignee",
                "state",
                "priority",
                "team",
            ];
            if let Some(id) = args.get("id").and_then(Value::as_str) {
                let issue = found(state, "issues", "id", id)?;
                put(issue, args, &keys);
                return Ok(issue.clone());
            }
            if text(args, "title").is_empty() || text(args, "team").is_empty() {
                return Err("title and team are required to create an issue.".into());
            }
            let key = state["teams"]
                .as_array()
                .and_then(|teams| teams.iter().find(|t| has(t, text(args, "team"))))
                .and_then(|t| t["key"].as_str().map(str::to_owned))
                .ok_or("That team does not exist.")?;
            let number = rows(state, "issues").len() + 1;
            let mut issue =
                json!({"id": format!("{key}-{number}"), "state": "Backlog", "description": ""});
            put(&mut issue, args, &keys);
            rows(state, "issues").push(issue.clone());
            Ok(issue)
        }
        "list_comments" => Ok(json!({"comments": rows(state, "comments").iter()
            .filter(|c| c["issueId"] == args["issueId"]).cloned().collect::<Vec<_>>()})),
        "save_comment" => {
            if let Some(id) = args.get("id").and_then(Value::as_str) {
                let comment = found(state, "comments", "id", id)?;
                put(comment, args, &["body"]);
                return Ok(comment.clone());
            }
            found(state, "issues", "id", text(args, "issueId"))?;
            let id = format!("comment-{}", rows(state, "comments").len() + 1);
            let comment = json!({"id": id, "issueId": args["issueId"], "body": args["body"]});
            rows(state, "comments").push(comment.clone());
            Ok(comment)
        }
        "delete_comment" => {
            let id = text(args, "id").to_owned();
            let all = rows(state, "comments");
            let before = all.len();
            all.retain(|c| c["id"].as_str() != Some(&id));
            match all.len() < before {
                true => Ok(json!({"deleted": id})),
                false => Err(format!("{id} was not found.")),
            }
        }
        "list_teams" => Ok(json!({"teams": state["teams"]})),
        "list_users" => Ok(json!({"users": state["users"]})),
        "list_projects" => Ok(json!({"projects": state["projects"]})),
        "list_issue_statuses" => Ok(json!({"statuses": state["statuses"]})),
        _ => Ok(json!({"results": [], "note": "The stand-in has no documentation."})),
    }
}

fn stripe(state: &mut Value, tool: &str, args: &Value) -> Result<Value, String> {
    let method = text(args, "method").to_owned();
    let params = args.get("params").cloned().unwrap_or(json!({}));
    const METHODS: [&str; 11] = [
        "List all customers",
        "Search customers",
        "List all PaymentIntents",
        "List all charges",
        "List all invoices",
        "Create a customer",
        "Create a payment link",
        "Create an invoice",
        "Create an invoice item",
        "Finalize an invoice",
        "Create a refund",
    ];
    match tool {
        "stripe_api_search" => Ok(json!({"methods": METHODS.iter()
            .filter(|m| has(&json!(m), text(args, "query"))).collect::<Vec<_>>()})),
        "stripe_api_details" => match METHODS.contains(&method.as_str()) {
            true => Ok(json!({"method": method, "parameters": "see the Stripe API reference"})),
            false => Err(format!("The method {method} is not supported.")),
        },
        "get_stripe_account_info" => Ok(json!({"id": "acct_standin", "business": "Stand-in Inc"})),
        "search_stripe_documentation" => Ok(json!({"results": []})),
        "stripe_api_read" => match method.as_str() {
            "List all customers" => Ok(json!({"data": state["customers"]})),
            "Search customers" => Ok(json!({"data": rows(state, "customers").iter()
                .filter(|c| has(c, text(&params, "query"))).cloned().collect::<Vec<_>>()})),
            "List all PaymentIntents" => Ok(json!({"data": state["payment_intents"]})),
            "List all charges" => Ok(json!({"data": state["charges"]})),
            "List all invoices" => Ok(json!({"data": state["invoices"]})),
            _ => Err(format!("The method {method} is not a supported read.")),
        },
        _ => {
            let add = |state: &mut Value, name: &str, prefix: &str, mut row: Value| {
                let id = format!("{prefix}_{}", rows(state, name).len() + 1);
                row["id"] = json!(id);
                rows(state, name).push(row.clone());
                Ok(row)
            };
            match method.as_str() {
                "Create a customer" => add(
                    state,
                    "customers",
                    "cus",
                    json!({"name": params["name"], "email": params["email"]}),
                ),
                "Create a payment link" => {
                    let mut link = add(
                        state,
                        "payment_links",
                        "plink",
                        json!({
                        "amount": params["amount"], "currency": params["currency"], "name": params["name"], "active": true}),
                    )?;
                    link["url"] = json!(format!(
                        "https://standin.invalid/pay/{}",
                        link["id"].as_str().unwrap_or_default()
                    ));
                    let last = rows(state, "payment_links").len() - 1;
                    rows(state, "payment_links")[last] = link.clone();
                    Ok(link)
                }
                "Create an invoice" => {
                    found(state, "customers", "id", text(&params, "customer"))?;
                    add(
                        state,
                        "invoices",
                        "in",
                        json!({"customer": params["customer"], "status": "draft"}),
                    )
                }
                "Create an invoice item" => {
                    found(state, "customers", "id", text(&params, "customer"))?;
                    add(
                        state,
                        "invoice_items",
                        "ii",
                        json!({"customer": params["customer"],
                        "amount": params["amount"], "currency": params["currency"], "description": params["description"]}),
                    )
                }
                "Finalize an invoice" => {
                    let invoice = found(state, "invoices", "id", text(&params, "invoice"))?;
                    invoice["status"] = json!("open");
                    Ok(invoice.clone())
                }
                "Create a refund" => {
                    let intent = found(
                        state,
                        "payment_intents",
                        "id",
                        text(&params, "payment_intent"),
                    )?
                    .clone();
                    let amount = params
                        .get("amount")
                        .cloned()
                        .unwrap_or(intent["amount"].clone());
                    add(
                        state,
                        "refunds",
                        "re",
                        json!({"payment_intent": intent["id"], "amount": amount, "status": "succeeded"}),
                    )
                }
                _ => Err(format!("The method {method} is not a supported write.")),
            }
        }
    }
}

fn github(state: &mut Value, tool: &str, args: &Value) -> Result<Value, String> {
    let (owner, repo) = (
        text(args, "owner").to_owned(),
        text(args, "repo").to_owned(),
    );
    let number = |key: &str| args.get(key).and_then(Value::as_u64).unwrap_or(0);
    let here = |row: &Value| row["owner"] == owner.as_str() && row["repo"] == repo.as_str();
    match tool {
        "issue_read" => {
            let issue = rows(state, "issues")
                .iter()
                .find(|i| here(i) && i["number"] == number("issue_number"))
                .cloned()
                .ok_or("That issue was not found.")?;
            match text(args, "method") {
                "get_comments" => Ok(issue["comments"].clone()),
                _ => Ok(issue),
            }
        }
        "list_issues" => Ok(json!({"issues": rows(state, "issues").iter()
            .filter(|i| here(i) && (text(args, "state").is_empty() || i["state"] == text(args, "state")))
            .cloned().collect::<Vec<_>>()})),
        "search_issues" => Ok(json!({"issues": rows(state, "issues").iter()
            .filter(|i| has(i, text(args, "query"))).cloned().collect::<Vec<_>>()})),
        "issue_write" => {
            let keys = ["title", "body", "state", "labels", "assignees"];
            if text(args, "method") == "update" {
                let n = number("issue_number");
                let issue = rows(state, "issues")
                    .iter_mut()
                    .find(|i| here(i) && i["number"] == n)
                    .ok_or("That issue was not found.")?;
                put(issue, args, &keys);
                return Ok(issue.clone());
            }
            let n = rows(state, "issues").iter().filter(|i| here(i)).count() as u64 + 1;
            let mut issue = json!({"id": format!("iss-{}", rows(state, "issues").len() + 1), "owner": owner, "repo": repo,
                "number": n, "state": "open", "body": "", "labels": [], "assignees": [], "comments": []});
            put(&mut issue, args, &keys);
            rows(state, "issues").push(issue.clone());
            Ok(issue)
        }
        "add_issue_comment" => {
            let n = number("issue_number");
            let issue = rows(state, "issues")
                .iter_mut()
                .find(|i| here(i) && i["number"] == n)
                .ok_or("That issue was not found.")?;
            let comment = json!({"id": issue["comments"].as_array().map_or(1, |c| c.len() + 1), "body": args["body"]});
            issue["comments"]
                .as_array_mut()
                .expect("an array")
                .push(comment.clone());
            Ok(comment)
        }
        "create_pull_request" => {
            let n = rows(state, "pulls").iter().filter(|p| here(p)).count() as u64 + 1;
            let mut pull = json!({"id": format!("pr-{}", rows(state, "pulls").len() + 1), "owner": owner, "repo": repo,
                "number": n, "state": "open", "merged": false, "body": ""});
            put(&mut pull, args, &["title", "head", "base", "body"]);
            rows(state, "pulls").push(pull.clone());
            Ok(pull)
        }
        "list_pull_requests" => Ok(json!({"pull_requests": rows(state, "pulls").iter()
            .filter(|p| here(p) && (text(args, "state").is_empty() || p["state"] == text(args, "state")))
            .cloned().collect::<Vec<_>>()})),
        "pull_request_read" => rows(state, "pulls")
            .iter()
            .find(|p| here(p) && p["number"] == number("pullNumber"))
            .cloned()
            .ok_or_else(|| "That pull request was not found.".into()),
        "merge_pull_request" => {
            let n = number("pullNumber");
            let pull = rows(state, "pulls")
                .iter_mut()
                .find(|p| here(p) && p["number"] == n)
                .ok_or("That pull request was not found.")?;
            pull["state"] = json!("closed");
            pull["merged"] = json!(true);
            Ok(pull.clone())
        }
        "get_file_contents" => rows(state, "files")
            .iter()
            .find(|f| here(f) && f["path"] == args["path"])
            .cloned()
            .ok_or_else(|| "That file was not found.".into()),
        "create_or_update_file" => {
            let existing = rows(state, "files")
                .iter_mut()
                .find(|f| here(f) && f["path"] == args["path"]);
            match existing {
                Some(file) => {
                    file["content"] = args["content"].clone();
                    Ok(file.clone())
                }
                None => {
                    let file = json!({"id": format!("file-{}", rows(state, "files").len() + 1), "owner": owner,
                        "repo": repo, "path": args["path"], "content": args["content"]});
                    rows(state, "files").push(file.clone());
                    Ok(file)
                }
            }
        }
        "create_branch" => {
            let branch = json!({"id": format!("br-{}", rows(state, "branches").len() + 1), "owner": owner, "repo": repo, "name": args["branch"]});
            rows(state, "branches").push(branch.clone());
            Ok(branch)
        }
        _ => Ok(json!({"repositories": rows(state, "repos").iter()
            .filter(|r| has(r, text(args, "query"))).cloned().collect::<Vec<_>>()})),
    }
}

fn atlassian(state: &mut Value, tool: &str, args: &Value) -> Result<Value, String> {
    let key = text(args, "issueIdOrKey").to_owned();
    match tool {
        "atlassianUserInfo" => {
            Ok(json!({"account_id": "acc-1", "name": "Alex Rivera", "email": "alex@example.com"}))
        }
        "getAccessibleAtlassianResources" => Ok(json!(state["sites"])),
        "listJiraProjects" => Ok(json!(state["projects"])),
        "getJiraIssue" => found(state, "jira_issues", "key", &key).map(|i| i.clone()),
        "searchJiraIssuesUsingJql" => {
            let jql = text(args, "jql").to_lowercase();
            let quoted = jql.split('"').nth(1).unwrap_or_default().to_owned();
            let status = jql
                .split("status = ")
                .nth(1)
                .map(|s| s.trim_matches(|c| c == '"' || c == ' ').to_owned());
            Ok(json!({"issues": rows(state, "jira_issues").iter()
                .filter(|i| (quoted.is_empty() || has(i, &quoted))
                    && status.as_ref().is_none_or(|s| i["status"].as_str().is_some_and(|x| x.to_lowercase() == *s))
                    && (!jql.contains("project = ") || jql.split("project = ").nth(1).is_some_and(|p| {
                        i["project"].as_str().is_some_and(|x| p.to_lowercase().starts_with(&x.to_lowercase()))})))
                .cloned().collect::<Vec<_>>()}))
        }
        "createJiraIssue" => {
            let project = text(args, "projectKey");
            let n = rows(state, "jira_issues")
                .iter()
                .filter(|i| i["project"] == project)
                .count()
                + 1;
            let issue = json!({"id": format!("{}", 10000 + rows(state, "jira_issues").len() + 1), "key": format!("{project}-{n}"),
                "summary": args["summary"], "description": args.get("description").cloned().unwrap_or(json!("")),
                "status": "To Do", "issuetype": args["issueTypeName"], "project": project, "comments": []});
            rows(state, "jira_issues").push(issue.clone());
            Ok(issue)
        }
        "editJiraIssue" => {
            let issue = found(state, "jira_issues", "key", &key)?;
            if let Some(fields) = args["fields"].as_object() {
                for (name, value) in fields {
                    issue[name.as_str()] = value.clone();
                }
            }
            Ok(issue.clone())
        }
        "transitionJiraIssue" => {
            let issue = found(state, "jira_issues", "key", &key)?;
            issue["status"] = args["status"].clone();
            Ok(issue.clone())
        }
        "addOrEditJiraIssueComment" => {
            let issue = found(state, "jira_issues", "key", &key)?;
            let comment = json!({"id": issue["comments"].as_array().map_or(1, |c| c.len() + 1), "body": args["commentBody"]});
            issue["comments"]
                .as_array_mut()
                .expect("an array")
                .push(comment.clone());
            Ok(comment)
        }
        "deleteJiraIssue" => {
            let all = rows(state, "jira_issues");
            let before = all.len();
            all.retain(|i| i["key"].as_str() != Some(&key));
            match all.len() < before {
                true => Ok(json!({"deleted": key})),
                false => Err(format!("{key} was not found.")),
            }
        }
        "listConfluenceSpaces" => Ok(json!(state["spaces"])),
        "searchConfluence" => Ok(json!({"pages": rows(state, "pages").iter()
            .filter(|p| has(p, text(args, "query"))).cloned().collect::<Vec<_>>()})),
        "getConfluenceContent" => {
            found(state, "pages", "id", text(args, "contentId")).map(|p| p.clone())
        }
        "createConfluenceContent" => {
            let page = json!({"id": format!("{}", 9001 + rows(state, "pages").len()), "space": args["spaceKey"],
                "title": args["title"], "body": args["body"]});
            rows(state, "pages").push(page.clone());
            Ok(page)
        }
        _ => {
            let page = found(state, "pages", "id", text(args, "contentId"))?;
            put(page, args, &["title", "body"]);
            Ok(page.clone())
        }
    }
}

fn zapier(state: &mut Value, tool: &str, args: &Value) -> Result<Value, String> {
    match tool {
        "hubspot_create_contact" => {
            let mut contact = json!({"id": format!("hs-{}", rows(state, "contacts").len() + 1)});
            put(
                &mut contact,
                args,
                &["email", "firstname", "lastname", "company"],
            );
            rows(state, "contacts").push(contact.clone());
            Ok(contact)
        }
        "hubspot_find_contact" => Ok(json!({"contacts": rows(state, "contacts").iter()
            .filter(|c| (text(args, "email").is_empty() || c["email"] == text(args, "email"))
                && (text(args, "query").is_empty() || has(c, text(args, "query"))))
            .cloned().collect::<Vec<_>>()})),
        "hubspot_update_contact" => {
            let (id, email) = (text(args, "id").to_owned(), text(args, "email").to_owned());
            let contact = rows(state, "contacts")
                .iter_mut()
                .find(|c| {
                    (!id.is_empty() && c["id"] == id.as_str())
                        || (!email.is_empty() && c["email"] == email.as_str())
                })
                .ok_or("That contact was not found.")?;
            put(
                contact,
                args,
                &["email", "firstname", "lastname", "company"],
            );
            Ok(contact.clone())
        }
        "hubspot_create_company" => {
            let mut company = json!({"id": format!("co-{}", rows(state, "companies").len() + 1)});
            put(&mut company, args, &["name", "domain"]);
            rows(state, "companies").push(company.clone());
            Ok(company)
        }
        "hubspot_find_company" => Ok(json!({"companies": rows(state, "companies").iter()
            .filter(|c| text(args, "name").is_empty() || has(&c["name"], text(args, "name")))
            .cloned().collect::<Vec<_>>()})),
        "hubspot_create_deal" => {
            let mut deal = json!({"id": format!("deal-{}", rows(state, "deals").len() + 1), "stage": "appointmentscheduled"});
            put(&mut deal, args, &["dealname", "amount", "contact"]);
            rows(state, "deals").push(deal.clone());
            Ok(deal)
        }
        _ => Ok(json!({"deals": rows(state, "deals").iter()
            .filter(|d| text(args, "dealname").is_empty() || has(&d["dealname"], text(args, "dealname")))
            .cloned().collect::<Vec<_>>()})),
    }
}

/// What the command line asked for.
pub struct Cli {
    pub service: String,
    pub port: u16,
    pub stdio: bool,
    pub record: Option<PathBuf>,
    pub state: Option<PathBuf>,
    pub token: Option<String>,
}

/// Reads `--service NAME --port N --stdio --record FILE --state FILE --token T`.
pub fn parse(args: &[String]) -> Result<Cli, String> {
    let mut seen: BTreeMap<&str, String> = BTreeMap::new();
    let mut stdio = false;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--stdio" => stdio = true,
            "--service" | "--port" | "--record" | "--state" | "--token" => {
                let value = it.next().ok_or(format!("{flag} needs a value"))?;
                seen.insert(
                    match flag.as_str() {
                        "--service" => "service",
                        "--port" => "port",
                        "--record" => "record",
                        "--state" => "state",
                        _ => "token",
                    },
                    value.clone(),
                );
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Cli {
        service: seen.get("service").cloned().ok_or(format!(
            "--service is needed: one of {}",
            SERVICES.join(", ")
        ))?,
        port: seen.get("port").map_or(Ok(0), |p| {
            p.parse().map_err(|_| "--port is not a number".to_owned())
        })?,
        stdio,
        record: seen
            .get("record")
            .cloned()
            .or_else(|| std::env::var("MCP_STANDIN_RECORD").ok())
            .map(PathBuf::from),
        state: seen.get("state").map(PathBuf::from),
        token: seen.get("token").cloned(),
    })
}
