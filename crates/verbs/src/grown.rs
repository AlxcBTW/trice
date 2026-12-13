//! Verbs grown from learned paths (ADR 0031): the contract Trice derives
//! from a path's steps, and the run that goes through them.

use std::sync::Arc;

use trice_core::{ActionClass, Gate, Grown, Origin, gate};

use super::{Ask, Change, Contract, How, Picture, Verb, Verbs};

/// What a grown verb may do: exactly what its steps may, no more.
/// Permissions and hosts are the union of the steps', the class the
/// highest, and nothing declares an inverse, since what the steps changed
/// is recorded by the host and undone from there.
fn contract(grown: &Grown, steps: &[&Contract]) -> Contract {
    let mut permissions = Vec::new();
    let mut hosts: Vec<String> = Vec::new();
    let mut credits: Vec<&str> = Vec::new();
    let mut dones: Vec<&str> = Vec::new();
    for step in steps {
        if let Some(done) = step.done.as_deref()
            && !dones.contains(&done)
        {
            dones.push(done);
        }
        for permission in &step.permissions {
            if !permissions.contains(permission) {
                permissions.push(*permission);
            }
        }
        for host in &step.hosts {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        if let Some(credit) = step.credit.as_deref()
            && !credits.contains(&credit)
        {
            credits.push(credit);
        }
    }
    Contract {
        name: grown.name().to_owned(),
        does: grown.does(),
        input: grown.input(),
        class: steps
            .iter()
            .map(|step| step.class)
            .max()
            .unwrap_or(ActionClass::Reversible),
        permissions,
        hosts,
        credit: (!credits.is_empty()).then(|| credits.join("; ")),
        inverse: None,
        // A path that clicks or types owes what its steps owe.
        done: (!dones.is_empty()).then(|| dones.join(" ")),
    }
}

impl Verbs {
    /// The same verbs and one for each of `grown` whose steps are all
    /// verbs here, whose derived contract holds up, and whose derived
    /// class may run without a word from the user, as a path's steps do
    /// (ADR 0026). A name already taken stays with what had it.
    pub fn with_grown(&self, grown: &[Grown]) -> Self {
        let mut verbs = self.verbs.clone();
        for one in grown {
            let steps: Option<Vec<&Contract>> =
                one.steps().map(|verb| self.contract(verb)).collect();
            let Some(steps) = steps else { continue };
            let derived = contract(one, &steps);
            let fits = gate(derived.class, Origin::Convention) == Gate::Run
                && derived.fault().is_none()
                && !verbs.iter().any(|v| v.contract.name == derived.name);
            if fits {
                verbs.push(Verb {
                    contract: derived,
                    how: How::Grown(Arc::new(one.clone())),
                });
            }
        }
        Self {
            engine: self.engine.clone(),
            desktop: Arc::clone(&self.desktop),
            verbs,
        }
    }

    /// Runs the steps of `grown` for a call with `input`. The first step
    /// that fails ends it, and the error tells the model which steps ran,
    /// so it does the rest itself; what the steps before it changed stays
    /// recorded for undo.
    pub(super) fn run_grown(
        &self,
        grown: &Grown,
        input: &str,
        ask: &Ask,
        changes: &mut Vec<Change>,
        pictures: &mut Vec<Picture>,
    ) -> Result<String, String> {
        let name = grown.name();
        let runs = grown
            .inputs(input)
            .map_err(|why| format!("{name}: {why}."))?;
        let total = runs.len();
        let mut said = Vec::new();
        for (at, (verb, input)) in runs.into_iter().enumerate() {
            let (mut made, mut taken) = (Vec::new(), Vec::new());
            let result = self.run_into(&verb, &input, Arc::clone(ask), &mut made, &mut taken);
            changes.append(&mut made);
            pictures.append(&mut taken);
            match result {
                Ok(report) => said.push(report),
                Err(why) => {
                    let before = match said.is_empty() {
                        true => "Nothing ran before it.".to_owned(),
                        false => format!("Done before it: {}", said.join(" ")),
                    };
                    return Err(format!(
                        "{name} stopped at step {} of {total}, {verb}: {why} {before} \
                         Do the rest yourself.",
                        at + 1
                    ));
                }
            }
        }
        Ok(said.join("\n"))
    }
}
