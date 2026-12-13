# A run that failed at one way tries another before it ends

The system prompt already says to try another way before giving up, and on WindowsAgentArena it did not hold. Runs stopped after one failed route: an archive command that tripped on one hidden file, a spreadsheet write the app's lock refused, a dialog that did not take the text. Each run ended honestly as "not done", while a second route was one call away. Rules that react to what Trice can observe recover more often than leaving it to the model's judgement, which the computer-use recovery literature also finds.

When the model wants to end a run, Trice looks at the steps. If the last step that acts failed, the user refused none of them, and since the first failure the run went only one way, Trice tells the model once to try another way to the same result, or to say which part cannot be done and why. A way is the verb, and for a command its first word, so `Remove-Item` twice is one way and `Remove-Item` then `del` is two. A step that only opens an app, a page or a folder does not count: when that is missing, no other way will find it. The note is in Trice's words only, counted with the other notes in the run's pace, and given at most once per run.

## Considered options

- **The prompt alone.** It was there and did not hold.
- **Refuse to end until a second way was tried.** A task can be truly impossible, and a model held in a run longer tends to claim success to get out. The note allows an honest "cannot be done", and the check still judges any claim (ADR 0019, ADR 0040).
- **Count turns without progress instead.** Trice already nudges a run that repeats itself or stalls; this rule is about the end of a run, when a nudge comes too late.

## Consequences

A run that is truly impossible takes one more short turn to end. A run whose user said no to a step ends at once, as before. The second way still asks for consent at its own effect, so the note never makes Trice do something the user did not agree to.
