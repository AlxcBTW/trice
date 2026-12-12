use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::fakeauth::{Fake, Opts};
use crate::mcp::Server;

/// A keychain slot in memory.
#[derive(Default)]
struct Memory(Mutex<Option<String>>);

impl Store for Memory {
    fn load(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }

    fn save(&self, value: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(value.to_owned());
        Ok(())
    }
}

/// The browser: follows the authorization address as a user who signs in
/// would, and lets the redirect reach the loopback address. It records
/// every address it was asked to open.
fn browser(opened: &Mutex<Vec<String>>) -> impl Fn(&str) -> Result<(), String> + '_ {
    move |address| {
        opened.lock().unwrap().push(address.to_owned());
        let address = address.to_owned();
        thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .max_redirects(0)
                .http_status_as_error(false)
                .build()
                .into();
            let Ok(first) = agent.get(&address).call() else {
                return;
            };
            if let Some(next) = first
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
            {
                let _ = agent.get(next).call();
            }
        });
        Ok(())
    }
}

fn settings<'a>(
    open: &'a dyn Fn(&str) -> Result<(), String>,
    metadata_url: Option<&'a str>,
) -> Settings<'a> {
    Settings {
        client_name: "Trice",
        metadata_url,
        open,
        wait: Duration::from_secs(10),
    }
}

/// The challenge the stand-in's `/mcp` answers with.
fn challenge(fake: &Fake) -> String {
    Server::new(&fake.mcp(), None)
        .unwrap()
        .challenge()
        .unwrap()
        .expect("the stand-in wants a sign-in")
}

fn query(address: &str) -> HashMap<String, String> {
    Url::parse(address)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

#[test]
fn a_challenge_is_read_for_its_metadata_address_and_scope() {
    let found = parse_challenge(
        "Bearer realm=\"x\", resource_metadata=\"https://a.example/.well-known/p\", scope=\"files:read files:write\"",
    );
    assert_eq!(
        found,
        Challenge {
            resource_metadata: Some("https://a.example/.well-known/p".into()),
            scope: Some("files:read files:write".into()),
        }
    );
    assert_eq!(parse_challenge("Bearer"), Challenge::default());
    assert_eq!(
        parse_challenge("Bearer scope=read").scope.as_deref(),
        Some("read")
    );
    assert_eq!(parse_challenge(""), Challenge::default());
}

#[test]
fn signing_in_discovers_registers_and_exchanges_the_code_with_pkce_and_the_resource() {
    let fake = Fake::start(Opts::default());
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let tokens = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, None)).unwrap();

    assert_eq!(tokens.resource, fake.mcp());
    assert_eq!(tokens.client_id, "client-1");
    assert!(tokens.access_token.starts_with("access-"));
    assert!(tokens.refresh_token.is_some());

    let opened = opened.lock().unwrap();
    assert_eq!(opened.len(), 1);
    let sent = query(&opened[0]);
    assert!(opened[0].starts_with(&format!("{}/authorize?", fake.base)));
    assert_eq!(sent["response_type"], "code");
    assert_eq!(sent["client_id"], "client-1");
    assert_eq!(sent["code_challenge_method"], "S256");
    assert_eq!(sent["code_challenge"].len(), 43);
    assert_eq!(sent["resource"], fake.mcp());
    assert!(sent["state"].len() >= 16);
    // The challenge named the scopes; the server lists offline_access.
    assert_eq!(sent["scope"], "read write offline_access");
    assert!(sent["redirect_uri"].starts_with("http://127.0.0.1:"));
    assert!(sent["redirect_uri"].ends_with("/callback"));

    // Registration named exactly that redirect address.
    let registered = fake.state.lock().unwrap().registrations[0].clone();
    assert_eq!(registered["redirect_uris"][0], sent["redirect_uri"]);
    assert_eq!(registered["token_endpoint_auth_method"], "none");
    assert_eq!(registered["grant_types"][1], "refresh_token");

    // The token request carried the verifier (the stand-in checked it
    // against the challenge) and the resource.
    let asked = &fake.asked("/token")[0];
    assert_eq!(asked.fields["grant_type"], "authorization_code");
    assert_eq!(asked.fields["resource"], fake.mcp());
    assert_eq!(asked.fields["code_verifier"].len(), 43);
}

#[test]
fn without_a_header_discovery_falls_back_to_the_well_known_address() {
    let fake = Fake::start(Opts {
        header: false,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let tokens = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, None)).unwrap();
    assert!(tokens.access_token.starts_with("access-"));
    assert_eq!(
        fake.asked("/.well-known/oauth-protected-resource/mcp")
            .len(),
        1
    );
    // Without a scope in the challenge, the resource's scopes_supported are asked for.
    assert_eq!(
        query(&opened.lock().unwrap()[0])["scope"],
        "read write offline_access"
    );
}

#[test]
fn a_client_id_metadata_document_is_used_when_the_server_takes_them() {
    let fake = Fake::start(Opts {
        documents: true,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let id = "https://trice.example/client.json";
    let tokens = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, Some(id))).unwrap();
    assert_eq!(tokens.client_id, id);
    assert!(fake.asked("/register").is_empty());
    assert_eq!(query(&opened.lock().unwrap()[0])["client_id"], id);
}

#[test]
fn without_a_way_to_get_a_client_id_nothing_is_opened() {
    let fake = Fake::start(Opts {
        registration: false,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let why = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, None)).unwrap_err();
    assert!(why.contains("client ID"), "{why}");
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn a_server_that_does_not_list_pkce_s256_is_refused() {
    let fake = Fake::start(Opts {
        pkce: false,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let why = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, None)).unwrap_err();
    assert!(why.contains("PKCE"), "{why}");
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn a_resource_that_names_another_address_is_refused() {
    let fake = Fake::start(Opts {
        wrong_resource: true,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let why = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, None)).unwrap_err();
    assert!(why.contains("another resource"), "{why}");
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn an_answer_with_another_state_is_thrown_away_before_any_code_is_sent() {
    let fake = Fake::start(Opts {
        wrong_state: true,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let why = sign_in(&fake.mcp(), &challenge(&fake), &settings(&open, None)).unwrap_err();
    assert!(why.contains("state"), "{why}");
    assert!(fake.asked("/token").is_empty());
}

#[test]
fn an_issuer_that_is_wrong_is_thrown_away_and_a_right_one_is_taken() {
    let wrong = Fake::start(Opts {
        iss: true,
        wrong_iss: true,
        ..Opts::default()
    });
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let why = sign_in(&wrong.mcp(), &challenge(&wrong), &settings(&open, None)).unwrap_err();
    assert!(why.contains("another authorization server"), "{why}");
    assert!(wrong.asked("/token").is_empty());

    let right = Fake::start(Opts {
        iss: true,
        ..Opts::default()
    });
    let open = browser(&opened);
    assert!(sign_in(&right.mcp(), &challenge(&right), &settings(&open, None)).is_ok());
}

#[test]
fn a_sign_in_that_is_not_finished_ends_at_the_timeout() {
    let fake = Fake::start(Opts::default());
    let nothing = |_: &str| Ok(());
    let mut waiting = settings(&nothing, None);
    waiting.wait = Duration::from_millis(300);
    let why = sign_in(&fake.mcp(), &challenge(&fake), &waiting).unwrap_err();
    assert!(why.contains("not finished in time"), "{why}");
    assert!(fake.asked("/token").is_empty());
}

#[test]
fn a_browser_that_cannot_be_opened_says_so() {
    let fake = Fake::start(Opts::default());
    let broken = |_: &str| Err("no browser".to_owned());
    let why = sign_in(&fake.mcp(), &challenge(&fake), &settings(&broken, None)).unwrap_err();
    assert!(why.contains("could not open your browser"), "{why}");
}

#[test]
fn other_requests_to_the_loopback_address_do_not_end_the_wait() {
    let fake = Fake::start(Opts::default());
    let opened = Mutex::new(Vec::new());
    let inner = browser(&opened);
    // Something else knocks first, as a browser asking for a favicon does.
    let knocking = |address: &str| {
        let redirect = query(address)["redirect_uri"].clone();
        let probe = redirect.replace("/callback", "/favicon.ico");
        thread::spawn(move || {
            let _ = ureq::get(&probe).call();
        });
        inner(address)
    };
    assert!(sign_in(&fake.mcp(), &challenge(&fake), &settings(&knocking, None)).is_ok());
}

#[test]
fn the_kept_sign_in_round_trips_and_is_told_from_a_typed_token() {
    let tokens = Tokens {
        resource: "https://a.example/mcp".into(),
        issuer: "https://a.example".into(),
        token_endpoint: "https://a.example/token".into(),
        client_id: "c".into(),
        client_secret: None,
        access_token: "a".into(),
        refresh_token: Some("r".into()),
        expires_ms: Some(5),
    };
    let kept = tokens.to_kept();
    assert!(kept.starts_with("oauth1:"));
    assert_eq!(
        Tokens::from_kept(&kept).unwrap().refresh_token.as_deref(),
        Some("r")
    );
    assert!(Tokens::from_kept("lin_api_abcdef").is_none());
}

/// Signs in to `fake` and keeps the sign-in in a memory store.
fn signed_in(fake: &Fake) -> (Arc<Memory>, Tokens) {
    let opened = Mutex::new(Vec::new());
    let open = browser(&opened);
    let tokens = sign_in(&fake.mcp(), &challenge(fake), &settings(&open, None)).unwrap();
    let store = Arc::new(Memory::default());
    store.save(&tokens.to_kept()).unwrap();
    (store, tokens)
}

#[test]
fn a_server_signed_in_to_lists_tools_with_the_token_and_not_without() {
    let fake = Fake::start(Opts::default());
    let (store, tokens) = signed_in(&fake);
    let auth = Arc::new(Signed::open("fake", store).unwrap());
    let server = Server::with_auth(&fake.mcp(), auth).unwrap();
    assert_eq!(server.tools().unwrap().len(), 1);
    let last = fake.asked("/mcp").pop().unwrap();
    assert_eq!(
        last.authorization,
        Some(format!("Bearer {}", tokens.access_token))
    );
}

#[test]
fn a_token_that_runs_out_is_renewed_before_it_is_sent_and_the_new_ones_are_kept() {
    let fake = Fake::start(Opts {
        expires_in: 1,
        ..Opts::default()
    });
    let (store, first) = signed_in(&fake);
    let auth = Signed::open("fake", Arc::clone(&store) as Arc<dyn Store>).unwrap();
    // One second of life is inside the margin, so it is renewed at once.
    let now = auth.token().unwrap();
    assert_ne!(now, first.access_token);
    let kept = Tokens::from_kept(&store.load().unwrap()).unwrap();
    assert_eq!(kept.access_token, now);
    assert_ne!(kept.refresh_token, first.refresh_token);
    let refreshed = &fake.asked("/token")[1];
    assert_eq!(refreshed.fields["grant_type"], "refresh_token");
    assert_eq!(refreshed.fields["resource"], fake.mcp());
}

#[test]
fn a_token_the_server_refuses_is_renewed_once_and_the_call_goes_through() {
    let fake = Fake::start(Opts::default());
    let (store, first) = signed_in(&fake);
    let auth = Arc::new(Signed::open("fake", Arc::clone(&store) as Arc<dyn Store>).unwrap());
    let server = Server::with_auth(&fake.mcp(), auth).unwrap();
    assert_eq!(server.tools().unwrap().len(), 1);
    fake.forget_tokens();
    assert_eq!(server.tools().unwrap().len(), 1);
    let kept = Tokens::from_kept(&store.load().unwrap()).unwrap();
    assert_ne!(kept.access_token, first.access_token);
}

#[test]
fn a_refresh_that_fails_says_to_run_add_again_and_leaks_no_token() {
    let fake = Fake::start(Opts::default());
    let (store, first) = signed_in(&fake);
    let auth = Arc::new(Signed::open("fake", store).unwrap());
    let server = Server::with_auth(&fake.mcp(), auth).unwrap();
    assert!(server.tools().is_ok());
    fake.forget_tokens();
    fake.forget_refresh_tokens();
    let why = server.tools().unwrap_err();
    assert!(why.contains("sign-in to fake has ended"), "{why}");
    assert!(why.contains("trice add"), "{why}");
    assert!(why.contains(&fake.mcp()), "{why}");
    assert!(!why.contains(&first.access_token));
    assert!(!why.contains(first.refresh_token.as_deref().unwrap()));
}

#[test]
fn a_sign_in_without_a_refresh_token_ends_plainly() {
    let fake = Fake::start(Opts::default());
    let (store, mut tokens) = signed_in(&fake);
    tokens.refresh_token = None;
    store.save(&tokens.to_kept()).unwrap();
    let auth = Arc::new(Signed::open("fake", store).unwrap());
    let server = Server::with_auth(&fake.mcp(), auth).unwrap();
    fake.forget_tokens();
    assert!(server.tools().unwrap_err().contains("has ended"));
}

#[test]
fn addresses_are_https_or_this_computer() {
    assert!(allowed("https://a.example/x?y=1").is_ok());
    assert!(allowed("http://127.0.0.1:9/x").is_ok());
    assert!(allowed("http://a.example/x").is_err());
    assert!(allowed("https://user:pw@a.example/").is_err());
    assert!(allowed("ftp://a.example/").is_err());
    assert!(allowed("https://a.example/#f").is_err());
}
