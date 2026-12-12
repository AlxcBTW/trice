//! What an action changed in an app's window, as the model reads it
//! (ADR 0024).

use crate::look::{Control, Look};

/// The most controls the effect lists in each of its three parts.
const LISTED: usize = 25;

/// What changed from the look `before` an action to the look `after` it,
/// in words: the title if it changed, the controls that appeared with
/// their numbers in `after`, those that went away, and those whose value
/// or state changed. When that would run longer than `after` itself, as
/// with a new page or another window in front, it is `after` whole.
pub fn effect(before: &Look, after: &Look) -> String {
    let whole = || format!("The window changed a lot. It now reads:\n{}", after.text());
    if before.app != after.app {
        return whole();
    }
    // Pair each control with the one of the same sort and name that
    // stands in the same place among its namesakes.
    let key = |c: &Control| (c.kind, c.name.trim().to_owned());
    let mut free: Vec<bool> = vec![true; before.controls.len()];
    let mut paired: Vec<Option<usize>> = Vec::with_capacity(after.controls.len());
    for control in &after.controls {
        let found = (0..before.controls.len())
            .find(|&i| free[i] && key(&before.controls[i]) == key(control));
        if let Some(i) = found {
            free[i] = false;
        }
        paired.push(found);
    }

    let mut appeared = Vec::new();
    let mut changed = Vec::new();
    let mut moved = false;
    for (i, control) in after.controls.iter().enumerate() {
        match paired[i] {
            None => appeared.push(after.numbered(i, control).trim_start().to_owned()),
            Some(was) => {
                moved |= was != i;
                let old = before.controls[was].details();
                if old != control.details() {
                    let old = if old.is_empty() { " plain" } else { &old };
                    let line = after.numbered(i, control);
                    changed.push(format!("{} — was{old}", line.trim_start()));
                }
            }
        }
    }
    let gone: Vec<String> = (0..before.controls.len())
        .filter(|&i| free[i])
        .map(|i| before.controls[i].called())
        .collect();

    let mut text = String::new();
    if before.title.trim() != after.title.trim() {
        text.push_str(&format!(
            "The title is now “{}”, was “{}”.\n",
            after.title.trim(),
            before.title.trim()
        ));
    }
    section(&mut text, "Appeared", &appeared);
    section(&mut text, "Gone", &gone);
    section(&mut text, "Changed", &changed);
    if text.is_empty() {
        return "Nothing in the window changed.".into();
    }
    if moved {
        text.push_str("Controls below a change may have new numbers; those listed are current.");
    } else {
        text.push_str("All other numbers are as before.");
    }
    if text.chars().count() >= after.text().chars().count() {
        return whole();
    }
    format!("What changed in the window:\n{text}")
}

/// Adds `items` under `name`, one a line, as many as are listed.
fn section(text: &mut String, name: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    text.push_str(&format!("{name}:\n"));
    for item in items.iter().take(LISTED) {
        text.push_str(&format!("{item}\n"));
    }
    if items.len() > LISTED {
        text.push_str(&format!("… and {} more.\n", items.len() - LISTED));
    }
}
