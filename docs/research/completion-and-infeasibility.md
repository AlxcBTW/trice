# Judging done and infeasible, and writing files safely

Design note, 2026-12-13. Sources were read from search excerpts only (not full papers); claims are tagged [V] where an excerpt states them and [U] where this is my inference.

## What the failures were

1. A document open in an app was changed on screen, confirmed on screen, reported done, and never saved.
2. A request named a feature loosely; Trice found the setting that matched the intent and still said it could not be done.
3. A result format was read too long ("full names" became full paths).
4. A config file was written through PowerShell 5.1 with a byte order mark, and its parser failed.

## Prior art

**Completion against persisted state.** Verifiers that look past the screenshot are now standard in research:
- VeriCUA (arXiv 2610.40578) verifies by exploration, reading files and databases after the run; it rejects about 80% of false completion reports online, and every extra correct decision from its code channel is backed by a file or store read [V].
- Interactive Reward Agent (arXiv 2607.25904) proposes completion conditions, then checks them with system, app and GUI tools; at least 85.0% accuracy against 78.8% for the best passive evaluator. Its examples are a Calc file that changed while the view did not refresh, and a VLC setting confirmed in the config file [V].
- VLAA-GUI (arXiv 2604.21375) keeps a completeness gate; its own limits section says plausible screens still hide "pending writes" and wrong file contents [V].
- Self-report leakage (arXiv 2610.29609): a judge that sees the agent's claim leans toward "completed"; judge the task from evidence alone [V]. Trice's check already never sees the model's words (ADR 0019).
- The existing note `waa-state-of-the-art.md` adds: StateAct's narration-blind gate, OpenComputer's per-app verifiers.

All of these generate the conditions per task with a model, or write per-app verifiers by hand, and almost all are evaluators or reward models, not part of a product's own run.

**Calibrating infeasible and refusal.**
- Agents both over-refuse and over-continue. Some models "easily output FAIL" and give up, causing false positives on infeasible tasks (OSWorld paper) [V]; others pursue impossible goals blindly (ICLR 2026 over-execution study) [V]; FeasiGen (arXiv 2605.28532) finds even the best model continues on 23.5% of infeasible tasks [V].
- The judge side is no better: more reasoning made a grader say "infeasible" less often than humans (5.1% vs 15.3% of steps) [V, via a blog summary of arXiv 2609.24890; not read in full].
- A benchmark issue (OSWorld #177) argues some "infeasible" tasks are misleading, since an agent that did a reasonable version is scored as failing [V].
- ConflictGuard (EMNLP 2026) steers mid-run termination when a conflict appears [V].

**Matching intent to a loosely named setting.** I found no work on this as its own problem. The closest are the benchmark discussions above. [U] Nothing found is evidence for a mechanism; the change here is a prompt rule only.

## What is new here, and how sure

Idea: a consent-gated verb's contract declares the obligation its effect creates (`done`), and the check is handed exactly those sentences for the verbs that acted. So "a document edit in an app carries the obligation: the file holds it" is derived from the type of the action, not improvised by a model per task, and not hand-written per app. The same field could also drive consent text and replay checks [U, not built].

Prior art covers the parts (state-probe verification, narration-blind judging, per-app verifiers). I found no source that attaches the obligation to the verb's contract in a shipped, sandboxed-verb system. That is a negative search over excerpts, not proof. The limit is also plain: the sentence is advice to a model, so the check can still misjudge; the reported miss rate of verifiers (about a quarter of accepted completions still wrong in VLAA-GUI) applies [V].

## What was built

- `Contract.done`, filled for the five verbs that click, type or press keys; the check gets a `<done>` part (ADR 0036). A test requires `done` exactly on verbs that cannot confirm themselves.
- System prompt: save a document open from a file in its own format, keep the format when asked; read a loosely named request by intent and say so, and say "cannot" only when nothing on the computer can do it; take the plainest reading of an open result format.
- `run-command`: a guard (`crates/verbs/src/bom.rs`) refuses PowerShell commands that would write a byte order mark into JSON, YAML or TOML, before the user is asked; the verb's `does` names the safe way. No file verb of Trice writes such files (write-document covers .txt, .md, .docx, inside the user's own folders), so the fix is a refusal with a correction, not a new verb.

## Not decided

- A verifier that reads the file itself without a model (for example, comparing modified time with the run start) would be cheaper and exact for "was it saved". Left out: the check already has `read-document`, and a host probe needs a mapping from window to file.
- Evidence standard for infeasible answers (a recorded negative search), listed in `waa-state-of-the-art.md` as direction C. Not built; the prompt rule only removes the wrong refusal.

## Sources

- VeriCUA, https://arxiv.org/html/2610.40578
- Interactive Reward Agent, https://arxiv.org/html/2607.25904
- VLAA-GUI, https://arxiv.org/html/2604.21375v3
- Who Verifies the Agent's Success Claim?, https://arxiv.org/html/2610.29609
- Do Agents Know What They Can't Do? (FeasiGen), https://arxiv.org/html/2605.28532
- Do GUI Agents Know When Not to Act?, https://aclanthology.org/2026.emnlp-main.1028.pdf
- OSWorld, https://proceedings.neurips.cc/paper_files/paper/2024/file/5d413e48f84dc61244b6be550f1cd8f-Paper-Datasets_and_Benchmarks_Track.pdf
- OSWorld issue 177, https://github.com/xlang-ai/OSWorld/issues/177
- Judge reasoning vs infeasible steps (summary of arXiv 2609.24890), https://www.blolabel.ai/blog/judge-reasoning-misses-infeasible-steps
- Over-execution in computer-use agents (ICLR 2026), https://proceedings.iclr.cc/paper_files/paper/2026/file/ea7623ff02edffe68866f88da2667592-Paper-Conference.pdf
