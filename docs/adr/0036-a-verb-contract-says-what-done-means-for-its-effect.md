# A verb contract says what done means for its effect

ADR 0019 has Trice look at the apps after a run whose clicks, typing or keys only the apps can confirm, with a second conversation that never sees the model's words. That check had to invent, per request, what "done" meant. A run that made two paragraphs double-spaced in an open Word file was confirmed from the window, the model said done, and the file on disk never changed. This decides where the meaning of done comes from.

## Decision

**A contract may carry `done`.** It is one plain sentence in `verb.json`: what has to hold for a job that used this verb to be finished, beyond what the verb reported. Only a verb whose report cannot confirm its effect (`confirms_itself` is false: `click`, `click-at`, `type-into`, `press-keys`, `do-steps`) declares one, and a test holds the two together, so a new such verb cannot ship without it. A verb grown from a path (ADR 0031) carries the distinct `done` sentences of its steps.

**The check is handed what it owes.** When it starts, Trice adds a `<done>` part to the check's message with the `done` sentence of every verb that acted successfully, each once. The check holds the work to it. The sentence shared by the five verbs says: a document, spreadsheet or settings file that the app has open from a file is done when the file holds the change, judged from the file (`read-document`) or from the app no longer showing it as modified; a change only on screen is NOT DONE and what is missing is saving it in its own format, unless the user said not to save. The model is told the same in the system prompt, so the check mostly confirms.

**Commands that would write a byte order mark are refused before they are asked.** In Windows PowerShell, `-Encoding UTF8`, `Out-File` and `>` write a mark, which JSON, YAML and TOML parsers reject. `run-command` refuses such a command, naming the file type and a way to write without one, before the user sees a consent for it (`bom.rs`). The guard reads the text of the command, so it can be wrong in both directions: it may refuse a harmless command that reads a JSON file and writes UTF-8 text elsewhere in the same statement, and it cannot see a path built at run time. The first costs the model one turn; the second is covered by the sentence in the verb's `does`.

## Considered options

- **A constant in the check's prompt.** One rule for every request, in prose. It cannot say which verbs it applies to, and it grows into the list of rules ADR 0019 avoided. A field on the contract is attached to the effect that creates the obligation.
- **Have the host save for the model.** A shortcut sent behind the model's back changes the user's file without a step they can see, and the keep-format dialog differs per app.
- **Rewrite the command so it writes without a mark.** The user approves the exact text; a different text runs. Refusing keeps what was approved equal to what runs.

## Consequences

`Contract` gains an optional field; contracts without it keep working. Adding a verb that clicks, types or presses keys means writing its sentence. The sentence is Trice's words to the check, never to the user. `done` says nothing for verbs that confirm themselves, whose reports already are the evidence.
