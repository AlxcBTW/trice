# Trice checks its work without the model's words

A model that operates apps often says a task is done when it is not. Published computer-use agents fail most often by claiming a success that never happened. A click, typed text or keys do whatever the app makes of them, and only the app shows what that was. Verbs such as setting the volume read their result back themselves. The rest needs someone to look. Trice also needs to know whether a task worked. That signal tells it what it does well and what it gets wrong, and it is what the improvement curve is measured on.

When the model ends a task in which a click, typed text or keys were done, Trice starts a second conversation with the same model: the check. The check gets the user's request, the context, and each step with what the verb reported. It never gets the model's own words about the result, because judges that see such a claim tend to believe it. It may use only the verbs that find something out, such as `look-at-app`, so it looks at the apps itself and changes nothing. It answers in one line: DONE, NOT DONE or UNSURE, and why. If the check finds the task not done, the model hears what is missing once and goes on, and the result is checked again. The Island shows the check as a step. A result that is still not done, or that the check cannot tell, stays in view with that step. The log keeps the last verdict with the episode, and `trice report` counts the verdicts.

## Considered options

- **Ask the model whether it is sure.** This costs a turn, and the model repeats its claim.
- **Check every task.** Opening a link or changing the volume is confirmed by the verb itself, so a check there adds seconds and tokens for nothing.
- **A cheaper model for the check.** This saves money, but a weaker judge misses more. Precision matters more here; the check can move to a cheaper model once benchmarks show it holds up.
- **Several attempts, keep the best.** This gains more on benchmarks, but it acts several times on the user's real desktop, which only a sandbox allows.

## Consequences

A task that clicks or types takes a few seconds longer and costs one more conversation, two at most. The model gets one chance to finish what the check found missing. The check sees what the accessibility interface shows, so it misses what an app draws without describing it, and it can still be wrong. Its verdict is a signal to learn from, not a proof. The log now records how often Trice's own work held up. That is the first success signal that comes from Trice itself rather than from the user's reaction.
