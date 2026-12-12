# Verbs start as they arrive, and Trice notes a run that stalls

A real request, "open Spotify and play my playlist", took 26 seconds with seven verbs. Nobody knew how much of that was the model waiting to begin, the model writing, the verbs, or the check. Long runs have a second problem: a model that goes round in circles, or loses what it already did, burns turns until the limit of 40.

## Decision

**Pace is measured.** Each model call records the time to its first event, to its first words or named verb, and to its last event, and the tokens it wrote to the cache. Each verb records how long it ran. The check's time is kept apart, its model calls and its looks together. The episode keeps the sums as `pace` (written only when a model was asked), and `trice report` prints the medians: "Time per request: model 14.2 s (first token 2.1 s), tools 3.4 s, check 6.0 s". The first token is an average per call. Time a verb spent running while its call still streamed is not counted as the model's.

**A verb starts when its call is whole.** The stream is read for the verb's name, which the Island shows at once as a step, and for the end of its input: `content_block_stop` for Claude; for services in OpenAI's format the moment the next call begins or the message ends, since nothing marks the end of one call's arguments. A whole call runs while the model writes the next, one at a time and in the order the model wrote them. Consent is asked inside the verb, so running in order is enough to keep it before any effect. The conversation is built as before: the assistant message as it streamed, then one message with every result in the order of the calls. What ran early is matched to the calls of the finished message; nothing earlier is edited or reordered.

Claude's server-side fallback can drop the calls of a declined attempt. A verb that acts therefore waits for the end of the message whenever fallbacks are on, which they are for the default model, and the calls after it wait too. Only verbs that find something out start early then. Services without that fallback start every verb early. If the stream breaks or is cut off after a verb ran, the action stands in the log.

**A stalled run is told so.** After each turn Trice counts the same call with the same input and the same result in a row (3), and turns in a row without an action that worked and told something not reported before (5). Either appends Trice's own words to the next user message: the verb's name and the count, then "change your approach, or stop and tell the user plainly what blocks you". A run hears this at most three times; after that the turn limit decides. The thresholds follow the loop breakers in published desktop agents, which act at two to three repeats; three leaves room for a call made twice on purpose.

**A long run gets a progress note.** A run past eight turns, or one that has opened or looked at a second app, gets a note of Trice's own writing after a turn, and again every four turns: the request, the last ten steps as "what it did (worked or failed)", and how many clicks, typing or key steps have not been looked at since the last look. It is appended as words after the results, never an edit. In a test a note of ten steps is under 250 tokens. Task-state notes helped long, multi-app runs and hurt short ones in the published work, hence the gate.

Neither kind of note repeats what a verb reported. Those words came from an app or a page, and in a message of Trice's own they would speak with the user's voice.

## Considered options

- **Run only verbs that find something out early.** Safe, but most verbs of a run click or open, so little would be gained. Only the fallback case is limited this way.
- **Run verbs on another thread while the stream is read.** Saves the time the stream waits while a verb runs. The model streams into the connection's buffer meanwhile, and one thread keeps consent, the Island and the log simple.
- **Ask the model to write its own checklist.** A model forgets to update it. Trice writes the note from what ran.
- **Per-message effort and fast mode.** Both could make turns faster, and per-message effort has to be appended once and never moved. Neither has an eval on Trice's own tasks yet; with the pace measured, the report shows what they would have to beat. Not built.
- **Compaction or clearing old results.** Models that keep thinking blocks need an append-only history, so the client never shortens one. Server-side clearing starts at about 100,000 tokens, far above what a run reaches.

## Consequences

The first request after this change shows where the time goes. A call that streams several verbs saves the time of all but the last. With the default model, most acting verbs still wait for the message to end until fallbacks are shown not to drop a call after it was whole. The notes add a few hundred tokens to the long runs that get them, once per four turns, after the cached prefix.
