# Reminders wait in Trice and show on the Island

A reminder is the first thing a verb leaves behind: it has to come back at a time when the user is doing something else, perhaps after a restart. This decides where reminders wait and how they come back.

Reminders wait in `reminders.json` in Trice's folder, written whole through a file beside it, so a crash never leaves half a list. The instance that runs in the background keeps them on a thread of its own, which sleeps until the next one is due and looks at the clock at least every 30 seconds, so a computer that slept past a reminder still delivers it soon after waking. A reminder that came due while Trice was not running comes back when it starts.

A reminder comes back on the Island, as a pill with what and when, and stays until the next gesture, so a user who was away still sees it. It never takes the keyboard. If it comes due during a gesture, it waits until the gesture is over. Reminders that come due together, such as several missed while the computer was off, stack in one list. A reminders file Trice cannot read is moved aside, never written over.

The `remind` verb names the moment on the user's clock, such as 2026-12-12T15:30; Trice puts the time now in the context it sends the model, so it can count from it. Trice refuses a moment that has passed or lies more than a year ahead. `forget-reminder` is its inverse, and the contract says so: a verb's contract names the verb that undoes it, and Trice refuses to load one whose inverse is missing.

## Considered options

- **The system's notifications: toasts on Windows, the notification center on macOS.** They would survive Trice and come with a history. We rejected them for now: on Windows a toast from an unpackaged app needs a registered app identity and a Start menu shortcut, on macOS a signed app bundle, and Trice runs from source today. They would also put Trice's voice in a second place. They can deliver reminders later, beside the Island.
- **A timer in memory only.** Simplest, but a restart or an update would lose every reminder without a word.

## Consequences

- Trice has to run for a reminder to come back on time: the background instance starts at login (ADR 0006).
- Reminders are the first state a verb leaves behind; uninstalling Trice leaves them in its folder with the log.
