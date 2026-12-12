# Autonomy changes who answers, never whether the irreversible asks

Different people want Trice to do different amounts on its own. Some want to see what it would do before trusting it. Others are glad to be asked before a mail goes out. Others want a task finished without being asked at all. Every effect already has a class (ADR 0010): Reversible, Shared or Irreversible. Trice asks for consent at the effect, in its own words (ADR 0013).

The user sets one of three autonomies, by name: `trice config set TRICE_AUTONOMY look|ask|autopilot`. Trice reads it for every question.

- **look**: Trice offers the model only verbs that find something out, and the context tells the model so. The model reads apps and the web and says what it would do. Learned action conventions do not run.
- **ask**, the default: Reversible effects run. Shared and Irreversible effects wait for the user's yes.
- **autopilot**: Reversible and Shared effects run. Irreversible effects still wait for the user's yes, every time.

The class travels with each question for consent, so the autonomy is applied in one place, where the question would go to the Island. Neither a verb nor the model can choose its autonomy: there is no verb to change it, so words read from a page cannot raise it.

## Considered options

- **Let the user say "do it without asking" in a request.** This is easy, but a page the model reads could say it too, and Trice cannot tell the two apart.
- **Queue Shared effects on autopilot and show them for review at the end.** Research on agent autonomy recommends this. But a task that sends and then goes on would carry on as if the mail had gone out. It needs a task model that knows which steps depend on a send. It stays an option for recurring tasks.
- **A level that never asks.** It is left out. Effects that cannot be undone are exactly where a mistake or an injected instruction costs most.

## Consequences

The default behaves as before. On autopilot, Trice can send, post and share in the user's name without showing it first. A prompt injection that reaches the model can make that happen. Users choose it knowing this. Per-app or per-recipient trust, and a trusted level for recurring tasks the user has watched run once, are not built yet.
