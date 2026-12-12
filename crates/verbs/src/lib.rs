//! Runs verbs: WebAssembly components that reach the desktop only through
//! the functions their contract permits (ADR 0010).
//!
//! Each run gets a fresh instance with a budget of work and memory, so a
//! verb keeps nothing between runs and cannot hang or exhaust the machine.

use std::sync::Arc;

use serde::Deserialize;
use trice_core::ActionClass;
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};

mod bindings {
    wasmtime::component::bindgen!({ world: "verb", path: "wit" });
}

include!(concat!(env!("OUT_DIR"), "/guests.rs"));

/// Work a run may do. Opening an app takes about 20 000; an endless loop
/// spends all of it in about 10 ms.
const FUEL: u64 = 200_000_000;

/// Memory a run may hold.
const MEMORY: usize = 32 << 20;

/// Entries a run's tables may hold, which fuel alone would not bound.
const TABLE: usize = 10_000;

/// Requests a run may make of the desktop: a verb does one thing, and a
/// runaway one must not open a hundred tabs.
const REQUESTS: u32 = 5;

/// What verbs may ask of the desktop. Trice passes the real desktop and
/// tests a recording one.
pub trait Desktop: Send + Sync {
    /// Opens `url`, already checked to be an http or https address, in the
    /// user's browser.
    fn open_link(&self, url: &str) -> Result<(), String>;

    /// Opens the installed app the user knows as `name`, and returns the
    /// name it goes by.
    fn open_app(&self, name: &str) -> Result<String, String>;
}

/// One thing a verb may ask of the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    /// Open a web page in the browser.
    OpenLink,
    /// Open an installed app.
    OpenApp,
}

impl Permission {
    fn what(self) -> &'static str {
        match self {
            Self::OpenLink => "open links",
            Self::OpenApp => "open apps",
        }
    }
}

/// What a verb declares about itself.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    /// Its name, which the model calls it by.
    pub name: String,
    /// What it does and when to use it, for the model.
    pub does: String,
    /// Its input, as JSON Schema.
    pub input: serde_json::Value,
    /// How far its effect reaches.
    pub class: ActionClass,
    /// What it may ask of the desktop.
    pub permissions: Vec<Permission>,
}

/// The verbs Trice can run.
pub struct Verbs {
    engine: Engine,
    desktop: Arc<dyn Desktop>,
    verbs: Vec<Verb>,
}

struct Verb {
    contract: Contract,
    ready: bindings::VerbPre<Run>,
}

/// What one run of a verb holds.
struct Run {
    desktop: Arc<dyn Desktop>,
    permissions: Vec<Permission>,
    limits: StoreLimits,
    /// Requests made of the desktop so far.
    requests: u32,
}

impl Verbs {
    /// Compiles the verbs that ship with Trice.
    pub fn builtin(desktop: Arc<dyn Desktop>) -> Result<Self, String> {
        Self::load(desktop, BUILTIN)
    }

    /// Compiles verbs from their contracts and components.
    fn load(desktop: Arc<dyn Desktop>, sources: &[(&str, &[u8])]) -> Result<Self, String> {
        let mut config = Config::new();
        // A verb's error goes to the model, which a backtrace would not help.
        config.consume_fuel(true).wasm_backtrace_max_frames(None);
        let engine = Engine::new(&config).map_err(|e| e.to_string())?;
        let mut verbs: Vec<Verb> = Vec::with_capacity(sources.len());
        for (contract, wasm) in sources {
            let contract: Contract =
                serde_json::from_str(contract).map_err(|e| format!("a verb contract: {e}"))?;
            let name = &contract.name;
            if !valid_name(name) {
                return Err(format!("{name:?} is not a verb name"));
            }
            if verbs.iter().any(|v| v.contract.name == *name) {
                return Err(format!("two verbs are called {name}"));
            }
            let ready = prepare(&engine, wasm).map_err(|e| format!("verb {name}: {e}"))?;
            verbs.push(Verb { contract, ready });
        }
        Ok(Self {
            engine,
            desktop,
            verbs,
        })
    }

    /// The contracts of all verbs, for the model to choose from.
    pub fn contracts(&self) -> impl Iterator<Item = &Contract> {
        self.verbs.iter().map(|v| &v.contract)
    }

    /// The contract of the verb called `name`.
    pub fn contract(&self, name: &str) -> Option<&Contract> {
        self.contracts().find(|c| c.name == name)
    }

    /// Runs the verb called `name` on `input`, JSON as its contract
    /// describes. The answer is what the verb says it did; the error says
    /// why it did nothing or stopped, in words the model can act on.
    pub fn run(&self, name: &str, input: &str) -> Result<String, String> {
        let verb = self
            .verbs
            .iter()
            .find(|v| v.contract.name == name)
            .ok_or_else(|| format!("There is no verb called {name}."))?;
        serde_json::from_str::<serde_json::Value>(input)
            .map_err(|e| format!("The input for {name} is not JSON: {e}"))?;

        let run = Run {
            desktop: Arc::clone(&self.desktop),
            permissions: verb.contract.permissions.clone(),
            limits: StoreLimitsBuilder::new()
                .memory_size(MEMORY)
                .table_elements(TABLE)
                .build(),
            requests: 0,
        };
        let mut store = Store::new(&self.engine, run);
        store.limiter(|run| &mut run.limits);
        let stopped = |e: wasmtime::Error| match e.downcast_ref::<Trap>() {
            Some(Trap::OutOfFuel) => format!("{name} ran too long and was stopped."),
            _ => format!("{name} stopped: {}", e.root_cause()),
        };
        store.set_fuel(FUEL).map_err(stopped)?;
        let instance = verb.ready.instantiate(&mut store).map_err(stopped)?;
        instance.call_run(&mut store, input).map_err(stopped)?
    }
}

/// Compiles a component and links it: the desktop functions, and a trap
/// for every other import, WASI included.
fn prepare(engine: &Engine, wasm: &[u8]) -> wasmtime::Result<bindings::VerbPre<Run>> {
    let component = Component::new(engine, wasm)?;
    let mut linker = Linker::new(engine);
    bindings::Verb::add_to_linker::<_, HasSelf<_>>(&mut linker, |run| run)?;
    linker.define_unknown_imports_as_traps(&component)?;
    bindings::VerbPre::new(linker.instantiate_pre(&component)?)
}

/// Whether `name` can name a tool for every model Trice talks to.
fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Whether `url` is a web address, the only kind a verb may open: other
/// schemes start programs or reach files.
fn web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl Run {
    fn may(&mut self, permission: Permission) -> Result<(), String> {
        if !self.permissions.contains(&permission) {
            return Err(format!(
                "This verb has no permission to {}.",
                permission.what()
            ));
        }
        self.requests += 1;
        if self.requests > REQUESTS {
            return Err("This verb asked the desktop too often.".into());
        }
        Ok(())
    }
}

impl bindings::trice::verb::desktop::Host for Run {
    fn open_link(&mut self, url: String) -> Result<(), String> {
        self.may(Permission::OpenLink)?;
        if !web_address(&url) {
            return Err(format!(
                "{url} is not a web address; only http and https links open."
            ));
        }
        self.desktop.open_link(&url)
    }

    fn open_app(&mut self, name: String) -> Result<String, String> {
        self.may(Permission::OpenApp)?;
        self.desktop.open_app(&name)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Instant;

    use super::*;

    /// A desktop that writes down what it is asked and knows one app.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<String>>);

    impl Recorder {
        fn asked(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    impl Desktop for Recorder {
        fn open_link(&self, url: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(format!("link {url}"));
            Ok(())
        }

        fn open_app(&self, name: &str) -> Result<String, String> {
            self.0.lock().unwrap().push(format!("app {name}"));
            if name.eq_ignore_ascii_case("calculator") {
                Ok("Calculator".into())
            } else {
                Err(format!("No app called {name} is installed."))
            }
        }
    }

    fn builtin() -> (Verbs, Arc<Recorder>) {
        let desktop = Arc::new(Recorder::default());
        (Verbs::builtin(desktop.clone()).unwrap(), desktop)
    }

    #[test]
    fn the_builtin_verbs_load_with_their_contracts() {
        let (verbs, _) = builtin();
        let names: Vec<&str> = verbs.contracts().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["open-app", "open-link"]);
        for contract in verbs.contracts() {
            assert_eq!(contract.class, ActionClass::Reversible);
            assert_eq!(contract.input["type"], "object");
            assert!(contract.does.contains("Use it when"));
        }
        assert_eq!(
            verbs.contract("open-link").unwrap().permissions,
            [Permission::OpenLink]
        );
    }

    #[test]
    fn opening_a_link_goes_through_the_desktop() {
        let (verbs, desktop) = builtin();
        let said = verbs.run("open-link", r#"{"url":"https://www.example.com/a?b=c"}"#);
        assert_eq!(said.unwrap(), "Opened example.com.");
        assert_eq!(desktop.asked(), ["link https://www.example.com/a?b=c"]);
    }

    #[test]
    fn only_web_addresses_open() {
        let (verbs, desktop) = builtin();
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:privacy",
            "https://",
            "https://example.com/a b",
            "C:\\Windows\\notepad.exe",
        ] {
            let input = serde_json::json!({ "url": url }).to_string();
            let refused = verbs.run("open-link", &input).unwrap_err();
            assert!(refused.contains("not a web address"), "{url}: {refused}");
        }
        assert!(desktop.asked().is_empty());
    }

    #[test]
    fn opening_an_app_reports_what_the_desktop_says() {
        let (verbs, desktop) = builtin();
        assert_eq!(
            verbs.run("open-app", r#"{"name":"calculator"}"#).unwrap(),
            "Opened Calculator."
        );
        assert_eq!(
            verbs.run("open-app", r#"{"name":"Nope"}"#).unwrap_err(),
            "No app called Nope is installed."
        );
        assert_eq!(desktop.asked(), ["app calculator", "app Nope"]);
    }

    #[test]
    fn wrong_input_is_refused_before_anything_happens() {
        let (verbs, desktop) = builtin();
        let refused = verbs.run("open-app", r#"{"app":"Mail"}"#).unwrap_err();
        assert!(refused.starts_with("Expected {\"name\": ...}"), "{refused}");
        assert!(
            verbs
                .run("open-app", "Mail")
                .unwrap_err()
                .contains("not JSON")
        );
        assert!(
            verbs
                .run("delete-everything", "{}")
                .unwrap_err()
                .contains("no verb")
        );
        assert!(desktop.asked().is_empty());
    }

    #[test]
    fn the_sandbox_holds() {
        let desktop = Arc::new(Recorder::default());
        let verbs = Verbs::load(desktop.clone(), &[PROBE]).unwrap();
        let probe = |what: &str| verbs.run("probe", &format!("{what:?}"));

        let refused = probe("open-app").unwrap_err();
        assert_eq!(refused, "This verb has no permission to open apps.");
        let flooded = probe("flood").unwrap_err();
        assert_eq!(flooded, "This verb asked the desktop too often.");
        assert_eq!(desktop.asked().len(), REQUESTS as usize);
        for what in ["environment", "file", "hoard", "panic"] {
            let stopped = probe(what).unwrap_err();
            assert!(stopped.starts_with("probe stopped"), "{what}: {stopped}");
        }
        let started = Instant::now();
        assert_eq!(
            probe("spin").unwrap_err(),
            "probe ran too long and was stopped."
        );
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());

        // Each run starts fresh, so nothing above lingers.
        assert_eq!(probe("hello").unwrap(), "echo \"hello\"");
        assert_eq!(desktop.asked().len(), REQUESTS as usize);
    }

    /// Prints what loading the verbs and one run cost, and how the probe's
    /// attempts end: `cargo test --release -p trice-verbs -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_loading_and_running_take() {
        let started = Instant::now();
        let (verbs, _) = builtin();
        println!("loading the builtin verbs: {:?}", started.elapsed());
        let mut runs: Vec<_> = (0..200)
            .map(|_| {
                let started = Instant::now();
                verbs.run("open-app", r#"{"name":"Calculator"}"#).unwrap();
                started.elapsed()
            })
            .collect();
        runs.sort();
        println!("one run: median {:?}, slowest {:?}", runs[100], runs[199]);

        let verbs = Verbs::load(Arc::new(Recorder::default()), &[PROBE]).unwrap();
        for what in ["environment", "file", "hoard", "panic", "spin"] {
            let started = Instant::now();
            let said = verbs.run("probe", &format!("{what:?}")).unwrap_err();
            println!("{what} ({:?}): {said}", started.elapsed());
        }
    }

    #[test]
    fn names_fit_every_model() {
        assert!(valid_name("open-link"));
        assert!(valid_name("send_mail2"));
        assert!(!valid_name(""));
        assert!(!valid_name("open link"));
        assert!(!valid_name(&"a".repeat(65)));
    }
}
