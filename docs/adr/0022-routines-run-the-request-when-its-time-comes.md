# Routines run the user's request when its time comes

A reminder (ADR 0012) says something at a moment. Some things the user wants done again and again, such as "every weekday at 8, tell me what is in my calendar" or "every Monday at 9, empty my Downloads of installers". A routine keeps the request in the user's words and when it repeats, and Trice does it at those times as if the user had asked it then.

Routines wait in `routines.json` in Trice's folder, written whole through a file beside it, like reminders. A routine repeats at a time of day on chosen days (every day, weekdays, any set), or every 15 minutes to a week. Times are on the user's clock; the next time is counted in the zone the computer is set to when it is counted, so a time of day stays the same wall-clock time across changes of daylight saving. A time the clocks skip runs when they have passed it, and one they repeat runs once. An interval is a length of time, whatever the clocks say. At most 20 routines are kept, because each run asks the model.

The model keeps and stops them with the verbs `repeat` and `stop-repeating`, each the inverse of the other, so undo (ADR 0015) puts back what was kept or stopped. A run that is itself a routine is not offered these verbs, so a page the model reads during a routine cannot make Trice keep another one.

## What runs, and when

The background instance's routines thread counts each routine forward from its latest run and hands over what is due, looking at the clock at least every 30 seconds. A routine is run once for the latest time it was due, however many it missed. If that time was more than an hour ago, as when Trice was not running or the computer slept, the run is skipped and the routine waits for its next time; nothing runs late. A routine due while a gesture is under way, or while another routine runs, waits until the Island is free, and is skipped if it has waited more than an hour. A routine never runs twice at once: if it is due again while it waits or runs, only one run follows.

A run goes through the same answer loop as a gesture, with the user's autonomy (ADR 0018), and the check (ADR 0019). The Island shows it: a line that names the routine, then what Trice says and each step. The model is told the request comes from a routine and that the user may be away. The episode is logged with `by_routine`, and it never counts as evidence for an action convention (ADR 0014): a request repeated by a clock is not the user saying it. When it ends, what came of it stays on the Island with the reminders until the next gesture. A routine's changes are not offered for undo from the key, which belongs to the user's latest gesture.

## Consent while the user may be away

Nothing that needs consent happens without the user's yes (ADR 0013), under any autonomy that asks. The question shows on the Island in Trice's words, with the routine's request in front of it so the user knows where it comes from. It can be answered by the pointer without taking the keyboard from what the user is typing; pressing the gesture key while it shows gives it the keyboard, as in the panel. If a gesture has the Island, the question waits to be shown when it is free.

If no answer comes within 30 minutes, the answer is no, and the model hears it as any refusal. The routine goes on without that effect and says so. Thirty minutes is long enough for a coffee, and short enough that a yes given hours later is not a yes to something the user no longer remembers. An answer that arrives after that reaches nothing.

## Considered options

- **Only the request's own verbs, not the model.** Cheaper, and nothing could go wrong the user did not see. But "tell me what is in my calendar" and "empty my Downloads of installers" are requests in words; a routine that cannot take them is a timer.
- **Run late work when Trice starts, however late.** The user would meet a mail sent at 11 for 8 o'clock. An hour is the line between "a little late" and "a different moment".
- **Wait for consent without end.** The model's conversation and the thread would stay for days. A fixed wait ends it and says so.
- **Take the keyboard for the question.** It would put an Enter or a letter the user typed elsewhere into a question about sending mail.
- **The system's scheduler (Task Scheduler, launchd).** It would run when Trice does not, but it would need a second way to ask the model, to show on the Island and to ask consent.

## Consequences

Trice has to run for a routine to run (ADR 0006 starts it at login). A routine costs the model's tokens each time. On autopilot, a routine can send and share in the user's name while they are away, as a gesture can while they watch: the user who sets that and a routine that sends has chosen both. A routine works in the background (ADR 0039): it never takes the mouse or keyboard unless the user says yes to that step, while the question is on the Island.
