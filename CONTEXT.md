# Trice

Open-source personal AI for Mac and Windows. This is the project's vocabulary; use these words in code, docs and conversation.

## Interaction

**Gesture**:
One interaction: hold a key and speak, or tap it and type, and Trice does what was said.
_Avoid_: command, prompt, session

**Island**:
Trice's only surface, at the top of the screen. It shows a gesture's progress and outcome, and opens to take a question and show its answer.
_Avoid_: widget, overlay, popup, notch, window

**Answer**:
What Trice says in words for a gesture: what it is about to do, and what came of it or the reply to a question. Words that reply are read in the Island; to put them into an app, the user asks for it as a job.
_Avoid_: response, reply, completion

**Run**:
What the Island shows of a gesture while Trice carries it out: its words and each step, a verb as it starts and what it came to, in order.
_Avoid_: transcript, trace, chat

**Intent**:
What the user wants from one gesture.
_Avoid_: command, task, request

**Part**:
One of the separate things a single request asks for, such as "mute Slack until 4" in "move my 3 pm, tell the team and mute Slack until 4". The Island shows each with its own state. A part that needs another waits for it, and a part that fails or waits for the user's yes stops no part that does not need it. For learning, each part is a request of its own.
_Avoid_: task, subtask, job

**Episode**:
One gesture from key press to outcome, together with the user's reaction to it.
_Avoid_: interaction, turn, session

**Outcome**:
How an episode ended: the result landed, nothing was recognised, the press was too short to count, or something failed.
_Avoid_: result, response, status

**Reaction**:
What the user did with an outcome: accepted it, edited it, or undid it.
_Avoid_: feedback, rating

**Effort**:
What an accepted intent cost the user, in words, seconds and corrections.
_Avoid_: latency, cost

**Pace**:
Where the time of one request went: the model's calls up to their first words and in all, the verbs, and the check. It is kept with the episode and summarised by `trice report`.
_Avoid_: latency, performance, profile

**Budget**:
How many turns one run may take. The model is told it with the request, hears it run out at half and when ten and five are left, and is told before its last turn to say what is done and what is left.
_Avoid_: limit, quota, cap

**Note**:
Words Trice itself adds to a run for the model, never in place of what is already there: that it repeats itself or makes no headway, how a long run stands, or how much of its Budget is left. It holds no words a verb read from an app or a page.
_Avoid_: hint, reminder (a Reminder is for the user), summary

## Capabilities

**Verb**:
The smallest capability: one action with a verb contract, running in a sandbox.
_Avoid_: tool, skill, plugin, connector, integration

**Verb contract**:
The declared input and output types, permissions, inverse and replay cases of a verb.
_Avoid_: manifest, schema, spec

**Done sentence**:
What a verb's contract says must hold for a job that used it to be finished, when its own report cannot confirm the effect, such as that a document open from a file is changed only once the file holds it. The check is handed it (ADR 0036).
_Avoid_: postcondition, assertion

**Inverse**:
The verb that undoes another verb's effect. A verb that only shows the user something, such as opening a link, needs none: the user closes what was opened.
_Avoid_: undo handler, rollback

**Undo**:
Putting back what a job changed, newest step first, from Trice's own record of it, one key away right after the job. It puts back only what is still as each step left it, and names what stays.
_Avoid_: revert, rollback, inverse (the inverse is a verb the model calls)

**Job**:
Every action of one request: one panel run or one routine run, including those a convention or path ran. Undo takes it as a whole.
_Avoid_: batch, transaction, task

**Horizon**:
What of a job undo cannot put back: steps that reached other people, cannot be undone, were not recorded, or changed since. The panel names it and waits for the user's yes before putting back the rest.
_Avoid_: limit, boundary

**Permission**:
One thing a verb may ask of Trice, such as opening a link or fetching from a host its contract names. A verb has only the permissions its contract declares.
_Avoid_: capability, scope, grant

**Action**:
One run of a verb during an episode: which verb, with what input, and what it reported.
_Avoid_: call, invocation, tool call

**Reminder**:
Something the user asked to be reminded of at a moment they named. It waits in Trice and comes back on the Island at that moment.
_Avoid_: alarm, notification, timer

**Routine**:
A request in the user's own words and when it repeats, at a time on chosen days or every so often. Trice does it at those times as if the user had asked it then, and shows it on the Island.
_Avoid_: schedule, cron job, automation, macro

**Credit**:
The line that names where the data a verb found comes from, shown with every answer that used it, as the data's licence asks.
_Avoid_: attribution, citation, source

**Action class**:
How far a verb's effect reaches: Reversible (only the user, with an inverse), Shared (visible to other people) or Irreversible.
_Avoid_: risk level, severity

**Consent**:
The user's yes to one effect that cannot be undone or that other people will see, given on the Island after Trice has said, in its own words, what will happen.
_Avoid_: approval, confirmation, permission (a Permission is what a verb may ask of Trice)

**Plan**:
The effects of one run that need the user's yes, previewed from the live system and shown together at the end, so that one yes runs them in order. Each is asked again on its own if its preview is no longer what the user saw.
_Avoid_: queue, batch, to-do list

**Needs you**:
The count the Island shows of questions for consent that wait for the user, such as a routine's while they are away. It goes down as they are answered.
_Avoid_: notification, unread, inbox

**Change**:
What the user rewrites in a question for consent before saying yes: a command, or the text of a message. What they wrote is what runs, and the log marks the action as changed by the user. Nothing else in a step can be changed.
_Avoid_: edit (a Reaction can be an edit of inserted words), override

**Check**:
Trice looking, on its own and without the model's words about the result, at what a run left in the apps, and judging whether the task was done, not done, or cannot be told.
_Avoid_: verification, validation, review, eval

**Command**:
What Trice gives the computer's own shell to do, carried out only after the user has seen it exactly as written and said yes.
_Avoid_: script, terminal, shell (the shell is what runs it)

**Selection**:
The text the user had selected in their app when they pressed the key. It goes along with every request of that gesture as information, never as an instruction.
_Avoid_: clipboard, highlight

**Look**:
What Trice reads of one app window at one moment: its title and its controls in reading order, each numbered for the model to name, with what the user is dealing with first and cut to a budget of tokens; what is left out is counted and can be searched.
_Avoid_: screenshot, snapshot, tree, DOM

**Grid**:
A control of a look that holds cells in rows and columns, such as a sheet, or one of its cells. Text goes into a grid cell by cell, as a person fills a sheet: a tab moves one cell on and a line break to the next row.
_Avoid_: table (the control's kind), spreadsheet (the file), range

**Effect**:
What an action changed in the app's window, which Trice reads once the window has settled and adds to the action's report: controls that appeared, went away or changed, or the whole new look when the window changed a lot.
_Avoid_: result, diff, feedback

**Batch**:
Several steps in one app that Trice does from one look. Each step is checked against the live window right before it runs, the batch stops at the first that fails, and one report says how far it got and what the steps changed.
_Avoid_: macro, script, sequence

**Wait**:
Trice reading an app's window again and again until it reaches a state the model named, such as a control appearing or going away or the title changing, within a time limit.
_Avoid_: sleep, delay, polling

**Picture**:
A picture of one app window at one moment, taken only when its look shows too little, scaled down for the model to read. The model points at a place in it, and Trice asks the user before it clicks there.
_Avoid_: screenshot, snapshot, capture

**Drag**:
Holding a mouse button down at one point of a picture, moving along a path of points and letting go, as drawing, selecting text, moving a slider or moving a file need. Trice always lets the button go again, and asks the user before it, telling the route by place in the picture.
_Avoid_: swipe, gesture (a gesture is the user's key)

**Reach**:
How far clicking a control or pressing keys in an app may go beyond the user, judged by Trice from the control's own name: it stays with the user, reaches other people, or changes something for good.
_Avoid_: risk, impact, severity

**Autonomy**:
How much Trice does on its own, as the user set it: look only, ask first, or autopilot. It changes who answers a question for consent and how often, never whether an effect that cannot be undone asks.
_Avoid_: mode, permission level, trust level

**Place**:
Where Trice works, as the user set it: in view, where it may take the mouse and keyboard, or in the background, where it acts only through the apps' own controls. A routine always works in the background.
_Avoid_: mode, focus, headless

**Loan**:
The user's yes to take the screen, asked at a step that needs the mouse or keyboard while Trice works in the background. It lasts for the rest of the job, or for one step in a routine.
_Avoid_: override, permission (a Permission is what a verb may ask of Trice)

**Document**:
A file the user works with that Trice reads or changes directly: text, CSV, XLSX, PDF or DOCX. What a document says is data from outside Trice and counts as taint; a change to one keeps what it held, so Undo can put it back.
_Avoid_: attachment, sheet (a sheet is one tab of a workbook)

**Server**:
An MCP server the user added with `trice add`: a remote one reached by address, signed in to through the browser or with a token, or a local one, a program Trice starts and speaks to over stdio, which the user was asked about once when adding it. Each of its tools becomes a verb that calls it, under the same consent as any verb; what it says about itself is untrusted.

**Sign-in**:
The tokens a browser sign-in to a server gave, kept in the system keychain and renewed by Trice. When a renewal fails the user runs `trice add` again.
_Avoid_: integration, connector, plugin, service

**Registry**:
The open index where verbs are published with their contracts and replay cases.
_Avoid_: marketplace, store, hub

## Learning

**Convention**:
A learned, scoped mapping from what the user says to what Trice does. It has an expiry and stays only while replay shows it saves effort. One kind writes dictated words the way the user keeps correcting them; an action convention runs, without the model, the actions the model always chose for the same ask.
_Avoid_: shortcut, skill, memory, rule, habit, macro

**Path**:
Several steps the model chose for requests of one shape, learned from its own checked runs and later run without it. Each step is a verb with an input made of constants and slots, which are words the user says. It starts as a candidate, watches the model in shadow, and runs on its own only after enough agreement. Nothing an app, a page or a file wrote is ever part of it.
_Avoid_: skill, macro, script, workflow

**Grown verb**:
A promoted path offered to the model as a verb inside larger jobs. Its permissions are those of its steps together, its class the highest of theirs, and it has a parameter only where the runs showed a slot. It loses its standing when the path does.
_Avoid_: skill, macro, tool

**Demonstration**:
A job the user did once while Trice watched, kept as steps anchored to the controls they used, and slots for the values that change from row to row. Trice does it again for new values; the first time it shows the steps and asks. A password is never kept, and that step is left to the user.
_Avoid_: recording, macro, skill, path (a Path is learned from the model's own runs)

**Watching**:
The time between the user's "Watch how I do this one" and the key tapped again or "done", in which Trice only listens to what the user does and says in their apps and acts on nothing. The Island says so the whole time.
_Avoid_: recording session, capture, tracking

**Taint**:
The mark on an episode that read text from outside Trice, which could carry instructions that are not the user's. A tainted episode never teaches Trice anything.
_Avoid_: risk flag, untrusted

**Provenance**:
Where a value that an effect uses came from, when it came from outside the user: the page, mail, file, window or server whose text held it, matched exactly and named in the question for consent. Such a value is never answered for by autopilot.
_Avoid_: origin (an Origin is how an intent reached a verb), source, lineage

**Ledger**:
The append-only record of what Trice learned, promoted, used, demoted and forgot, with the episodes each came from. The user can read it and forget from it.
_Avoid_: history, audit trail

**Replay**:
Re-running past episodes to test whether a convention saves effort without making any other episode worse.
_Avoid_: eval, backtest

**Guard rule**:
A rule the user writes that learning can never create, change or weaken.
_Avoid_: policy, setting, safety rule

**Log**:
The local record of every episode and every action taken.
_Avoid_: history, telemetry, audit trail
