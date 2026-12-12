# Undo puts back the whole job, and names what cannot come back

ADR 0015 offers undo for the latest action. What that covered, precisely: the host's record of every run of the user's latest panel gesture, kept as one flat list, put back newest first, and ended at the first change that could not be put back. Steps the host does not record were not in the list at all, so undo said nothing about them; the user learned that a mail had gone out, or that a track had been skipped, from nothing. A routine's run was never offered (ADR 0022). Ctrl+Z, or ⌘Z, is bound by the panel only: it is taken from the field while the Undo button shows and nothing is typed. Outside the panel the focused app owns it, and that stays.

## A job, and its steps

A **job** is every action of one request: one panel run or one routine run, including the actions a convention (ADR 0014) or a path (ADR 0026) ran. Each run of a verb that acts is a **step**, kept in order with what it reported, its class (ADR 0010) and what the host recorded. A step is in the job if it changed something the host recorded, or went through and is not recorded: its class is Shared or Irreversible, or its permissions let it change what the host does not see (clicks, typed text, keys, commands, media, calls to a server). Opening a page, an app, a folder or a mail draft shows the user something to close and is no step; neither is a verb that only finds something out, a run that failed, or one the user refused.

## Undo walks the job

Undo takes the steps newest first. Each step puts back its changes newest first, each only while the state is still what the step left. A step that cannot be put back is skipped and named, and the walk goes on, so what can come back does. The horizon is every step that stays: Shared, Irreversible, not recorded, or changed since. Before anything is put back, Trice looks at the desktop and builds the horizon. A later change to the same thing, such as the volume, vouches for the earlier ones, since it is put back first. A reminder or a routine is checked when it is put back, since only Trice's own store knows.

- If the horizon is empty, undo runs at once, as it did for one action.
- If it is not, the panel asks in Trice's words, with the consent question of ADR 0013: "Put back 2 of 4 steps?", then what stays ("Emptied the Recycle Bin: 23 items (1.2 GB) deleted for good. It cannot come back.") and "The other 2 steps come back." The answer is the user's yes or no; no leaves the panel as it was, with undo offered again, and logs nothing.
- If nothing comes back at all, undo runs and says why.

The Island names the outcome: "Put back all 3 steps." or "Put back 3 of 4 steps." followed by what stayed. A job of one step says what that step put back, as before.

## The log

The user's yes to undo is their reaction to the job: the log records the episode as undone, however much came back, as in ADR 0015. A job is one episode, so one reaction counts against an action convention for its words (ADR 0014) and demotes a path that ran it (ADR 0026). A no leaves the log alone.

A routine's job is offered too, when the user's own latest gesture is not offered at that moment, so the key keeps belonging to the user's gesture (this changes ADR 0022's last sentence on undo).

## Considered options

- **Undo only if the whole job can come back.** Safe, and useless the moment one mail has gone out: the user is left with every step.
- **Put back what can come back and say so afterwards.** Quick, but a user who presses a key learns what stays only after the rest has moved; the question first lets them keep a job whole.
- **Ask every time.** Takes the one-key promise away for the common job that comes fully back.
- **A second key for undoing a job.** One more key to learn; Ctrl+Z is already in the user's fingers.

The idea of a horizon beyond which a job cannot be rewound, with the steps before it put back, comes from unring, a pre-alpha Python library. Competitor research found no product with a one-key undo at all.

## Consequences

Jobs that operate apps (clicks, typed text) have steps with nothing recorded, so their undo asks before it puts back the little that is recorded. That is the truth about them. A verb that records its changes through the host moves a step out of the horizon and makes the question rarer. A step's words in the question are what the verb reported; they are never shown to the model.
