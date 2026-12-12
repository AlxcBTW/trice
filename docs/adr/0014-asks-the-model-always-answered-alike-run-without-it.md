# Asks the model always answered alike run without it

ADR 0002 says everything Trice learns is a convention, and ADR 0009 learns the first kind from dictation. This decides the second kind, learned from asks. An ask goes to the model, which reads the words, the app and its window title, and may run verbs. Asked again and again, "next song", "a bit quieter" or "dark mode" each wait a second or more for the model's turn, need the network and cost tokens, though the model always does the same thing.

Trice learns an action convention from the log: the same words, ignoring case and the punctuation that ends a sentence or quotes a word (a sign such as the minus in "volume -10" counts), asked in the last 90 days in at least two apps, and answered by the model every time with the same verbs and inputs, all of them done. Any other outcome for those words, such as other actions, an action that failed or was undone (ADR 0015), or an answer in words, rules it out. For that, every ask is logged: an answer in words the user read and did not insert, too. When the user asks those words again, Trice runs the actions itself, and the Island shows their reports as it does after the model's actions. Only verbs that act, rather than look something up for an answer, and only those whose class lets them run through a convention without a word from the user (Reversible, by the gate in ADR 0010) run this way; otherwise the model is asked as before. At most 64 are kept, those that saved the most model turns first.

An episode a convention answered is not evidence for one, so a convention expires 90 days after the model last answered its words; then the model answers them again until the evidence forms anew. A run of the convention that fails, such as opening an app that is gone, shows its report and rules the convention out, so the next ask goes to the model. Two apps are required because the model also sees the app and its title: agreement across apps shows that the words alone chose the action.

## Considered options

- **Remember the action per app.** Learns sooner, but runs an action in a context the model may have read differently, such as a window title it used.
- **Ask the model in the background whether a convention still holds.** Costs the turn the convention saves.
- **Let the model write conventions**, such as "quiet means 20 %". It would create them without replay, which ADR 0002 rules out.

## Consequences

Frequent commands answer at once, and keep working without a network or a model once learned. Trice cannot yet tell when such a convention misfires: the user's next ask is not read as a reaction to it. The two-app rule and the Reversible-only gate keep the cost of a misfire to an effect the user can reverse.
