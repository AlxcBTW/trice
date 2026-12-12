# Undo puts back what the host recorded, if nothing changed since

The gate (ADR 0010) runs a Reversible action at once because its undoing is meant to be one key away, but there was no such key. ADR 0014 lets an action convention run without the model and cannot tell when one misfired. A contract names its inverse verb (ADR 0012) for the model, when the user asks in words; a key has no model to fill in that verb's input.

Every effect a verb has goes through a host function (ADR 0010), which sees the state before it. So each run keeps a record of what it changed, written by the host, including what a verb changed before it failed: the volume and whether it was muted, light or dark mode, media played or paused where that changed what plays, the very reminder kept or forgotten. Right after an action, the panel offers to undo it, naming what the recorded runs reported: tap the key, then press Ctrl+Z, or ⌘Z on a Mac, before typing anything. Undo puts the changes back in reverse order, each only while the state is still what the action left: if the user has turned the volume since, Trice leaves it and says so. The panel offers it for the latest action only, when it opens within 10 minutes of it and before the next episode.

Asking to undo an action is the user's reaction to it, whether or not everything could still be put back: the log records it as undone, and an undone ask counts against an action convention for its words (ADR 0014), so a convention that misfired is ruled out at once.

What is not recorded is not offered: opening a page, an app, a folder or a mail draft shows the user something to close, and skipping a track has no exact inverse, since going back may restart the track instead.

## Considered options

- **Each verb returns the input for its inverse verb.** Leaves undo to every verb's author; a verb could name an inverse that does not put back what it changed. The host's record cannot disagree with what happened.
- **A second hotkey for undo.** One more key to learn, while Ctrl+Z is already in the user's fingers; the focused app owns it outside the panel.
- **Undo by asking, "undo that".** Needs the model, which sees no earlier turn, and a language.

## Consequences

A Reversible action is one whose changes the host can put back, or one that only shows the user something; a verb cannot claim more. Undo needs no network and no model. Skips and anything that leaves the desktop are not undone by the key.
