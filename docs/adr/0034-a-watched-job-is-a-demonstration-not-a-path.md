# A watched job is a demonstration, kept as a plain file and run through its anchors

The README promises that Trice can watch the user do a job once and then do the next ones the same way. This decides how Trice watches, what it keeps, and how it runs what it kept, without breaking ADR 0003 (observe only during a gesture) or ADR 0018 (autonomy changes who answers).

## Watching is a gesture that stays open

ADR 0003 limits listening to the time between key press and release, so that nobody is watched without knowing. Watching a demonstration is a gesture the user starts and ends in words: "Watch how I do this one" starts it, a tap of the gesture key or "done" ends it. While it lasts the Island says "Watching" and nothing else; the pill does not fade. Two things hold:

- Trice only listens. It operates no app while it watches, and no request reaches the model.
- Nothing is recorded outside it. The recorder is created at the start and dropped at the end, and what it saw lives in memory until the job is kept.

Speech during watching is not a request. Words held on the key are kept with the step they came before, so the job carries what the user said it was for. "Done" in those words ends watching.

## What is recorded

On Windows, UI Automation events: focus changes, invokes, selections, windows that open and value changes. Each is anchored to its control: app, window title, sort of control (the words of a look), name, automation id and the names of the controls around it. macOS has no recorder yet: `Recorder::start` says that watching works on Windows only for now, and the Mac code compiles.

Typed text comes from the field's value, and only for fields that are not password fields. A field the app calls a password, or whose name or id says password, PIN, token, secret, CVV or the like, becomes a step that is the user's: its text is never read, never stored, and replay stops at it and says so. Spoken words that mention a password are dropped.

Because of the first rule of ADR 0026, nothing an app wrote reaches a model: a demonstration is never sent to one. Control names and window titles are used only to find controls again.

## A demonstration, not a path

ADR 0026's paths are verbs with typed inputs, learned from the model's checked runs, promoted through shadow and agreement. A watched job differs on every point that matters for that design:

- Its steps are controls, which ADR 0026 left out of its first slice because they need a selector and a precondition per step. A demonstration is exactly that.
- It has no model episodes to compare with, so shadow cannot test it, and the user never saw Trice do it.
- The user made it on purpose, once, by showing it. There is nothing to promote.

A routine is a request in words and a schedule; it would have to hold the job as text for the model, and that text is what a poisoned page needs. So a watched job is a new kind, the **demonstration**: JSON with `version`, `name`, `app`, `steps`, `slots`, `runs` and optional `notes`. A step is `{do, anchor, said?, expect?}`; `do` is `click`, `choose`, `type` (with `slot`) or `yours`. A slot is `{label, example}`. The file lives in the `watched` folder of Trice's data folder. It is plain so that a demonstration can later become a verb grown from learned paths (ADR 0031): the steps are already typed, anchored and free of model words, and a slot is already a typed input.

## Slots

With one demonstration there is nothing to compare, so every value the user typed is a slot, named after its field. The values of the demonstration are kept as the slot's example only. A choice from a list is a constant for now; a choice that varies per row needs a second demonstration to tell, and is not in this slice.

## Running it

The user asks in words: "Do add customer: Ben Roth, Bonn; Eva Lutz, Köln." Values are separated by commas, rows by semicolons or lines. Trice reads this itself, without the model, and checks every row against the job before it touches anything.

Each step takes a fresh look at the app's window, and finds its control by kind and name. It acts only if exactly one control matches, it is enabled, and a field takes text. Otherwise the run stops and says which control it could not use. A step with an `expect` waits for the window it opened before going on. A click is judged for reach as any click is (ADR 0017), and one that may send, share or delete asks at the effect in the usual way (ADR 0013, 0018).

The first run of a demonstration (`runs` is 0) shows its steps in words and asks once, whatever the autonomy: the user never saw Trice do this, and a row count of forty makes a mistake forty times as large. After a run that finished, `runs` grows and later runs follow the normal gates only. With autonomy `look`, Trice shows the steps and does not run them.

## Considered options

- **Make it a path.** It would need model episodes it does not have, and would sit in shadow for days for a job the user already proved. Rejected.
- **Make it a routine with a recorded request.** Puts a description of controls in front of the model as instructions. Rejected.
- **Record by pixels or coordinates.** Breaks when a window moves, and cannot check a step before it acts (ADR 0017, 0021).
- **Record all the time and find jobs later.** Ruled out by ADR 0003.

## Not in this slice

macOS recording through AX notifications; recording clicks that apps do not report as an invoke (a mouse hook would catch them); slots found by comparing two demonstrations; reading the rows from a sheet or a mail by the model; editing a demonstration; the `trice` commands to list and forget demonstrations (the files can be read and deleted); a check of the result by Trice's own look (ADR 0019); growing a demonstration into a verb.

## Consequences

The job in the benchmark's "show-once" row has a way to pass on a Windows runner once its input is replayed as events. Replay is only as good as the app's accessibility: a control without a name, or two with the same, stops the run rather than guessing. That is a failure the user sees at row one, not at row forty.
