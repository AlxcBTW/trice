# The Island hangs from the screen edge, and answers stay in it

The Island used to be a dark, slightly translucent card that floated 10 px below the top of the screen. Its panel's footer had two more controls: a chip that switched where Trice works (ADR 0039), and Insert, which typed the answer into the app the panel was opened from. A card floating above the app reads as one more window. Neither control was the thing the user came for.

Now on Windows the Island hangs from the top edge of the screen. It is solid black, its top corners flare out into the edge, and only its lower corners are round, so it reads as part of the screen and not as a window on it. On macOS the menu bar holds that edge, so the Island keeps floating below it, rounded all round. The small Island grows out of the edge for listening, working and outcomes.

The open Island, from the top down:

- **A row** with the app it was opened from, the keys to speak and to close, and a ring for the job: dashed with nothing to do, turning while Trice works, then a mark for how it ended.
- **The field.** While Trice thinks, three dots and "Thinking" take its place.
- **One line** with what was asked and Trice's short words.
- **A card** that holds what is more than a line: the run's steps under one line that sums them up, a long answer set as prose, a question for consent, or a problem. The card's foot has the buttons: Undo, Cancel and the act, or Close. The Island widens while a card has something in it.

An answer is read in the Island. To put words into an app, the user asks Trice to, as a job. That job goes through the verbs, the place and consent like any other. Where Trice works is set with `trice config set TRICE_PLACE background` (or `view`), not from the panel.

## Considered options

- **Keep the floating card.** It is a window over the app the user is working in, and it moves the eye away from the edge where the key's feedback has always been.
- **Keep Insert.** It is a second way to act, beside the job, that is not held to the place and is not undone with the job. "Put that into the mail" does the same through the verbs, with the same consent.
- **Keep the place chip in the panel.** It is a setting changed rarely, shown on every question, and it competed with the one thing to do. A setting belongs with the settings.

## Consequences

While the Island shows on Windows, it covers the middle of the top edge, where a maximized window shows its title. ADR 0039's chip and ADR 0011's inserted answer no longer exist; the rest of those decisions stands.
