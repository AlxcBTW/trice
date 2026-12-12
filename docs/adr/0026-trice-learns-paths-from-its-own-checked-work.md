# Trice learns multi-step paths from its own checked work, and shows and forgets them

ADR 0014 lets Trice run a single ask without the model once the model answered the same words alike in two apps. Most repeated work is not the same words: "open Spotify and play", "open Tidal and play". The model chooses the same steps each time and only the value changes. This decides how Trice learns such steps, safely enough to run them without the model, and how the user sees and forgets what was learned.

## What is learned

A **path** is a few steps, each a verb with an input, and the shape of the request that leads to them. It is built from episodes in which the model, asked in the same app, called the same verbs with the same fields. Values that differ between the episodes must be words the user said, in the same place in the same words: each becomes a slot, filled from the new request. Everything else is a constant. A path is typed and nothing else: no text an app, a page or a file wrote, no model words, no coordinates or control numbers. It needs two episodes with different slot values (the same words twice is an action convention), at least one word of the request that is not a slot, no two slots side by side, and at most 8 steps. Text slots take 1 to 4 words, number slots digits. Two active paths matching one request run neither.

Only verbs that act enter a path, in the order they ran. Clicks, typed text and keys are left out of this first slice: they need a selector of the control, checked before each step, not a number from one look.

## From what evidence

An episode counts only if it was asked, answered by the model (not by a convention or a path), every action done, not undone by the user (ADR 0015), the check, where there was one, found it done (ADR 0019), and it is clean (below). A verb that reads its own result back needs no check, so for those the verb's report is the verification. Episodes count for 90 days, as for conventions, and the user can exclude them by forgetting.

## Taint

What the model reads can carry instructions that are not the user's. Research on memory poisoning (a single crafted mail planting a dormant instruction; heuristic filters bypassed by fluent text) shows that detecting such text fails and that refusing to write from untrusted material works. So Trice keeps untrusted material out by construction.

The rule is conservative and deterministic. The user's words and the app's name are trusted. The window's title is not, since a page or a file names it. What a verb reports is trusted only when its contract's permissions are all known to report Trice's own state: opening, reminders, the clock, volume, appearance and typing. A new permission, a verb Trice does not know, reading the web, reading an app's window, a command's output, and what other apps play count as outside. Each episode records which actions read outside and whether the episode is clean. A value the model put into an action that is in the title but was not in the request counts as taken from the title, so it taints too. An episode logged before this was kept has no mark and counts as outside. Tainted episodes never become a path; they may still agree or disagree with one in shadow, since that adds nothing to what the path contains.

The research would let the structure of an app's window (roles, states) count as trusted and only its text as outside. A look's report mixes both, and this slice cannot separate them, so a look counts as outside. Separating them is the first relaxation worth making, and it needs the look to say which of its controls are content.

## Lifecycle

- **Candidate.** Built, never run. It waits a day (the window in which most edits and undos happen) from its newest source.
- **Shadow.** When the model handles a request the path matches, Trice compares what the path would have done with what the model did. No side effects. The model's run must itself be verified. Agreement counts, disagreement or an undo starts the count over.
- **Active**, after 3 agreements in a row, and only if every step is a verb that needs no consent when a convention asks (ADR 0010), reports its own effect and reads nothing from outside. A path with a step that needs consent stays in shadow: promoting it would only add a question the user already gets. Consent for anything that reaches others or cannot be undone is asked at the effect as always (ADR 0013), whatever was learned.
- **Demoted**, back to shadow with the count reset, when the user undoes a run or an agreement, when a run is checked and not done or a step fails, or when the app's fingerprint changes. The fingerprint is where the app runs from, hashed; it names the version for apps in a versioned folder and the move for others. It is empty on macOS for now. Where it is unknown, the check is skipped.

A path run is checked as any run is (ADR 0019); since every verb in a path reads its own result back, that means the actions' own reports. A failed step ends the run, shows its report, and demotes the path, so the next request goes to the model.

## The ledger

`learned.jsonl` is append-only: learned, shadowing, agreed, differed, promoted, used, handoff, demoted and forgot, each with the path's id and the episode ids. A path is not stored. It is built from the log again, and its stage and evidence are a fold of the ledger. A line that says again what an episode already counted for is ignored. Only the background instance writes.

## What the user sees and forgets

`trice learned` lists paths per app: the request with its slots, the steps in plain words, where it stands and what shows it ("ran 7 times, 7 checks passed, 1 undone"). `trice learned forget N` forgets path N of that list. The ledger then excludes the path's source episodes and the episodes whose agreement counted for it, from learning of every kind, so action conventions cannot rebuild it from the same material. A running Trice re-reads the ledger before every path run.

## Measuring the curve

`trice report` shows, per kind of request (the verbs it ran, in order, or an answer in words): requests, the verified share, seconds and tokens per verified success, requests that ran by a path, hand-offs to the model, and the first against the last half of the requests. A request is verified when Trice acted, every action was done, the user did not undo it and a check, where there was one, found it done. Cost counts every request of the kind, failures included. A hand-off is a request the model took while a path was active, or a path run that failed.

## Considered options

- **Let the model write skills.** The text would reach the model later as instructions, which is what a poisoned page needs. Typed artifacts have no field to inject into.
- **Store paths.** A second source of truth beside the log. Building them again costs milliseconds and keeps forgetting and undo exact.
- **Run a candidate once to check it.** On the user's own desktop that acts twice. Shadow compares without acting.
- **Ask the user before each first run (probation).** Left out; shadow plus the consent already asked at effects cover the first slice.

## Not in this slice

Control-level steps with a selector, a precondition and a postcondition per step; lessons per app; edits of a path by the user; a holdout of requests the model answers although a path could (the counterfactual for the curve); one-tap audits of the check; a signed ledger; expiry of idle candidates and re-tests of idle active paths; hand-off in the middle of a run with the finished steps passed on to the model.

## Consequences

Repeated multi-step requests with a changing value answer at once and cost no tokens, after a day and three agreements. A path never has more reach than the verbs in it had: nothing here raises a class. Over-marking costs only what can be learned. The app fingerprint is weak where an app updates in place, and then a stale path is caught by its failed step or by the user's undo.
