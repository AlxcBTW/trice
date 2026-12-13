# The user may change a command or a message before saying yes

A plan or a question for consent shows what will run, and the user can say yes or no. Often the answer is "yes, but": the command should read `-WhatIf` first, the message should say Thursday and not Wednesday. Saying no and asking again in words costs a model turn and may not come out right. This lets the user change the one value they would want to, in place, and say yes to that.

## Decision

**Two kinds of value, and no more.** A question for consent may carry a `Changeable`: the command line of `run-command`, or the text of a message that a server's tool sends (a top-level `text`, `message`, `body`, `comment` or `content` argument). The verb that builds the question marks it, since only it knows what the value is. Nothing else is offered: not a path, a number, an address or a click. This is not a step editor.

**The question still shows everything.** `exact` keeps the whole command or call (ADR 0020). The Island mirrors the user's change into it as they type, so what is on screen is what will run. The verbs build the preview and the page only joins its parts: the question carries what `exact` shows before the value and after it, cut from the call itself, so a short message cannot match the tool's name or a key instead. A test holds the preview equal to the call that is sent. The question also carries the most characters the verb takes, and the page refuses a longer text before the yes. The editor opens on request; Escape closes it first and cancels second.

**The change travels with the yes.** The answer to a question or a plan carries `Approval { given, changes }`, a change being the question's number in the plan and the new text. A change cannot ride on the `Ask` function's `bool`, so the question holds a shared cell, `Consent::changed`, that the asker fills when it says yes and the verb empties right after: the verb takes the text, holds it to the same rules as one the model wrote (a command is 1 to 2,000 characters and passes the PowerShell check, a message at most 20,000), and runs that. The cell is ignored when previews are compared.

**A plan binds to what the user saw, then applies the change.** Each step still runs again and is compared with its approved preview (ADR 0029). Only when the live question is the one the user saw does the change go to the verb. If it differs, the step asks on its own, unchanged, so a change is never carried onto an effect the user did not see.

**The log holds what ran, and says the user changed it.** The action's `input` is the input with the changed field in place, and `Action::changed` is true. An episode with such an action teaches no convention and no path: the value is the user's, not the model's, so it is no evidence of what the model always chooses (ADR 0014, 0026).

**A value the user typed is theirs.** After the yes there is no later question in the plan whose answer a value's origin could change, so the origin of a changed value (ADR 0030) is not tracked further. The step keeps the note that the question showed, and the user said yes with it in view.

**Where the keyboard is.** The Island does not take the keyboard for a routine's question (ADR 0022), so typing there needs a tap of the gesture key first; the page says so when the user asks to change something it cannot type into. In the panel it has the keyboard.

## Needs you

A routine's question waits for the user, who may be elsewhere (ADR 0022). The Island now shows how many such questions wait, as a count beside what it shows, until they are answered, unanswered past 30 minutes, or the routine ends. It is computed from the routine that waits, not from a second list: routines run one at a time, so today the count is 0 or 1, and it is a count so it need not change if that does. The key shows the waiting question first, even over a gesture's outcome, and answers it. While the panel is open the question stays behind it, and the count says so; closing the panel shows the question.

## Considered options

- **Make `Ask` return an answer with a change.** Every caller and test of `Ask` changes, to carry a value two verbs use.
- **Let the model rewrite the step after the user's note.** It costs a turn and the user sees only what the model chose to write.
- **Edit any argument.** The values worth changing are the words a person would write; the rest is what the model found, and a field editor would invite changes that break the call.
- **Take the keyboard for a routine's question.** ADR 0022 refused it so that a key typed elsewhere never lands in a question about sending mail.

## Consequences

A message sent through a server can be changed, a message typed into an app cannot: typing is a step that already happened before the plan (ADR 0029) and has no question of its own. `trice do` asks in the terminal and offers no change.
