# The user chooses where Trice works, and every input passes one gate

Trice operates apps through the accessibility interface where it can (ADR 0017), and falls back on the mouse and keyboard where it cannot: it brings a window forward, presses keys, types key by key, clicks and drags at points in a picture (ADRs 0021, 0037). That is right when the user watches. It is wrong when the user keeps working at the same computer: a key meant for Trice lands in their document, and their pointer moves under their hand.

## Decision

**The user sets a place, `TRICE_PLACE`, to `view` or `background`.** `view`, the default, is today's behaviour. In `background`, Trice acts only through accessibility actions and attributes (UI Automation patterns on Windows, AX actions and attributes on macOS) and through what is not input at all: reading windows and files, commands, MCP tools. It does not move the pointer, press a key or take the foreground. The setting is saved like every other one (`trice config set TRICE_PLACE background`) and read for every job.

**One gate, in the verbs.** Every verb that sends input reaches the desktop through `Hands` (`crates/verbs/src/hands.rs`): bring forward, press keys, write, click at a point, drag, and a click or typing step that turns out to need the mouse or keyboard. The verbs do not know the place. `Hands` knows it, through a `Screen` the desktop holds. In view a call goes straight through. This is one module with one table, not a check in each verb.

Two kinds of step reach it. Keys and points are input by nature, so they are stopped before the call. A click on a control or typing into a field is input only when the control has no action of its own, which only the accessibility layer can tell. So the desktop crate takes an `Input` (`Allowed` or `Withheld`) and, withheld, answers `trice_core::needs_screen(..)` instead of falling back on the mouse or on giving the field the keyboard. `Hands` recognises that answer and treats it as the first kind.

**A step that needs the screen asks the user.** Trice says in its words that this step needs the mouse or keyboard and offers "Take the screen". It is a question for consent of the highest class, so it asks under every autonomy, including autopilot (ADR 0018). A yes lends the screen for the rest of the job (a gesture or `trice do`); the next job asks again, and so does switching place. A no returns, to the model, what was not done and where to look instead: the control's own action by its number, a menu item reached through the look, a value put into a field that takes a whole value; and, if there is none, to tell the user which step needs the screen. The user can also switch the place.

**Routines never take the screen unasked.** A routine runs in the background whatever the setting says (ADR 0022), and its yes lasts for one step, since the person who answered is the one who may be away for the next. The question waits on the Island, counted under "needs you", and no answer in 30 minutes is no.

**The Island shows the place and switches it.** The panel's footer carries a quiet chip, "In view" or "In the background"; pressing it switches. The switch is saved, applies to the job under way, and takes back anything lent.

**`trice do`** takes `--background` or `--in-view`. Without either it reads the setting, which is `view` unless the user changed it, so benchmark runs are unchanged.

## Considered options

- **A check in every verb.** Eight verbs and the batch would each need to remember it, and the next verb that sends input would be the one that forgot. A gate that every verb's input must pass cannot be forgotten by a verb that goes through the desktop at all.
- **Refuse in the desktop crate only.** It is the place closest to the input, but it cannot ask the user: the question belongs to the verb's run, which holds the ask. The desktop crate therefore only obeys `Input`, and says why it refused.
- **A mode of the model's own choosing.** Rejected as for autonomy (ADR 0018): a page the model reads could talk it out of staying in the background.
- **Lend the screen for good.** A lent screen is the one case where Trice moves the pointer behind a background promise, so it lasts for one job, or one step for a routine.

## Consequences

In the background some tasks cannot finish: drawing, apps that expose no controls and fields that take keys only. The user hears which step, and can lend the screen or switch. Answers the user inserts into the app they came from (ADR 0013's panel) are the user's own gesture and are not held to the place. A learned path or a replayed demonstration that reaches the desktop below the verbs still cannot fall back on the mouse while input is withheld, but its failure is the bare step error, not the question. Routines in view are no longer possible: a routine that must press a key now asks every time.
