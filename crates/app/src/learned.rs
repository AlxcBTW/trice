//! What Trice learns from its own checked work (ADR 0026): the verbs'
//! rules for it, the learning itself, and the commands that let the user
//! see and forget what was learned.

use std::sync::{Mutex, PoisonError};

use trice_core::part::{expand, is_marker};
use trice_core::{
    Action, Conventions, Entry, Gate, LearnedPaths, Ledger, Log, Origin, Rules, Trail, What,
    excluded, fingerprint, gate,
};
use trice_verbs::{Contract, Verbs};

use crate::Paths;
use crate::gesture::{Desktop, unix_ms};

/// Learning reads the log and the ledger and then writes to the ledger,
/// which two at once would write twice.
static LEARNING: Mutex<()> = Mutex::new(());

/// Runs `then` with what Trice knows of `verbs`.
fn with_rules<T>(verbs: &Verbs, then: impl FnOnce(&Rules) -> T) -> T {
    let acts = |verb: &str| verbs.contract(verb).is_some_and(Contract::acts);
    // A path may run on its own only through verbs that need no consent
    // when no one but a convention asks, that report their own effect,
    // and that read nothing from outside.
    let alone = |verb: &str| {
        verbs.contract(verb).is_some_and(|contract| {
            contract.acts()
                && gate(contract.class, Origin::Convention) == Gate::Run
                && contract.confirms_itself()
                && !contract.reads_outside()
        })
    };
    then(&Rules {
        acts: &acts,
        alone: &alone,
    })
}

/// Whether `verb` may run in a learned path without the user's word, now.
pub fn alone(verbs: &Verbs, verb: &str) -> bool {
    with_rules(verbs, |rules| (rules.alone)(verb))
}

/// What an episode of `actions` for `request` in a window called `title`
/// read: a verb Trice does not know counts as reading from outside.
pub fn trail(verbs: Option<&Verbs>, request: &str, title: &str, actions: &[Action]) -> Trail {
    Trail::observe(request, title, actions, |verb| {
        verbs
            .and_then(|verbs| verbs.contract(verb))
            .is_none_or(Contract::reads_outside)
            // The calls that split a request run nothing and read nothing.
            && !is_marker(verb)
    })
}

/// The fingerprint of an app that runs from `build`, if the platform said.
pub fn build(build: &str) -> Option<String> {
    (!build.is_empty()).then(|| fingerprint(build))
}

/// Learns from the log and the ledger: the conventions, and the paths,
/// with what the log shows that the ledger does not know yet written to
/// the ledger when `record` is set. Only the background instance records.
pub fn learn(
    paths: &Paths,
    verbs: Option<&Verbs>,
    record: bool,
) -> Result<(Conventions, LearnedPaths), String> {
    let _alone = LEARNING.lock().unwrap_or_else(PoisonError::into_inner);
    let episodes = Log::read(&paths.log).map_err(|e| format!("the log could not be read: {e}"))?;
    // A request that held several parts teaches as one request per part
    // (ADR 0035).
    let episodes = expand(episodes, &|verb| {
        verbs
            .and_then(|verbs| verbs.contract(verb))
            .is_some_and(Contract::confirms_itself)
    });
    let entries =
        Ledger::read(&paths.ledger).map_err(|e| format!("the ledger could not be read: {e}"))?;
    // What the user forgot is no evidence for anything, conventions too.
    let forgotten = excluded(&entries);
    let usable: Vec<_> = episodes
        .iter()
        .filter(|e| !forgotten.contains(&e.started_at_ms))
        .cloned()
        .collect();
    let conventions = Conventions::learn(&usable, unix_ms());
    let Some(verbs) = verbs else {
        return Ok((conventions, LearnedPaths::default()));
    };
    let (learned, pending) = with_rules(verbs, |rules| {
        LearnedPaths::learn(&episodes, &entries, unix_ms(), rules)
    });
    if record && !pending.is_empty() {
        Ledger::open(&paths.ledger)
            .and_then(|mut ledger| ledger.append(&pending))
            .map_err(|e| format!("the ledger could not be written: {e}"))?;
    }
    Ok((conventions, learned))
}

/// Whether the user forgot path `id`, as the ledger says now. A ledger
/// that cannot be read counts as forgotten: nothing runs on doubt.
pub fn forgotten(paths: &Paths, id: u64) -> bool {
    let forgot = |entries: Vec<Entry>| {
        let last = entries.iter().rposition(|e| e.path == id);
        last.is_some_and(|at| matches!(entries[at].what, What::Forgot { .. }))
    };
    Ledger::read(&paths.ledger).map_or(true, forgot)
}

/// The verbs, loaded to read what they are; they run nothing.
fn verbs() -> Result<Verbs, String> {
    Verbs::builtin(std::sync::Arc::new(Desktop::new(None, None)))
        .map_err(|e| format!("the verbs could not load: {e}"))
}

/// `trice learned`: what Trice learned, app by app.
pub fn list(paths: &Paths) -> Result<(), String> {
    let (_, learned) = learn(paths, Some(&verbs()?), false)?;
    if learned.is_empty() {
        println!(
            "Nothing learned yet. Trice learns a path when the model, asked in two different \
             ways, such as for two different apps, does the same steps and Trice checks them."
        );
    } else {
        print!("{learned}");
        println!("\nForget one with: trice learned forget NUMBER");
    }
    Ok(())
}

/// `trice learned forget N`: forgets the path numbered `n` in the listing,
/// and with it the episodes it was learned from.
pub fn forget(paths: &Paths, n: &str) -> Result<(), String> {
    let n: usize = n
        .parse()
        .map_err(|_| format!("{n:?} is not a number from the list; see `trice learned`"))?;
    let (_, learned) = learn(paths, Some(&verbs()?), false)?;
    let path = learned
        .get(n)
        .ok_or_else(|| format!("there is no learned path {n}; see `trice learned`"))?;
    let said = path.said();
    let entry = learned
        .forget(n, unix_ms())
        .ok_or("the path could not be forgotten")?;
    let What::Forgot { excluded } = &entry.what else {
        return Err("the path could not be forgotten".into());
    };
    let count = excluded.len();
    Ledger::open(&paths.ledger)
        .and_then(|mut ledger| ledger.append(&[entry]))
        .map_err(|e| format!("the ledger could not be written: {e}"))?;
    println!(
        "Forgot \u{201c}{said}\u{201d}, and the {count} requests it stood on will not teach \
         Trice anything again. A running Trice stops using it at once."
    );
    Ok(())
}
