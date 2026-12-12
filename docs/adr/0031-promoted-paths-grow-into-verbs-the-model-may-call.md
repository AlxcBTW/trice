# A promoted path becomes a verb the model may call, with a contract derived from its steps

ADR 0026 lets a path run without the model when the user's request matches it word for word. A job such as "open Tidal and play it, then write down what is playing" never matches, so the model chooses every step again, though two of them are a path Trice has checked many times. This decides how such a path is offered to the model inside larger jobs, and what bounds it.

Others grow tools from runs: Agent S4 evolves its own tools (3.8x on OSWorld 2.0 over fixed tools, arXiv 2610.28601, vendor numbers), OpenAdapt compiles demonstrations into programs without a model, Simular Sai replays runs as code, and PreAct (arXiv 2606.17929) keeps a program only after an independent re-run from a clean state. None of them derives an enforced contract from the run. Here the model's intelligence makes the verb, and Trice's rules bound it.

## What a grown verb is

A grown verb is made of a path and of nothing else. It adds no capability, so it can never do more than its steps did when they were checked.

- **Steps.** The path's own, run in order, each through the verb it names.
- **Contract, derived.** Permissions are the union of the steps' permissions (and hosts the union of their hosts), the class is the highest class of the steps, and it names no inverse: undo is what the host recorded for the steps, kept in one record for the call (ADR 0015). A step that fails ends the call; what the steps before it changed stays recorded, and the error says which steps ran so that the model does the rest itself. Because the permissions are the union, taint, "confirms its own effect" and "reads outside" follow from the steps with no new rule (ADR 0026).
- **Gate.** The derived class goes through the gate as a path's steps do (`gate` with a convention as origin must say run). A path with a step that needs consent never became active (ADR 0026), so today every grown verb is Reversible; the check stays so that loosening one rule cannot leak through the other. Consent for an effect is still asked at the effect (ADR 0013).
- **Name and description** come from the request the path answers: `learned_open_and_play_3fa9c1`, with the path's id in the name so a call in the log always names the same path, and "Does what the user asks for as "open {name} and play": ...".
- **Parameters** only where the agreeing runs showed a slot: a value the user said that differed across runs (ADR 0026 already requires exactly this). One field per slot, typed text or number; everything else is constant. A call is refused before anything runs if a field is missing, extra, not of its type, or not one to four plain words. A path with no slot, which the learning of this slice does not build, would take no input.
- **Precondition.** Paths hold no clicks yet, so a step's precondition is that its verb can do its work (the app exists, the media plays). When it cannot, the step fails, the call ends and the model takes over with the report. When paths gain control-level steps (ADR 0026, not in this slice), each step's selector is checked before it runs, and a missing element fails the call the same way.

## Which verbs are offered

The tool list must not grow without bound. A grown verb is offered for a request only if its path is active and the user has never undone anything it did, and it fits: it was learned in the app the request is made in, or the request shares a word of three letters or more with the request the path answers. The best fitting come first (shared words, same app, most runs) and at most four are offered. A path whose app build changed is not offered, two paths of one name offer neither, and a path forgotten since the question began is dropped before the model sees it. Grown verbs exist only in the verbs given to the model for that question: nothing else, learning included, sees them.

## Standing

A call of a grown verb counts as a run of its path, in any app: a call that held up adds to "ran", and the path goes back to shadow, losing the verb, when the call failed, when Trice's check found the job not done, or when the user undid the job. This is the same rule as for a path run, and as conservative: a failure elsewhere in the same job also costs the path its standing, and the path has to agree three more times. A path that was ever undone is not offered, even after it is active again. Forgetting a path drops its verb, and the episodes it stands on can no longer teach anything.

An episode that called a grown verb is never evidence for a new path or an agreement: the learning does not know the verb, and a verb it does not know counts as reading from outside (ADR 0026). Paths therefore never nest, and a grown verb's own call never teaches Trice anything but its own standing.

`trice learned` marks every path whose verb is offered with its name.

## Are three agreements enough?

Yes, with the two conditions above. PreAct's independent re-run from a clean state can not be copied: on the live desktop there is no clean state, and Trice must not run a path to test it twice (ADR 0026). What ADR 0026 does instead is independent evidence of the same kind: two source episodes with different values, a day without an undo, then three later model runs, each its own request, each checked, each matching the path step for step, none undone. Calling the path inside a larger job changes three things, and each is bounded elsewhere: the steps are those verbs and no others; what they may reach is the union of their permissions and the highest class, with consent at the effect; and the values come from the model rather than from the user's words. That last one is the open risk. The slot takes one to four plain words and no more, and every step is a verb that reads nothing from outside, so a value planted by a page could at most steer a reversible verb Trice knows. Where the value came from is a question for the origin of values at the effect (ADR 0030), not for this one. A stricter bar than three agreements would only delay verbs that have the same reach as the steps they are made of; the stricter condition that matters is "never undone", which this adds.

## Considered options

- **Offer every active path.** The tool list grows with what is learned, and the model chooses worse among many.
- **Let the model name and describe the verb.** Its words would reach the model later as instructions, which ADR 0026 refuses. The name and text are built from the user's own words and the steps.
- **A stricter bar than three agreements, such as a run by itself first.** Delays verbs whose steps are as reversible as the path's; the live desktop offers no clean test.
- **Let grown verbs nest and be learned from.** Grows a path out of paths, which the evidence of the steps no longer shows. Left out.
- **A separate store of verbs.** A second source of truth beside the ledger. The verb is built from the path each question, so forgetting and demotion are exact.

## Not in this slice

Growing from action conventions (a request with no slot), verbs from paths with control-level steps, a name the model can recognise from a short description of the effect, and offering by embedding the request rather than by shared words.

## Consequences

Repeated work the model has done the same way becomes one call in jobs of any shape, fewer turns and fewer tokens, with no new reach. A verb that goes stale is dropped by its first failure or undo. The cost is a conservative demotion (any failure in a job that called the verb), and an offer set chosen by words, which can miss a path whose request shares none with the new one.
