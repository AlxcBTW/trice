//! Watching the user do a job once (ADR 0034). Trice only listens while a
//! [`Recorder`] lives; it never operates an app meanwhile.

use std::sync::{Arc, Mutex, PoisonError};

use trice_core::Watched;

use crate::platform;

/// What the user does in any app, from the moment it starts until it is
/// finished. Where the platform cannot watch, [`Recorder::start`] says so.
pub struct Recorder {
    events: Arc<Mutex<Vec<Watched>>>,
    watch: platform::Watch,
}

impl Recorder {
    /// Starts listening to every app.
    pub fn start() -> Result<Self, String> {
        let events = Arc::default();
        let watch = platform::watch(Arc::clone(&events))?;
        Ok(Self { events, watch })
    }

    /// Adds words the user said while watching.
    pub fn say(&self, text: &str) {
        self.push(Watched::Said { text: text.into() });
    }

    /// How many things were seen so far.
    pub fn seen(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Stops listening and hands over what was seen, in order.
    pub fn finish(self) -> Vec<Watched> {
        let Self { events, watch } = self;
        // Listening ends when the subscription is dropped.
        let _ = { watch };
        std::mem::take(&mut *events.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn push(&self, event: Watched) {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
    }
}
