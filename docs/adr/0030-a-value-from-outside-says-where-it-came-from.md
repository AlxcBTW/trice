# A value from outside says where it came from, and autopilot does not answer for it

ADR 0026 marks an episode that read outside text, so that learning never uses it. That protects what Trice learns, not what it does now. A page the model reads can tell it to mail the page's own address, or a mail can swap the account an invoice is paid to. Defenses that only instruct the model fail against such text (RedTeamCUA measured about half of attacks succeeding with a defensive system prompt, and a detection classifier catching none), while deterministic rules hold (CaMeL, FIDES, SA-CUA). This extends the mark from "this run read from outside" to "this argument came from outside".

## Decision

The model sits between a read and an effect, so a value's path through it cannot be followed. Trice matches instead, in `trice_core::Provenance`, with no model words involved.

- **What is kept.** Each read that returns text from outside (a verb whose contract `reads_outside`, as in ADR 0026) is searched for values, and each value is kept with its source in words: a page on a host, the app's window, a file's path, or the verb. The window's title counts as outside text, as it does for Taint. The user's request and selection are the user's words.
- **What is a value.** Mail addresses, web addresses, IBANs, phone and account numbers (7 digits or more), amounts (a number next to a currency, or a number under a name such as `amount`), and identifiers (10 characters or more with letters and digits). Case, spacing, scheme, `www.`, number formats (1.250,00 and 1,250.00) and IBAN grouping are normalized. Dates are left out.
- **When it is checked.** When an effect asks for consent, its arguments are searched for values that were read from outside and that the user did not say. A value counts as said when its key is among the user's, or when its letters and digits appear in the user's words. A selection counts as said, although it may have come from a page: the user chose it.
- **What follows.** The question names the origin first ("The address billing@example.com came from a mail from Sam in Outlook.") and is marked `outside`. Under autopilot a Shared effect with such a value asks as it would under ask. Irreversible effects asked anyway (ADR 0018). Reversible effects do not ask, so nothing changes for them.
- **Steps before the effect.** Typing an address and then clicking Send are two steps, and the click's arguments hold no address. An acting verb whose arguments held outside values therefore carries them on, and a later question in the same run names them too.

The autonomy rule stays in one place: `Consent::asks(autonomy)`. Neither a verb nor the model can clear the mark; it is set where the verb is called, from what the run read.

## Considered options

- **Ask the model which values are tainted.** The attacker writes to the same model.
- **Detect injected instructions.** A classifier caught none in the study cited above.
- **Match long phrases as well.** A summary mailed on request quotes the page for good reason; it would raise an alarm each time. Values are the part an attacker needs exact.
- **Treat every read as taint for every effect.** Every question would carry a warning and none would be read.

## Consequences

- A value the model invents, or builds from parts, matches nothing and is not named. The question still shows the call as it is sent. A value the user said and a page also has never alarms.
- An address the user only named by person ("mail Bob") and the model found on a page is named, which is right: the user can check it.
- A value the model changes in form beyond normalization escapes the match. This narrows the gap and does not close it. Obfuscated values ("a [at] b.example") are not read.
- Under autopilot, tasks that send to an address found on a page now ask. That is the intended cost.
