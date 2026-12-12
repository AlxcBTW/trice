# The model splits a request into parts, and Trice keeps them apart

"Move my 3 pm, tell the team and mute Slack until 4" is three requests in one breath. The model loop already calls several verbs in a turn, and ADR 0025 starts each as it arrives, so the work happens. What is missing is the structure around it. The user sees a flat list of steps, not three things with three outcomes. A failed step lets the model decide alone whether the next one still makes sense. One answer sums up everything. Learning (ADR 0014, 0026) sees one long episode, which never repeats exactly, so "mute Slack until 4" never forms a path, and one failed part spoils the whole episode as evidence.

## Decision

**The model splits, inside the call it already makes.** Two calls that run nothing are offered next to the verbs. `parts` lists the parts in the user's own words, in the order to do them, with `after` naming the earlier parts whose result one needs. `part` says which listed part the verbs after it belong to. The system prompt asks for `parts` only when the request holds several separate things, and never for one. A request of one part therefore costs no extra model call and no turn; it pays only the two small tool definitions in the cached prefix. Splitting by Trice (a classifier or rules on conjunctions) would be a second model call for every request, or a heuristic that cuts "tell the team the new time" in the wrong place; the model that reads the request is the one that knows where the parts are.

**Dependency is `after`, and Trice enforces it.** Parts run in the order listed, which is a valid order because `after` may only name earlier parts. A verb whose part needs a part that is not done is not run: it comes back to the model as "Not run: part 2 needs part 1 …", and the part shows as failed, or as needing the user when the part it needs is waiting for a yes. Parts that do not depend on it run as usual. A part tried again and done releases what needs it.

**Parts run one after another, on the one thread.** The reasons of ADR 0025 hold: consent, the Island and the log stay simple. The calls that split a request run in the order of the calls, so with the verbs around them. Where Claude's fallback holds acting verbs back until the message ends (ADR 0025), a split call holds back the read-only verbs after it too, since it must come before the verbs it names.

**The Island shows each part.** The run gets a line per part, listed when the model lists them and then kept up to date: waiting, running, done, needs your yes (the user answered no to a question, or none), failed. The steps stay below as before. The time and steps pill still reports the whole request; the two split calls are not counted as steps.

**The outcome names each part.** The model is asked to say what came of each part in its last sentence. After it Trice adds one line of its own for every part that did not finish: "Not finished: move my 3 pm (needs your yes); tell the team (it needs "move my 3 pm")." A failed or waiting part is never lost in a sentence that sounds done.

**Each part is its own request for learning.** The split calls stay in the episode's actions, so the log holds one record of one gesture. When learning reads the log it replaces a split episode with one episode per part, built from the part's words and the actions that ran under it. The parent's reaction (undo) applies to every part. A part is verified on its own, so "mute Slack until 4" counts although "move my 3 pm" failed. Safety rules:

- A part's words must be in what the user said, as a whole phrase; otherwise the part teaches nothing. The words are the user's, never the model's, so they can carry no instruction (ADR 0026, taint).
- Taint is judged per part. The trail now also keeps which actions put in a value only the window's title had. A part is clean when no action of its own read from outside or took a value from the title. An episode that is outside with no action to blame clears no part.
- The check judged the whole request. It stands for a part only when the check found it done, or the part has a step that only the apps can confirm. A part whose steps read their own result back is not held to a check that failed for another part.
- The parts of a split episode get ids next to the parent's, so forgetting a learned path excludes them as it does any episode.

## Considered options

- **One structured call that lists the parts, then a model loop per part as a sub-job.** Isolates failures best, but costs an extra call on every request to find out whether there are several, and each sub-job pays the prefix and its own turns again. Left out; it can come later for requests the model marks as large.
- **Splitting by Trice.** Rules cut "tell the team the new time" apart from the part it depends on, or miss "and" inside a message to send.
- **Concurrent parts.** Independent parts could overlap, but the Island, consent and the keyboard are single. Not now.
- **Marking each verb call with its part.** Would need an extra field in every verb's input schema. A marker call before a part's verbs changes no contract.

## Consequences

A multi-part request is shown as parts, survives one part failing, and says so in words. The model can still ignore the split and just call verbs; the request then behaves as before. The model decides what the parts are, so a poor split costs only presentation and learning, never safety: consent is asked at the effect as always, and nothing here raises an action class. A part's state while the user's question is open still shows as running; "needs your yes" appears once the user has answered no. A part is learned only if its steps went through the model's `part` markers in order; a model that forgets them leaves the episode whole, as before.
