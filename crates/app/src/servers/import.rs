//! The servers the user already added to another app. Claude Code, Claude
//! Desktop and Cursor keep them in a JSON file under `mcpServers`: a remote
//! one by its address and the headers it is sent, a local one by its
//! command, arguments and environment. Any of those values may be a key,
//! so Trice keeps each in the keychain and never in its own file.

use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value};
use trice_verbs::mcp;

use super::{Local, Secrets, Source, Wish, valid_variable};

/// A server found in another app's settings, ready to add.
#[derive(Debug)]
pub struct Found {
    /// Its name there, as Trice names a server.
    pub name: String,
    /// What adding it takes.
    pub wish: Wish,
}

/// What the settings hold: the servers Trice can add, and the names of
/// those it cannot, each with why.
#[derive(Debug, Default)]
pub struct Settings {
    /// The servers Trice can add.
    pub found: Vec<Found>,
    /// The names of those it cannot, each with why, said after "it".
    pub left_out: Vec<(String, String)>,
}

/// The files `from` names: `claude` for Claude Code and Claude Desktop,
/// `cursor` for Cursor, anything else the path of a file.
pub fn files(from: &str) -> Vec<PathBuf> {
    let home = dirs::home_dir();
    match from.to_ascii_lowercase().as_str() {
        "claude" => [
            home.map(|home| home.join(".claude.json")),
            dirs::config_dir()
                .map(|config| config.join("Claude").join("claude_desktop_config.json")),
        ]
        .into_iter()
        .flatten()
        .collect(),
        "cursor" => home
            .map(|home| home.join(".cursor").join("mcp.json"))
            .into_iter()
            .collect(),
        _ => vec![PathBuf::from(from)],
    }
}

/// The servers in those of `files` that exist; of two with one name, the
/// first. `env` gives the environment variables a value may name.
pub fn read(files: &[PathBuf], env: &dyn Fn(&str) -> Option<String>) -> Result<Settings, String> {
    let there: Vec<&PathBuf> = files.iter().filter(|file| file.is_file()).collect();
    if there.is_empty() {
        let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
        return Err(format!("There is no {}.", names.join(" and no ")));
    }
    let mut settings = Settings::default();
    for file in there {
        let text = fs::read_to_string(file)
            .map_err(|e| format!("{} could not be read: {e}", file.display()))?;
        let more = parse(&text, env).map_err(|why| format!("{}: {why}", file.display()))?;
        for found in more.found {
            if !settings.found.iter().any(|kept| kept.name == found.name) {
                settings.found.push(found);
            }
        }
        for (name, why) in more.left_out {
            if !settings.found.iter().any(|kept| kept.name == name) {
                settings.left_out.push((name, why));
            }
        }
    }
    Ok(settings)
}

/// The servers `text` names under `mcpServers` at its top. In Claude
/// Code's file those are the user's own; a project's stay with it.
pub fn parse(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Settings, String> {
    let json: Value =
        serde_json::from_str(text).map_err(|_| "it is not JSON that Trice can read".to_owned())?;
    let mut settings = Settings::default();
    let Some(servers) = json.get("mcpServers").and_then(Value::as_object) else {
        return Ok(settings);
    };
    for (given, server) in servers {
        let Some(name) = mcp::server_name(given) else {
            continue;
        };
        match one(&name, server, env) {
            Ok(wish) => settings.found.push(Found { name, wish }),
            Err(why) => settings.left_out.push((name, why)),
        }
    }
    Ok(settings)
}

/// What adding the server `server` takes; why not, if Trice cannot.
fn one(name: &str, server: &Value, env: &dyn Fn(&str) -> Option<String>) -> Result<Wish, String> {
    let text = |key: &str| server.get(key).and_then(Value::as_str);
    if server.get("disabled").and_then(Value::as_bool) == Some(true) {
        return Err("is turned off there.".into());
    }
    let wish = |source, given, bearer, secret_names| Wish {
        source,
        name: Some(name.to_owned()),
        token: false,
        secret_names,
        header_names: Vec::new(),
        given,
        bearer,
        known: None,
    };
    if let Some(url) = text("url") {
        if text("type").is_some_and(|kind| kind.eq_ignore_ascii_case("sse")) {
            return Err("speaks the older SSE transport, which Trice does not.".into());
        }
        let url = expand(url, env)?;
        let (address, query) = match url.split_once('?') {
            Some((address, query)) => (address.to_owned(), Some(query.to_owned())),
            None => (url.clone(), None),
        };
        mcp::host_of(&address)
            .map_err(|why| format!("has an address Trice does not reach: {why}"))?;
        let mut given = Secrets {
            query: query.filter(|query| !query.is_empty()),
            ..Secrets::default()
        };
        let mut bearer = None;
        for (header, value) in object(server, "headers")? {
            let value = expand(&value, env)?;
            if header.eq_ignore_ascii_case("authorization") {
                let token = value.strip_prefix("Bearer ").ok_or(
                    "sends an Authorization that is not a token, which Trice does not keep.",
                )?;
                bearer = Some(token.trim().to_owned());
                continue;
            }
            mcp::header_ok(&header)
                .map_err(|why| format!("has a header Trice cannot send: {why}"))?;
            given.headers.push((header, value));
        }
        return Ok(wish(Source::Remote(address), given, bearer, Vec::new()));
    }
    let Some(command) = text("command") else {
        return Err("has neither an address nor a command.".into());
    };
    let mut args = Vec::new();
    for arg in server
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let arg = arg.as_str().ok_or("has an argument that is not text.")?;
        args.push(expand(arg, env)?);
    }
    let mut given = Secrets::default();
    for (variable, value) in object(server, "env")? {
        valid_variable(&variable)
            .map_err(|why| format!("has a variable Trice cannot set: {why}"))?;
        given.env.push((variable, expand(&value, env)?));
    }
    let names: Vec<String> = given.env.iter().map(|(name, _)| name.clone()).collect();
    let local = Local {
        program: expand(command, env)?,
        args,
        env: Default::default(),
        secrets: names.clone(),
    };
    Ok(wish(Source::Local(local), given, None, names))
}

/// The text values of the object `key` of `server`, none if it has none.
fn object(server: &Value, key: &str) -> Result<Vec<(String, String)>, String> {
    let empty = Map::new();
    let values = match server.get(key) {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(values)) => values,
        Some(_) => {
            return Err(format!(
                "has {key} that are not a list of names and values."
            ));
        }
    };
    values
        .iter()
        .map(|(name, value)| match value {
            Value::String(text) => Ok((name.clone(), text.clone())),
            Value::Number(number) => Ok((name.clone(), number.to_string())),
            Value::Bool(flag) => Ok((name.clone(), flag.to_string())),
            _ => Err(format!("has a value of {name} that is not text.")),
        })
        .collect()
}

/// `text` with each `${NAME}` or `${NAME:-default}` replaced by the
/// variable, as the apps that wrote it do.
fn expand(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find('}')
            .ok_or("has a ${ without its }, so Trice cannot tell what it means.")?;
        let inner = &after[..end];
        let (variable, default) = match inner.split_once(":-") {
            Some((variable, default)) => (variable, Some(default)),
            None => (inner, None),
        };
        let value = env(variable)
            .filter(|value| !value.is_empty())
            .or_else(|| default.map(str::to_owned))
            .ok_or_else(|| format!("uses the variable {variable}, which is not set here."))?;
        out.push_str(&value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    const SETTINGS: &str = r#"{
        "numStartups": 3,
        "mcpServers": {
            "context7": {"type": "http", "url": "https://mcp.context7.com/mcp"},
            "exa-key": {"type": "http", "url": "https://mcp.exa.ai/mcp?exaApiKey=exa-secret"},
            "Parallel Search": {"type": "http", "url": "https://search.parallel.ai/mcp",
                                "headers": {"x-api-key": "par-secret"}},
            "github": {"type": "http", "url": "https://api.githubcopilot.com/mcp/",
                       "headers": {"Authorization": "Bearer gh-secret"}},
            "notes": {"command": "uvx", "args": ["notes-server", "--root", "${NOTES:-D:\\notes}"],
                      "env": {"NOTES_TOKEN": "n-secret", "TIMEOUT": 300}},
            "old": {"type": "sse", "url": "https://example.com/sse"},
            "plain": {"type": "http", "url": "http://example.com/mcp"},
            "off": {"command": "x", "disabled": true},
            "basic": {"url": "https://example.com/mcp", "headers": {"Authorization": "Basic abc"}},
            "unset": {"url": "https://example.com/mcp", "headers": {"x-api-key": "${NOT_SET}"}}
        },
        "projects": {"C:/work/odin": {"mcpServers": {"granola": {"url": "https://mcp.granola.ai/mcp"}}}}
    }"#;

    #[test]
    fn the_users_servers_are_found_with_every_key_set_apart() {
        let settings = parse(SETTINGS, &none).unwrap();
        let names: Vec<&str> = settings.found.iter().map(|f| f.name.as_str()).collect();
        // In the order of their names there, capitals first.
        assert_eq!(
            names,
            ["parallel-search", "context7", "exa-key", "github", "notes"]
        );
        let wish = |name: &str| &settings.found.iter().find(|f| f.name == name).unwrap().wish;

        assert_eq!(
            wish("context7").source,
            Source::Remote("https://mcp.context7.com/mcp".into())
        );
        assert_eq!(wish("context7").given, Secrets::default());

        let exa = wish("exa-key");
        assert_eq!(exa.source, Source::Remote("https://mcp.exa.ai/mcp".into()));
        assert_eq!(exa.given.query.as_deref(), Some("exaApiKey=exa-secret"));

        let parallel = wish("parallel-search");
        assert_eq!(
            parallel.given.headers,
            [("x-api-key".to_owned(), "par-secret".to_owned())]
        );
        assert_eq!(parallel.bearer, None);
        assert_eq!(wish("github").bearer.as_deref(), Some("gh-secret"));
        assert!(wish("github").given.headers.is_empty());

        let notes = wish("notes");
        let Source::Local(local) = &notes.source else {
            panic!("notes is a program");
        };
        assert_eq!(local.program, "uvx");
        assert_eq!(local.args, ["notes-server", "--root", "D:\\notes"]);
        assert!(
            local.env.is_empty(),
            "every value of the environment is kept as a secret"
        );
        assert_eq!(local.secrets, ["NOTES_TOKEN", "TIMEOUT"]);
        assert_eq!(
            notes.given.env,
            [
                ("NOTES_TOKEN".to_owned(), "n-secret".to_owned()),
                ("TIMEOUT".to_owned(), "300".to_owned())
            ]
        );
    }

    #[test]
    fn a_server_trice_cannot_add_is_named_with_why_and_a_projects_servers_stay() {
        let settings = parse(SETTINGS, &none).unwrap();
        let why = |name: &str| {
            settings
                .left_out
                .iter()
                .find(|(left, _)| left == name)
                .map(|(_, why)| why.as_str())
                .unwrap()
        };
        assert!(why("old").contains("SSE"));
        assert!(why("plain").contains("https"));
        assert!(why("off").contains("turned off"));
        assert!(why("basic").contains("not a token"));
        assert!(why("unset").contains("NOT_SET"));
        assert!(settings.found.iter().all(|found| found.name != "granola"));
        assert!(settings.left_out.iter().all(|(name, _)| name != "granola"));
    }

    #[test]
    fn a_variable_is_filled_in_from_the_environment_or_its_default() {
        let env = |name: &str| (name == "KEY").then(|| "k-1".to_owned());
        assert_eq!(expand("a${KEY}b", &env).unwrap(), "ak-1b");
        assert_eq!(expand("${OTHER:-x}", &env).unwrap(), "x");
        assert_eq!(expand("${KEY:-x}", &env).unwrap(), "k-1");
        assert!(expand("${OTHER}", &env).is_err());
        assert!(expand("${KEY", &env).is_err());
        assert_eq!(expand("plain", &env).unwrap(), "plain");
    }

    #[test]
    fn of_two_files_the_first_wins_and_a_missing_one_is_passed_over() {
        let folder = std::env::temp_dir().join(format!("trice-import-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let first = folder.join("first.json");
        let second = folder.join("second.json");
        fs::write(
            &first,
            r#"{"mcpServers": {"one": {"url": "https://one.example.com/mcp"}}}"#,
        )
        .unwrap();
        fs::write(
            &second,
            r#"{"mcpServers": {"one": {"url": "https://two.example.com/mcp"},
                              "two": {"url": "https://two.example.com/mcp"}}}"#,
        )
        .unwrap();
        let missing = folder.join("missing.json");
        let settings = read(&[first, missing.clone(), second], &none).unwrap();
        let found: Vec<(&str, &Source)> = settings
            .found
            .iter()
            .map(|f| (f.name.as_str(), &f.wish.source))
            .collect();
        assert_eq!(
            found,
            [
                ("one", &Source::Remote("https://one.example.com/mcp".into())),
                ("two", &Source::Remote("https://two.example.com/mcp".into()))
            ]
        );
        assert!(
            read(&[missing], &none)
                .unwrap_err()
                .starts_with("There is no ")
        );
        let _ = fs::remove_dir_all(&folder);
    }
}
