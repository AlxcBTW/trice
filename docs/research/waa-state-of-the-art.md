# WindowsAgentArena (WAA, original 154 tasks): state of the art and where Trice can go beyond it

Research date: 2026-12-13. Scope: the original Microsoft WAA (154 tasks), not WAA-V2.
Tools used: Exa (search and fetch) and Parallel (search and fetch). Primary sources (arXiv, project pages, GitHub READMEs and issues) were read where possible.

Confidence tags used on every non-trivial claim:

- **[V]** verified: the text of a primary source (paper, repo, leaderboard) was read in this session and says this.
- **[S]** secondary or self-reported: blog, press, aggregator, third-party summary, or a number the authors report without a paper or code I could check.
- **[U]** unverified or my own inference: marked so you do not build on it without checking.

"Arithmetic" means my own calculation from the cited numbers.

---

## 0. Executive summary

1. **The leaderboard you have is not the frontier.** The pwc.co "50 steps" board (2026-12-12) lists UI-Mate-27B at 66.2 as #1 [V], but UI-Mate's own Table 3 shows plain frontier models above it: GPT-5.5 70.4, Claude Opus 4.8 69.3, Claude Sonnet 5 68.8 [V]. Those rows are not on the pwc board, and the paper does not say which baseline numbers it ran and which it quoted [S, via Coarena's note on the source]. Beating 66.2 is therefore a low bar for Claude Opus 5.5; the real comparison set is about 69 to 71 (plain frontier models), 64.2 (Sortech, 15 steps, self-reported), and 80.86 (HCU, but on a 111-task subset).
2. **The closest public analogue to Trice already exists and is measured.** `oriel` is an open-source Windows UI Automation MCP server driven by Claude Sonnet 5.5 in Claude Code. It scored 59% to 73% on WAA across 10 development rounds, with 63% (2 runs averaged) in round 9 and 110/151 (73%) in round 10 run 1 [V]. Its own run-to-run variation is 4 to 6.5 points. A first Trice number in the low 60s to low 70s should be expected before any WAA-driven work, and a single run cannot resolve differences smaller than about 5 points.
3. **What bought points, in order of evidence strength.**
   - Scaffold: Sortech's same-model ablation (Gemini 3.1 Pro, safe tool schema vs full pipeline) is +22.7 points (41.56% to 64.22%) [S].
   - Completion verification: VLAA-GUI's verifier is worth 9.7 points overall at 100 steps and 21 points on Office at 50 steps [V]. Over 86% of failures are the agent wrongly believing it is done [V].
   - Hybrid GUI plus code: +15.6 points for the same Qwen3.5-27B (40.82 to 56.41) [V].
   - Interface design: HCU's interface alone is +8.97 points at about half the cost with the same model and tasks [V].
   - Best-of-3 selection: +5.1 points at 50 steps (49.0 to 54.1) [V].
   - Tutorial knowledge: GUIDE adds +10.2 points to a GPT-5.2 agent [V].
4. **Where points are still lost.** Office (LibreOffice Calc and Writer, 43 tasks, 28% of the score) at 33% to 55% for the best systems; Chrome and Edge (30 tasks); VLC (21 tasks; humans only reach 42.8%); and false completion everywhere.
5. **Pitfalls that cost points without reflecting ability:**
   - 13 infeasible tasks (8.4% of the score) that reward saying FAIL.
   - A reported scoring bug in `show_result.py`.
   - No VM reset between tasks in the stock harness.
   - LibreOffice first-run and recovery dialogs.
   - A Chrome task whose evaluator returns HTTP 500.
   - Harness rows written for API errors and scored as 0.
   - Step-cap definitions that differ between papers.
6. **Credible report.** Single-run, full 154 denominator, 50-step cap counted per atomic action, feasible and infeasible reported separately, per-task results and trajectories released, harness and patch disclosure, dev and held-out split, no tuning to WAA tasks, cost and time reported. Best-of-N, replay of learned paths on WAA tasks, and any WAA-specific prompting go in separate, labelled rows.
7. **Ranked list of 10 improvements is in section 6.** All are general; WAA-specific tricks are listed as rejected in 6.2.

---

## 1. Leaderboard reality check

### 1.1 What pwc.co shows

Two WAA leaderboards exist on paperswithcode.co [V]:

- "WindowsAgentArena (50 steps)": 12 rows, UI-Mate-27B 66.2 at top, ScaleCUA-32B 24.2 at the bottom. <https://paperswithcode.co/benchmark/windowsagentarena-50-steps>
- "WindowsAgentArena" (ranked results "separated by maximum execution horizon"): 5 rows, with OS-Symphony 63.5, VLAA-GUI (Gemini 3 Flash) 61.0, Agents3 + GPT-5.2 + GUIDE 59.21, ToolCUA-8B 33.8, ANCHOR 30.76. <https://paperswithcode.co/benchmark/windowsagentarena>

Coverage is incomplete. Results that exist in papers and would rank on the 50-step board but are not on it [V unless noted]:

| Result | Score | Budget | Source |
|---|---|---|---|
| GUI-HARVEST, GPT-5 with a frozen harness evolved on OSWorld | 64.75 | 50 | arXiv 2610.00948 |
| VLAA-GUI, Gemini 3 Flash | 60.4 | 50 | arXiv 2604.21375 |
| Agents3 + GPT-5.2 + GUIDE | 59.21 | not stated here | arXiv 2603.26266 |
| Sortech, Gemini 3.1 Pro | 64.22 | 15, single run | blog and press [S] |

### 1.2 The rows on the board are not like for like

| Row | What it really is |
|---|---|
| UI-Mate-27B 66.2 | Pure GUI model. Budget not stated in the OS-Helix comparison table ("—") [V]; the paper says it follows OS-Symphony's protocol [V]. Instruction-only, no demonstrations [V]. |
| OS-Helix-27B-RL 63.87 | 50 steps, hybrid GUI plus Python-only code, no Windows training data [V]. |
| OS-Symphony (GPT-5) 63.45 | 50 steps, orchestrator and agents, includes the 13 infeasible tasks [V]. |
| Agent S3 bBoN 54.1 | Best-of-3 selection over rollouts with a judge, at 50 steps; the single-run Agent S3 is 49.0 at 50 and 50.2 at 100 steps [V]. A selection result sits on a board that otherwise holds single runs. |
| UI-TARS-2 50.6 | Native GUI model; the table footnote marks the extended GUI-SDK action space only for Terminal-Bench, SWE-Bench and BrowseComp columns, so the WAA number appears GUI-only [S, my reading of the footnote]. |
| CoAct-1 43.5 | Its 50-step row. The same system gets 21.4 at 15 steps and 52.5 at 100 steps [V]. The board holds the weakest of its three published budgets. |
| RoTS-32B 39.1 | Average of 4 runs, 50 steps [V]. |
| HybridCUA-9B 36.0 | +4.0 over its base model; trained on Linux shells only [V]. |
| ToolCUA-8B 33.8 | Full GUI-only WAA; on a 107-task subset it goes 37.7 (GUI) to 40.5 (GUI plus MCP tools) [V]. |

### 1.3 Numbers outside the board that matter more than the board

| System | Score | Conditions | Tag |
|---|---|---|---|
| GPT-5.5, Opus 4.8, Sonnet 5 plain | 70.4 / 69.3 / 68.8 | UI-Mate Table 3, unclear which were run vs quoted | [V] table, [S] provenance |
| HCU + GPT-5.4 (Codex) | 80.86 (89.75/111) | **111 of 154 tasks**; partial credit counted; baseline CUA Driver 71.89 on the same tasks. Reason for the 43 excluded tasks not found in the sections I read (Appendix B.1 not captured). | [V] |
| Sortech + Gemini 3.1 Pro | 64.22 (98.906/154) | 15-step cap, single fresh run, 8 h 27 min, partial credit, runtime stabilisation patches on, no arXiv paper | [S] |
| oriel + Claude Sonnet 5.5 | R10 run 1: 110/151 (73%); R9: 63% mean of 2 | 50 model turns, 900 s per task, no shell; Cua Driver (competing UIA layer) 113/151 (75%) in R10 run 1 | [V] |
| Human | 74.5 | WAA paper Table 8 | [V] |

Interpretation [U, my inference]: the HCU 111-task figure cannot be compared to 154-task figures. If the 43 excluded tasks are harder than average, 80.86 overstates the full-benchmark score. Its relevant claim is relative: the same model and tasks gain 8.97 points from interface design alone.

---

## 2. Per-system mechanisms and ablations (Question 1)

### 2.1 UI-Mate-27B (66.2). Tencent, arXiv 2608.15930

- **Mechanism [V].** A foundation GUI model trained from Qwen3.6-27B with a closed-loop data engine (task generation, environment construction, rollout, filtering, capability-tree balancing), SFT, then online RL on parallel environments with task-verifier bundles. RL changes: decision-turn centred advantage (long failed trajectories no longer dominate), token-level advantage normalisation, async GRPO with staleness filtering, adaptive curriculum by weak application domain, optional process credit model.
- **WAA effect [V/S].** Base Qwen3.6-27B 47.1 to 66.2 (+19.1). UI-Mate-9B 61.7 vs its Qwen3.5-9B base 37.5 (+24.2). No per-domain WAA breakdown is published (OS-Helix's table shows "—").
- **The demonstration mechanism is not what produced 66.2.** DemoCUA (subtask-level workflow from one recorded demo, live screenshot has veto, `subtask_complete` advances a pointer) was evaluated on OSWorkerBench: strict success 17.2% to 35.4% on 33 self-demo tasks, progress 67.9% to 81.1% [V]. A reviewer's caveat: self-demo means a successful run of the same task [S].
- **Negative findings the authors report [S, via a reading summary]:** adaptive curriculum and process credit speed convergence but do not raise the endpoint; feeding historical reasoning into RL triggers entropy collapse; about 18% of verifiers that pass execution-invariant filtering still misalign with instruction semantics.
- **Takeaway for Trice:** none of this is transferable without training. What transfers is the *claim*: verifier-grounded task synthesis beats prompt scaffolding for open weights. For an API-model product the relevant lesson is the OSWorkerBench framing: average success hides inconsistency, and delegation needs consistency.

### 2.2 OS-Helix-27B-RL (63.87). Shanghai AI Lab, arXiv 2610.22234

- **Mechanism [V].** One policy emits GUI actions, Python or Bash, or terminate. Training: application-artifact composition for reproducible states, decoupled instruction and evaluator generation, SFT on filtered hybrid trajectories (teacher Claude Sonnet 4.6 gave 58.77 vs Kimi K2.5 54.03), then online RL with Step-balanced GSPO.
- **WAA path [V]:** Qwen3.5-27B GUI-only 40.82; same model with code access 56.41; OS-Helix SFT 57.95; RL 63.87. Windows adaptation was a prompt change only: code is Python-only, system calls go through Python.
- **WAA per-domain, RL vs SFT [V]:** Office 39.53 (flat), Web 66.33 to 76.33, System 91.67 to 75.00, Code 54.17 to 73.91, Media 39.75 to 65.81, Utilities 75.00 (flat). The System drop is one or two tasks out of 24; do not read it as signal.
- **Ablations (OSWorld, not WAA) [V]:** RL alone adds 1.70 over the hybrid backbone (46.50 to 48.20); SFT alone 62.75; SFT then RL 66.44. Standard GSPO 60.47 (code actions drift to 40%) vs Step-balanced 66.44 (26.1%). Code access at inference: 52.13 without, 62.75 with (+10.62). Hybrid vs GUI-only SFT at 10K samples: 60.61 vs 57.56. A diagnostic: simply exposing code to Qwen3-VL-32B lowered OSWorld from 34.17 to 32.68 [V, project page].
- **Failure analysis on WAA [V]:** the policy often picks the right strategy but fails in the concrete command layer, "mixing Bash-like patterns into Windows execution or producing brittle PowerShell-style logic".
- **Takeaway:** Windows-native command knowledge is a first-class failure source. Trice already has shell commands; their quality (PowerShell idioms, read-back, dry run) matters more than their availability.

### 2.3 OS-Symphony (GPT-5: 63.45). Shanghai AI Lab, ACL 2026, arXiv 2601.07779

- **Mechanism [V].** An orchestrator with a sliding window of the last K turns. A Reflection-Memory Agent that:
  - summarises each step and verifies it with a zoomed crop;
  - keeps only milestone screenshots;
  - labels the state On-track, Completed, Infeasible or Off-track, with Off-track split into GUI error, lack of tutorial (rule-based loop detection), code error and other.
  A Searcher that navigates a browser sandbox to synthesise visually aligned tutorials, and a Coder.
- **Ablations (OSWorld, GPT-5-Mini plus UI-TARS-1.5-7B, 50 steps) [V]:**

  | Setting | Success |
  |---|---|
  | No search, no reflection | 51.90 |
  | No search | 53.78 |
  | + unimodal search | 54.81 |
  | + multimodal search | 58.05 |
  | No reflection | 54.38 |
  | Reflection with short-term memory (last K) | 54.01 |
  | Long-term milestone memory (theirs) | 58.05 |

  Short-term reflection is worse than none while costing 36.5% more tokens. Removing the RMA adds 3.3 steps per task.
- **WAA [V]:** GPT-5 63.45, GPT-5-Mini 62.15 (a 1.3-point gap), Qwen3-VL-32B-Instruct 31.68 to 45.32 with the framework (+13.6). Per-domain, GPT-5: Office 54.76, Web 73.00, System 75.00, Code 42.11, Media 70.09, Utilities 75.00, Infeasible 53.85 (13 tasks). No WAA-specific ablation was run.
- **Observation [U]:** a small model nearly matching a large one says the scaffold carries most of the score here. For Claude Opus 5.5 that argues for investing in harness-level reliability (verify, recover) rather than model-level cleverness.

### 2.4 Agent S3 with bBoN (54.1 at 50 steps). Simular, arXiv 2510.02250

- **Mechanism [V].** S3 drops S2's hierarchy and adds a native coding agent (reported as about +13% relative on OSWorld). bBoN turns each rollout into a behaviour narrative (facts about action-effects per transition) and has a judge compare narratives plus first and last screenshots.
- **Ablations [V].** Trajectory representation (OSWorld, 10 GPT-5-Mini rollouts): screenshot only 56.0, naive per-screenshot captions 56.8, behaviour narratives 60.2. Judge accuracy on rollouts with disjoint outcomes: 78.4%. Mixed-model N=10 (GPT-5 plus Opus 4.5) 72.6 vs 69.9 single-family; pass@N task coverage 80.5% with the most diverse mixture. Citing facts in the judge adds about 1 point.
- **WAA [V].** Single run 49.0 (50 steps) and 50.2 (100 steps); with bBoN N=3: 54.1 and 56.6. So selection is worth +5.1 and +6.4 points on WAA.
- **Takeaway:** selection pays on WAA, but it is a different protocol from a single run and costs about 3 times as much. The finding that the judge prefers rollouts with rich GUI behaviour over a coding agent that does everything in one step [V] is a warning for any code-heavy design: a verifier that only sees narratives is biased against efficient solutions.

### 2.5 UI-TARS-2 (50.6). ByteDance, arXiv 2509.02544

- **Mechanism [V].** Data flywheel alternating continual pre-training, SFT and RL; multi-turn RL with asynchronous stateful rollouts, reward shaping, adaptive advantage estimation and value pre-training; a shared-file-system sandbox merging GUI with terminal and MCP (GUI-SDK); parameter interpolation to merge specialist agents.
- **Ablations [V].** No WAA ablation. Hybrid RL (GUI and GUI-SDK) beat GUI-only RL on pure GUI tasks despite half the data per interface (qualitative curves). BrowseComp-en 7.0 GUI-only to 29.6 with SDK.
- **Takeaway:** the earlier, older generation of "RL on GUI" reached about 50; the 2026 systems at 64 to 66 add stronger bases and hybrid action spaces.

### 2.6 CoAct-1 (43.5 at 50 steps; 52.5 at 100). Salesforce and USC, ICLR 2026, arXiv 2508.03923

- **Mechanism [V].** An orchestrator delegates each subtask to a GUI operator (OpenAI CUA) or a Programmer that writes Python or Bash.
- **Ablation (OSWorld) [V].** Programmer only 35.73 (1.14 steps per task); GUI only 50.68 (11.2 steps); both 60.76 (10.15 steps). Backbones: o4-mini orchestrator plus o4-mini programmer 43.43 vs o3 orchestrator 58.72 and 60.76 with o4-mini programmer, so the orchestrator matters most.
- **WAA [V].** 15 steps 21.4; 50 steps 43.5; 100 steps 52.5. Per-domain at 100 steps: Office 30.4, Web 50.0, System 83.3, VS Code 62.5, VLC 47.2, Utilities 77.7. The 31-point swing across budgets shows how step-hungry GUI-first agents are; the step cap is a real constraint for them but not for HCU-style batching.
- **Failure categories reported [V]:** high-level ambiguous queries, reflection errors, hallucinations.

### 2.7 RoTS-32B (39.1). Alibaba, PMLR/arXiv 2605.29447

- **Mechanism [V].** Tree-based online synthesis of policy-induced error states and recovery rollouts (800k samples); GUI-RobustEval with 1,216 cases.
- **WAA [V].** RoTS-32B 35.9 at 15 steps and 39.1 at 50 steps; RoTS-7B 24.9 and 28.2. Averages of 4 runs.
- **Takeaway:** training on recovery data helps small models; no ablation on WAA was found.

### 2.8 HybridCUA-9B (36.0). ZJU-REAL, arXiv 2609.38008 and project page

- **Mechanism [V].** One `bash` action for everything (shell command or a pyautogui heredoc), SFT on GUI-only, CLI-only and interleaved trajectories, GRPO with `R_CLI` (trajectory-level, rewards matching CLI use to a per-task label) and `r_exec` (step-level penalty for commands that fail).
- **Ablations (OSWorld) [V].** Giving an untrained Qwen3.5-9B a CLI drops accuracy from 38.8 to 18.4 (steps fall by 9.5: shorter because it fails early). Separate GUI and CLI tools instead of one action cost 7.2 points. Without `R_CLI` the efficiency gain stalls (18.2% vs 29.3% shorter trajectories); without `r_exec`, execution errors climb to 16.5% (11.5% with it).
- **WAA [V].** +4.0 over the base model; PowerShell commands are issued despite Linux-only training, which the authors read as transfer of "when to delegate".

### 2.9 ToolCUA-8B (33.8). Alibaba X-PLUG, arXiv 2605.12481

- **Mechanism [V].** Diagnoses "path selection confusion" under hybrid actions: some models almost never call tools, stronger ones over-use them and lose success. Staged training: trajectory-aware tool synthesis, tool-bootstrapped GUI RFT, online RL with a Tool-Efficient Path Reward.
- **Ablations [V].** OSWorld-MCP: GUI 29.03, + SFT 34.93, + SFT + RL 42.05, GUI-Tool RFT 38.13, full 46.85. On a 107-task WAA subset: ToolCUA 37.7 GUI to 40.5 with tools; Qwen3-VL-8B 28.0 to 26.8 and Qwen3-VL-32B 34.4 to 33.1 (tools hurt untrained models).

### 2.10 HCU (80.86 on 111 tasks). Microsoft Research, arXiv 2610.41432, code `microsoft/Hybrid-Computer-Use`

Closest design to Trice. Everything below [V] unless noted.

- **Interface:** two MCP tools next to the agent's own shell and file tools. `AX`: apps / observe / find / act, with short refs (`a1`, `w1`, `r12`) bound to one window; stale refs fail instead of rebinding; up to 64 ordered actions per call with wait steps (window, query, ref value or state, text, `gone`, `settle`); the call stops at the first failure and returns an AX diff plus per-target effect lines. `GUI`: screenshots fitted to 1366x768, zoom, batched pointer and keyboard actions.
- **Guards:** before any AX action the live target is re-resolved and identity and action requirements are checked; before any coordinate action the window layout bound to the last screenshot is compared with live state (`gui_frame_stale` blocks input and returns a fresh screenshot). GUI input invalidates the AX working snapshot.
- **Evidence-bearing errors:** every response starts with a JSON line with a public error code (`stale_ref`, `wait_timeout`, `window_changed`, `effect_unknown`, ...), a corrected-call hint, and whether input was emitted.
- **A usage skill** (no task-specific solutions) cut schema-rejected calls from 17.37% to 1.36%, and runs with repeated rejection from 44.69% to 0.37% (OSWorld 1.0, GPT-5.4, 2,166 traces).
- **WAA result (GPT-5.4 in Codex, 111 tasks):** 80.86% (88 full, 2 partial, 21 zero) vs CUA Driver 71.89% (78/2/31). Steps 17.35 vs 24.45 mean (-29%); tool calls -31%; time 220 s vs 344 s mean (-36%); input tokens -67.9%; cost $0.325 vs $0.664 per task (-51%). On the 110 tasks both completed: 80.68% vs 72.54%; HCU wins 14 tasks, CUA Driver 6. One CUA Driver task counted as 0 because the driver deadlocked Calc and ran out of memory.
- **Not isolated on WAA:** the 8.97 points are the sum of compact tree, batching, waits, diffs, guards and skill. The per-component ablations I saw are on OSWorld 1.0 (skill, AX vs GUI channels); I did not capture those numbers.
- **Claude-specific [V].** On OSWorld 1.0, Opus 5.5 uses GUI for 94% of its desktop calls (GPT 80% AX, Grok 68%, Gemini 51%), batches in 58% of acting calls (11 to 21% for others), and after a tool error switches channel in only 2% of cases (others 25 to 37%). With the CUA Driver baseline Claude hit the 100-step limit on 0 tasks. Replacing HCU's GUI action vocabulary with a Claude-style one moved Opus 5.5 by +0.82 and GPT-5.4 by -2.03; convention errors per 1,000 calls fell from 92.49 to 48.14 for Claude.
- **Caveats:** subset of 111; GPT not Claude on WAA; harness is Codex; Windows backend is C# with FlaUI UIA3.

### 2.11 Sortech (64.22). Sortech and Inje University, blog and press only [S]

- **Setup:** Gemini 3.1 Pro with safe-tool schema, a VLM tool planner, a tool critic that reranks candidate semantic actions, general verification and repair (premature DONE, save not verified, output file not checked, repeated actions), LibreOffice modal repair (recovery, save, wizard, not responding), a `strict_when_explicit` route policy (if the instruction names an app or menu, that path is enforced), and runtime patches (UIA timeout, XML sanitising, cleanup, Chrome and Edge port stabilisation). 15 steps per task, `step_0` to `step_14`, single fresh run, 8 h 27 min.
- **Ablation, same model and tasks:** safe tools only 64/154 (41.56%); Qwen with safe tools 86/154 (55.84%); full pipeline 98.906/154 (64.22%). So the scaffold is worth +34.9 tasks.
- **Interventions logged [S]:** 822 pipeline step audits, 493 LibreOffice modal audits, 84 reranks to a better candidate, 19 general repairs, 0 route-policy violations.
- **Per domain (tasks scored / total) [S]:** VS Code 24/24, Settings 5/5, Windows Calculator 3/3, Notepad 2/2, File Explorer 15/19, Edge 7/13, Writer 10/19, VLC 10.906/21, Clock 2/4, Chrome 8/17, Calc 11/24, Paint 1/3.
- **Caveats the authors state themselves:** not a model comparison, runtime patches on, partial credit counted, 55 failures unclassified yet, comparison against a 2026-06-05 snapshot of the field. A paper is announced but I found none.

### 2.12 Others that moved WAA and are relevant

- **VLAA-GUI (Gemini 3 Flash manager, Seed 1.8 grounder), arXiv 2604.21375 [V].** 60.4 at 50 steps and 61.0 at 100.
  - Components: a Completion Gate (the instruction is rewritten into 1 to 3 UI-observable criteria checked every step), an independent Verifier Judge (same backbone, conservative rules, rejection reasons appended), micro-verification rules per action type, a three-tier Loop Breaker (modality switch after 2 no-change actions, strategy switch after 3 recurrences, reflection judge that blacklists the repeated action), a text Search Agent, a Coding Agent and a Grounding Agent.
  - WAA ablation at 100 steps: full 61.0; minus verifier 51.3 (-9.7); minus loop breaker 55.8 (-5.2); minus search 53.9 (-7.1). At 50 steps: minus verifier 51.3 (Office 32.6 to 11.6), minus loop breaker 52.6, minus search 49.4 (-11.0).
  - Failure statistics (OSWorld): over 86% of failed tasks end in a false completion claim; with the verifier still about 1/4 of accepted completions are wrong.
  - Honest negatives: with Gemini Flash at 15 steps all three tools hurt (they spend steps); with Sonnet 4.6 at 100 steps the loop breaker is worth only 0.04 points [S via a reading summary].
- **GUIDE (arXiv 2603.26266) [V].** Retrieves tutorial videos by subtitle and turns them into planning and grounding knowledge. WAA: Agent S3 + GPT-5.2 49.00 to 59.21 (+10.21), Qwen3-VL-32B 31.70 to 44.16 (+12.46). Domain gains largest in Office (47.8 to 57.8) and Media.
- **GUI-HARVEST (arXiv 2610.00948) [V].** An automatic harness optimiser. A harness evolved on OSWorld transfers frozen to WAA: GPT-5 with Agent S3 harness 50.88 to 64.75 (+13.87); Qwen3-VL-32B 38.21 to 44.68 with 31.68 for the stock Qwen harness.
- **CUA-Skill Agent (Microsoft, arXiv 2601.21123) [V].** 478 hand-built Windows skills with retrieval; GPT-5, 30 steps: 50.3 single run, 57.5 best-of-3; 117 distinct skills used across WAA.
- **PC Agent-E, WAA-V2 (arXiv 2505.13909) [V].** Not original WAA, but source of the harness critique in section 4.

---

## 3. Per-domain difficulty (Question 2)

### 3.1 Data, all from tables above unless noted

Task counts per the WAA paper: Office 43 (Calc 24, Writer 19), Web 30 (Chrome 17, Edge 13), System 24 (File Explorer 19, Settings 5), Code 24, Media 21, Utilities 12 (Notepad 2, Clock 4, Paint 3, Calculator 3) [V; the Sortech counts match this]. Other papers report different splits (GUIDE: Office 45, Utility 10 [V]; OS-Symphony's Code column implies 19 tasks because 13 infeasible tasks are reported separately [U, my inference from 8/19 = 42.11%]). Pin the exact `test_all.json` commit.

| Domain (tasks) | OS-Symphony GPT-5 | OS-Helix RL | VLAA Flash 50 | CoAct-1 100 | Sortech (15 steps) | oriel R10 run 1 | Human |
|---|---|---|---|---|---|---|---|
| Office (43) | 54.8 | 39.5 | 32.6 | 30.4 | 21/43 = 48.8 | Calc 13/24, Writer 15/19 = 28/43 = 65.1 | Calc 83.3, Writer 66.7 |
| Web (30) | 73.0 | 76.3 | 73.3 | 50.0 | 15/30 = 50.0 | 17/29 = 58.6 | 76.7 |
| System (24) | 75.0 | 75.0 | 87.5 | 83.3 | 20/24 = 83.3 | 21/24 = 87.5 | 83.3 |
| Code / VS Code (24) | 42.1 | 73.9 | 66.7 | 62.5 | 24/24 = 100 | 18/24 = 75.0 | 68.4 |
| Media / VLC (21) | 70.1 | 65.8 | 52.4 | 47.2 | 10.9/21 = 51.9 | 16/20 = 80.0 | 42.8 |
| Utilities (12) | 75.0 | 75.0 | 75.0 | 77.7 | 8/12 = 66.7 | 10/11 = 90.9 | 91.7 |

Sortech and oriel columns are my arithmetic from their per-app tables. oriel's Web denominator is 29 (one Chrome task excluded for an HTTP 500 evaluator), VLC is 20 (one setup failure), Utilities 11 (one Notepad scoring failure). Human data from the WAA paper Table 8.

### 3.2 What remains hard and why

**Office (LibreOffice Calc and Writer): the largest pool of lost points.** 28% of the score; best published agent systems 33% to 55%; oriel (Sonnet 5.5, UIA) got Calc 13/24 and Writer 15/19; Sortech Calc 11/24 and Writer 10/19.
- *Perception limits [V, WAA paper Appendix C.2]:* dense ribbons, Set-of-Marks missing icons, cells and text positions not captured, number formats misread (12345 becoming 0012345), text-range selection errors in Writer.
- *False completion [V, VLAA]:* removing the verifier drops Office from 32.6 to 11.6 at 50 steps. Typical case: Save As dialog opened, file never written.
- *Modal state [V/S]:* LibreOffice's first-run updater (about 8 to 9 minutes on first launch), "Pick an app" prompts, Document Recovery after a kill (about a fifth of tasks in oriel's round 4 before a clean slate was added), save-format prompts and wizards. Sortech needed 493 modal-repair audits across one run.
- *Domain knowledge [V, GUIDE]:* Writer +21.7 and Calc +19.2 points from tutorial knowledge on a weaker backbone.
- *Why code did not close it [V]:* OS-Helix's Office column stayed at 39.5 despite code and RL. Generic Python against a live LibreOffice instance is brittle. No WAA entry I found uses LibreOffice UNO as a typed channel [U: absence of evidence]. OpenComputer uses UNO only for task verification [V].

**Web (Chrome, Edge): high variance between systems, 47% to 76%.** Sortech: Chrome 8/17, Edge 7/13. OS-Symphony and OS-Helix reach 73% and 76%. Causes [V/U]: sliders, dropdown menus, pop-ups with non-obvious exits, visually similar settings pages (WAA paper); live-web tasks that drift over time [U]; an evaluator that returns HTTP 500 for one Chrome task in oriel's runs (every round) [V]. Search-style knowledge helps (VLAA minus search: Web 73.3 to 63.3 at 50 steps [V]).

**VLC (Media): lowest human success (42.8%, rated hardest at 2.4) [V].** Agents range from 39.8% to 80% with high noise from small n. Reasons [U, inference]: Qt preferences dialogs expose poor accessibility; tasks require side effects with ambiguous success states (snapshots, conversions, recording folder); the only bool-returning evaluator, `compare_videos`, is implicated in a scoring-script bug (section 4).

**VS Code (Code): tractable for code-capable agents, hard for GUI-only ones.** Sortech 24/24; OS-Helix RL 73.9; OS-Symphony 42.1; oriel 18/24. The tasks are mostly settings and extensions. Since an agent with a file and shell channel can edit `settings.json` and run `code --install-extension`, the gap between 42% and 100% is a channel gap. The relevant WAA-paper failure mode is GUI-only agents getting lost in Electron's UI [U].

**System (File Explorer, Settings): mostly solved, 75% to 92%.** Residual failures [V, WAA paper]: 7-zip dialog fields, counting words from displayed text. Each task is 4.2 points of this 24-task domain, so cross-paper differences are noise.

**Utilities (Paint, Notepad, Clock, Calculator): solved except Paint and Clock.** Sortech Paint 1/3 vs oriel 3/3, Clock 2/4 vs 3/4. Paint is canvas drawing (no accessibility tree); the WAA paper shows the colour-palette misalignment case [V]. Three tasks per app means any per-app claim has an uncertainty of ±30 points.

**Cross-domain failure structure [V]:**
- false completion (86% of failures with the verifier removed in VLAA's analysis; still more than 1/4 of accepted completions wrong);
- loops (Gemini Flash spends 4.9% of steps in detected loops; 2.8% with the breaker);
- command-layer errors on Windows (OS-Helix);
- hung or deadlocked apps (HCU's Calc deadlock under the baseline driver; oriel's "fallbacks for hung apps").

---

## 4. WAA-specific pitfalls (Question 3)

### 4.1 Evaluator and scoring

| # | Issue | Evidence | Tag |
|---|---|---|---|
| 1 | `show_result.py` scores an unparseable `result.txt` as 1.0 via `float(bool(result))`. A failed `compare_videos` (VLC task `aa4b5023-...-WOS`) writes `False` and counts as success; `run.py`'s own aggregator fails closed, so the two disagree (the reporter's example: 75% vs 25%). Reachable in a normal run; exposure is one task. | microsoft/WindowsAgentArena issue #86, 2026-09-23 | [V] issue text; I did not run it |
| 2 | The same script divides by zero if a domain is missing, so partial runs cannot be summarised. | issue #86 | [V] issue text |
| 3 | Infeasible tasks: 13 of 154. Success is "agent outputs FAIL". A weak model can score 86.7% on infeasible tasks while scoring 4.4% on feasible ones (Qwen2.5-VL-72B on OSWorld). WAA-V2 removed them (154 - 13 = 141 tasks, matching V2's 141). | PC Agent-E paper §4 and Table 4; OS-Symphony Table 10 | [V] |
| 4 | Evaluator flaw example: "clear YouTube history to find other histories" gave full credit for deleting the entire history. | PC Agent-E §4 | [V] |
| 5 | Partial credit exists. Some evaluators return fractions (VLC 0.906 in Sortech; HCU's 89.75/111). Aggregators that count successes vs sums of scores give different numbers. | Sortech, HCU | [V/S] |
| 6 | Task-list inconsistency: the WAA arXiv Table 7 lists only 146 tasks (8 System tasks missing). Domain counts differ across papers. | issue #74; GUIDE vs WAA paper | [V] |
| 7 | One Chrome task whose evaluator returns HTTP 500 in oriel's every full run, and one task each whose setup or scoring failed per layer. | oriel RESULTS.md | [V] |

### 4.2 Environment and setup

| # | Issue | Evidence | Tag |
|---|---|---|---|
| 8 | No VM state reset between tasks in the stock harness; earlier tasks can affect later ones. Fixed by snapshot restore. | PC Agent-E §4 | [V] |
| 9 | Initial-state failures (unstable network, apps not launching, lag): 10% to 30% depending on hardware; a validator with up to 3 restarts brought it below 5%. | PC Agent-E §4 | [V] |
| 10 | The setup no longer completes unpatched: LibreOffice 24.8.2 mirrors 404, the Caddy download hangs, pywin32 312 cannot import `win32ui` without the MFC runtime so the in-VM server dies. A fresh Windows evaluation ISO (build 26300) and a Windows cumulative update that disables nested virtualisation on AMD (WSL issue cited) also bit. | oriel `bench/waa/README.md` | [V] |
| 11 | LibreOffice's first-run updater runs for minutes (about 525 s measured) and may close LibreOffice without opening the app; each task needs a clean slate that closes "Pick an app" and Document Recovery dialogs. Windows Update, orchestrator, SysMain and search indexing were turned off in oriel's rounds 6 onward. | oriel README and RESULTS | [V] |
| 12 | A harness bug class: when the model API answered 429, `run.py` still scored the tasks and wrote rows (85 of 153 rows for oriel, 95 of 152 for the competitor in R10 run 2). Aggregating such a run silently reports about 0%. | oriel RESULTS.md "not a fair run" | [V] |
| 13 | UI Automation tree queries can take seconds to minutes on complex screens (the WAA paper says so); an unchanged UIA setting (`AutoSetFocus`) stalls every action for 2 s on a locked or busy desktop (8 ms with it off). | WAA paper §4; oriel `design.md` | [V] |
| 14 | Hardware matters: nested KVM vs bare metal changes speed and stability; oriel moved from a droplet to bare-metal KVM in R10. Run-to-run variance within the same system is 4 to 6.5 points on completion (oriel's bootstrap; same-system runs differed on 17/153 and 22/153 tasks). | oriel RESULTS.md | [V] |

### 4.3 Budgets and definitions

- **What is a step.** WAA's cap is agent steps. Papers differ: CoAct-1 15/50/100 steps; Sortech 15; Agent S3 50 and 100; HCU "Steps" vs "tool calls" (one HCU call can execute up to 64 actions; I did not confirm how its "Steps" count batch members [U]); oriel counts model turns (50) plus 900 s wall clock. Batched interfaces make "50 steps" non-comparable unless each atomic action counts.
- **Budget sensitivity.** CoAct-1 gains 31 points from 15 to 100 steps [V]; VLAA with Sonnet 4.6 at 15 steps outperforms the best published 50-step system on OSWorld [S]; Sortech reports 64.22 at 15 [S]. A system that is not step-bound (HCU: mean 17 steps; Claude hit 0 step limits on OSWorld at 100 steps with the baseline driver [V]) gains little from a larger cap.
- **Difficulty mode.** WAA has a `diff_lvl="hard"` option in which the agent must set up the task itself (open the right app); default is `normal` [V, repo update note of 2024-11-10]. State the mode.
- **Route policy.** Instructions like "open Notepad and type X" can be satisfied by writing the file directly. Sortech enforces the named route and reports 0 violations; many results do not say whether they would pass such a check [S]. Disclose which interpretation was used.

### 4.4 Known-infeasible task list

I did not find a published list of the 13 infeasible task IDs. OS-Symphony counts 13 in its "Inf." column [V]. WAA-V2's 141 tasks are the 154 minus the infeasible ones [V arithmetic, U on identity]. The reliable way to get the IDs is to inspect `evaluation_examples_windows/test_all.json` for tasks whose evaluator is the infeasible marker [U: file layout from memory; check before relying]. oriel's `tasks.json` marks 13 infeasible tasks too [V].

---

## 5. What a credible technical report needs (Question 5)

### 5.1 How paperswithcode.co works now [V unless noted]

- Run by Hugging Face. A paper on arXiv is indexed when submitted through huggingface.co/papers/submit; non-arXiv sources (blog posts, technical reports, model pages) enter a review queue (<https://paperswithcode.co/submit>, "Read the submission and rate-limit policy").
- Evaluations are keyed on (task, dataset, metric). AI agents ("add-evals") populate results from papers; a `/verify-evals` step "checks whether they all measure the same thing and compare apples-to-apples". A maintainer approves edits manually. Trusted HF users can add evaluations. The old paperswithcode.com policy required a preprint, conference or journal paper, with code "strongly encouraged but not required". Leaderboards can separate horizons ("separated by maximum execution horizon").
- The WAA repo has no official submission channel I could find: issue #92 asks how to submit a Windows agent and issue #85 asks Microsoft to verify pwc entries; I saw no maintainer answers [V on the issues' existence, U on the absence of replies].
- Existing precedent: the 50-step board accepts a best-of-3 row (Agent S3 bBoN 54.1), and rows with unstated budgets (UI-Mate, "—" in OS-Helix's table). Do not rely on the gate catching either, and do not depend on it being lax: your report is the thing a reader will check.

### 5.2 Checklist for a result that is accepted and comparable

**Submission mechanics**
1. An arXiv preprint (or HF-indexed technical report) titled so the system and benchmark are clear. Name the row as "Trice w/ Claude Opus 5.5" in the pattern "OS-Symphony w/ GPT-5". Submit via HF papers; then request or add the eval row. Link code, or at minimum the harness and per-task results.
2. One primary row: **WindowsAgentArena (50 steps)**, single run, full 154 denominator, success rate as the mean score (partial credit included) *and* the count of fully solved tasks.

**Protocol statement (put it in one table)**
3. Benchmark: WAA commit hash, `test_all.json` hash, Windows image build, VM resources, `diff_lvl` (normal), evaluator patches (list every one, with diffs), whether the VM was snapshot-restored per task.
4. Model: exact model ID, date, effort and thinking settings, temperature, any tool-use beta flags.
5. Step cap: define it as the number of atomic actions; if verbs batch several actions per call, count each member; also report model turns, tool calls, wall time, input and output tokens and cost per task. HCU is a template (cost-aware reporting) [V].
6. Observation and action channels: accessibility tree, screenshots, shell, verbs. Say what is available on every task, whether consent was auto-granted for the benchmark, and what the sandbox forbids.
7. Allowed external knowledge: web search, tutorial retrieval, memory across tasks. If any, label them (OS-Symphony and VLAA use search, UI-Mate does not).
8. Run count and variance: at least 3 full runs reported as mean with bootstrap interval; oriel's own intervals (±5 points) show why a single run cannot rank systems closer than that [V].

**Honesty features**
9. Report feasible (141) and infeasible (13) separately and total. Do not default to FAIL; show the infeasible score and the false-FAIL rate on feasible tasks. [V rationale: PC Agent-E]
10. Report per-domain and per-application results with task counts (small denominators: Paint, Clock, Notepad).
11. Release per-task results, trajectories, and scoring rows including failed or errored runs. Re-score from raw `result.txt` with a fail-closed parser (see issue #86); state which aggregator you used.
12. Treat harness errors explicitly: rows from API errors, setup failures and evaluator HTTP errors are excluded and counted, not scored 0 silently, and the run is repeated. [V failure mode: oriel run 2]
13. No tuning on the test set. oriel's rule is a practical template: dev and held-out halves (84/67 tasks in its R10 split) with the held-out half untouched while developing [V]. If any prompt, verb or knowledge was written after reading WAA tasks, say so and give the held-out score.
14. Separate rows for: best-of-N or selection results; any second-run replay of learned paths on tasks seen in a previous run; any WAA-derived demonstrations (UI-Mate's self-demo is the cautionary example [V]); any runtime patches that change app behaviour.
15. State known benchmark flaws you encountered and how you handled them (section 4), and provide a "fixed-evaluator" score only as an additional, clearly labelled row.

---

## 6. Where Trice can go beyond (Question 4) and the ranked list

### 6.1 Candidate directions with honest prior-art checks

Prior-art status uses: **published** (a system and numbers exist), **partial** (the ingredients exist, the combination does not), **open** (I found no source).

**A. Verb contracts with declared read-back postconditions, enforced at run time.** Every verb declares what must be true afterwards and how to read it back (a spreadsheet range's values, a file's saved bytes, a setting's value), and the runtime checks it before the agent may claim done.
- *Exists:* HCU wait steps and `assert_ax` / postconditions in a batch [V]; VLAA's completeness gate on UI-observable criteria [V]; StateAct's narration-blind finish gate that inspects persisted state (caught only 8 of 76 non-perfect tasks, wrongly passed 68, because it checks structure not value) [V]; VeriCUA (propose, then verify with GUI and code checks, abstain on unresolved) [V]; Interactive Reward Agent (propose completion conditions, verify with system, app and GUI tools) [V]; OpenComputer's per-app verifiers over UNO, CDP, SQLite [V]; TutorialGUI skills with verified effects [V].
- *Partial:* contracts attached to *sandboxed, consent-gated verbs* so the verifier is derived from the action's own type, not improvised by an LLM per task, and the same contract drives consent text, replay checks and the independent self-check. I found no source that does this.
- *Honest limit:* StateAct shows a state check cannot adjudicate value correctness (wrong answer re-derived from the same source). Value checks need independent derivation or a second model family.

**B. Typed live-document verbs for Office through UNO/COM.** Calc and Writer verbs operate on the open document (ranges, formats, styles, find and replace, save-as with explicit format-keep) and read back what they wrote.
- *Exists:* generic Python code actions (CoAct-1, Agent S3, OS-Helix) [V]; OS-Helix Python-only on Windows with brittle command layer [V]; UNO used for *verification* (OpenComputer) [V]; hand-built skill libraries (CUA-Skill, 478 skills, Windows) [V].
- *Open [U]:* no WAA entry uses a typed UNO/COM channel with sandboxing and consent. New: typed, capability-limited document verbs, with the undo stack intact and read-back.
- *Why plausible:* Office is the biggest pool of lost points (section 3).

**C. Evidence-bearing infeasibility.** Declaring a task impossible requires a recorded negative search (UIA `find` over the relevant windows and menus, settings-page enumeration), not a model hunch.
- *Exists:* OS-Symphony's Infeasible state in its reflection protocol [V]; PC Agent-E suggests checking agents' rationale for declaring impossibility [V].
- *Open [U]:* an evidence standard enforced by the runtime. Value: honesty for real users (refusing impossible requests correctly) and fewer false FAILs on feasible tasks.

**D. Verified replay of learned paths with checkpoint-level fallback.** Compile successful traces into verb sequences with postconditions; replay without the model; at the first failed postcondition hand control to the model from that exact state.
- *Exists:* CUA-Skill Replay and RAG agents [V]; AWM, SkillWeaver, Skill-Evo4GUI (+5.7 to +18.6 points after warm-up on OSWorld domains), EvoSkill-GUI, TutorialGUI (replay-exploration with verification), FlowEvo and SCAFFOLD (workflow-to-skill compilation) [V]; UI-Mate DemoCUA (guidance, live veto, `subtask_complete`) [V]; a mining study reporting that mined skills do not transfer reliably [V].
- *Partial:* what remains new is *per-user, consent-aware, effect-checked replay evaluated for cost, latency and variance*, not accuracy. On WAA single-run it earns about nothing.

**E. Transactional execution with app-level undo and compensation.** An action journal that tags each verb reversible, compensatable or irreversible, and rolls a failed attempt back inside the step budget.
- *Exists:* TClone (fork and rollback of a live GUI workspace, KVM/CRIU comparison) [V]; Planarian statepoints with compensating actions [V]; Cordon semantic transactions [V]; DeltaBox and Crab sandbox checkpoint [V]; TaskVM's reversible/compensatable/irreversible taxonomy for GUI agents [V].
- *Open [U]:* undo through the application's own undo stack and document revert, driven by UIA verbs, as part of a normal desktop agent loop rather than a VM-level primitive. Modest score effect, high safety value.

**F. Cross-family independent verifier restricted to state probes.** A second model family reads only probe outputs, never the narrative.
- *Exists:* bBoN mixed-model selection beats single family (72.6 vs 69.9, OSWorld) [V]; VLAA's same-backbone verifier has acknowledged agreement bias [S]; StateAct's narration-blind gate [V].
- *Partial:* the cross-family plus probes-only combination.

**G. Modal and blocker arbitration as typed events.** A modal dialog is surfaced as a structured blocker with its actions, owner window and default, so the agent cannot silently ignore a save, recovery or firewall prompt.
- *Exists:* Sortech's LibreOffice modal repair (WAA-targeted) [S]; HCU stops a batch on `window_changed` [V]; oriel's `+ window` change reports [V].
- *Partial:* general, typed, policy-aware arbitration (which dialogs the user must approve). Value shows up in Office.

**H. Per-app, per-model channel reliability learned online.** Route between AX, shell, verbs and screenshot using measured success per app and control class, adapting to the model's habits (Claude prefers GUI at 94% and never switches channel after errors [V]).
- *Exists:* trained routing (ToolCUA, HybridCUA, OS-Helix) [V]; skill-based steering (HCU) [V]; path-selection confusion documented [V].
- *Open [U]:* online, per-user, per-app adaptive routing for an API model. Small score impact, real product value.

**I. Application knowledge retrieval for unfamiliar UIs.**
- *Exists:* OS-Symphony multimodal searcher (+22% relative on daily tasks vs no search) [V]; VLAA search agent (-11 points on WAA at 50 steps if removed) [V]; GUIDE (+10.2 on WAA) [V]; TutorialGUI [V].
- *Partial:* a coordinate-free, verb-level knowledge format fed to a strong model; gains for Opus-class models will be smaller than for the weak backbones tested.

**J. Selection among N with Trice's own self-check as the judge.**
- *Exists:* bBoN [V], WebJudge-style selection [V].
- *Partial:* using a state-probe self-check as the selector instead of a narrative judge. Must be reported as its own row.

### 6.2 Rejected because they are WAA-specific (not acceptable for Trice)

- Per-task prompts, per-task verbs, or learned paths built from the 154 WAA tasks.
- Always answering FAIL, or biasing toward FAIL (infeasible hacking).
- Editing evaluator-visible files directly when the instruction names a GUI route, without disclosing it.
- LibreOffice or Chrome workarounds keyed to WAA task text.
- Disabling or patching evaluators, or resetting state mid-episode.
- Using WAA evaluator code to shape rewards or prompts.

### 6.3 Top 10 improvements, ranked

**How to read the estimates.** The baseline is an assumed first Trice WAA score of 65 to 72 with Claude Opus 5.5, based on oriel (Sonnet 5.5, UIA only, 59% to 73%) and plain frontier models (68.8 to 70.4) [V/S]. Ranges are points of the 154-task score, not independent: they overlap, and the achievable ceiling is about 74.5 (human) to the low 80s (HCU on its subset). Effort: S under a week, M 1 to 3 weeks, L over a month. Impacts are my estimates with the stated reasoning; they are not measurements.

| Rank | Improvement | Impact on WAA score | Effort | General or WAA-specific |
|---|---|---|---|---|
| 1 | Evidence-gated completion: verb contracts with read-back postconditions plus an independent, narration-blind state-probe verifier; on rejection, repair within the remaining budget (direction A, F) | +2 to +6 | M | General |
| 2 | Typed live-document verbs for LibreOffice Calc and Writer via UNO or COM, with read-back and explicit save-format handling (direction B) | +2.5 to +5.5 | L | General |
| 3 | Modal and blocker arbitration plus hung-app resilience: typed blockers, UIA timeouts, deadlock fallbacks, clean recovery (direction G) | +1.5 to +4 | M | General |
| 4 | Windows-native command channel: tested PowerShell, registry and settings-file idioms with dry run, read-back and one-plan consent (OS-Helix's failure layer) | +1 to +4 | M | General |
| 5 | Application knowledge retrieval at verb level for unfamiliar UIs (direction I) | +1 to +3 | M | General |
| 6 | Best-of-N with the self-check as selector (direction J) | +3 to +6, **separate row only** | M | General |
| 7 | Evidence-bearing infeasibility (direction C) | +1 to +2.5 | S | General |
| 8 | Loop and stall detection with forced modality or strategy switch | +0.5 to +2 | S | General |
| 9 | Tool ergonomics for Claude: structured errors with corrected-call hint and "input emitted?" bit, Claude-native screenshot vocabulary, a short usage skill | +0.5 to +2 | S | General |
| 10 | Verified replay of learned paths and routines with checkpoint fallback (direction D) | 0 to +1 on WAA single run; cost, latency and variance gains | L | General |

**Reasoning per item**

1. **Evidence-gated completion.** VLAA's verifier is worth 9.7 points overall at 100 steps and 21 points on Office at 50 steps on a weak Gemini Flash backbone [V]; with Sonnet 4.6 on OSWorld it is worth 2.9 [V], and false completion is 86% of failures [V]. Opus 5.5 is closer to Sonnet than to Flash, and a state-probe gate checks value less well than structure (StateAct 8 of 76 caught) [V]. Hence the central estimate is about +3, wide range for backbone uncertainty and verifier errors. Trice already has an independent post-run self-check; the gain comes from making it run *before* done and loop back.
2. **Office verbs.** Office is 43 tasks; best agents 33% to 55%, oriel 65% on this slice. If a typed channel moves Office by 10 to 20 points (from 50 to 60 to 70), that is 43/154 times 10 to 20 = +2.8 to +5.6. Risk: UNO on Windows needs the LibreOffice Python runtime; LibreOffice's modal state still intrudes; some tasks expect the GUI route (disclose).
3. **Blockers and hung apps.** Sortech logged 493 modal audits; oriel's harness-level fixes (clean slate, hung-app fallbacks, paced SendInput) moved its score 59% to 65% across rounds 3 to 4 and several points more later [V]. The portion attributable to Trice depends on which of these Trice already handles; range reflects that.
4. **Windows command channel.** Code access is +10.6 on OSWorld and hybrid vs GUI-only is +15.6 on WAA [V]; for a model with a shell already, the marginal gain is in VS Code (oriel 18/24 vs Sortech 24/24 = up to +3.9 points) and File Explorer/Settings. oriel's own shell experiment (round 3) added only +3 tasks [V], hence a cautious range.
5. **Knowledge retrieval.** GUIDE +10.2 and VLAA search +7 to +11 are for weaker backbones [V]; Opus 5.5 should gain a third of that at most [U]. Disclose the external lookup.
6. **Best-of-N.** bBoN N=3 gave +5.1 at 50 steps [V]. A strong self-check judge raises the value; three times the cost. It is a different protocol from a single run, so it cannot be the headline.
7. **Infeasibility.** 13 tasks is 8.4% of the score; OS-Symphony GPT-5 gets 7 of 13 and GPT-5-Mini 9 of 13 [V arithmetic]. Taking 7 to 11 of 13 correctly would add 0 to 4 tasks with a mid-case of +2 tasks = +1.3; the range allows for evidence-gating costing some correct FAILs. Must not turn into FAIL-by-default.
8. **Loop breaker.** Worth 3.5 to 5.2 points for Gemini Flash at 50 to 100 steps, 0.04 for Sonnet 4.6 at 100 steps [V/S]. For Opus 5.5 near zero to 2.
9. **Ergonomics.** HCU's skill cut call errors from 18.97% to 5.92% and repeated schema failures from 44.7% to 0.4% [V]; the effect on score is mostly through fewer wasted steps and lower cost. Vocabulary alignment moved Opus 5.5 by +0.82 [V], within noise.
10. **Verified replay.** WAA tasks are one-shot; replay needs repeats. The honest value is cost and variance (run-to-run flips are 17 to 22 of about 153 tasks [V]); on the 154 tasks the gain is about zero unless a second pass is reported separately.

**Stacking.** Items 1 to 5 plus 7 to 9 are plausibly +8 to +15 in total over a baseline of 65 to 72, which would put a single run in the high 70s to low 80s only if the baseline is already high; a more careful central expectation is 74 to 80 [U]. Anything above the human level of 74.5 needs the held-out check in section 5.

### 6.4 Suggested order of work

1. Build the harness and report skeleton first (section 5): fail-closed scoring, snapshot per task, dev and held-out split, error-row detection. Without it no later number is believable.
2. Items 1 and 3 together (contracts, blockers). They share one mechanism: typed state events with read-back.
3. Item 2 (Office verbs) as the largest single gain.
4. Items 4, 7, 8, 9 as small, cheap edits while collecting dev-split results.
5. Items 5, 6, 10 last; report them as separate rows or ablations.

---

## 7. Limits of this research

- I did not read Trice's code or docs; Trice's current behaviour is taken from your description.
- HCU Appendix B.1 (why 111 of 154 tasks) and its per-component ablation numbers were not captured. The 111-task result is therefore a relative result only.
- UI-TARS-2 and CoAct-1 failure analyses were read from search excerpts, not full PDFs.
- Sortech's result is a company blog and press piece; no paper or per-task data is public that I found.
- Domain-split numbers come from different task partitions (infeasible tasks counted in or out of their domains); cross-paper domain comparisons are indicative.
- I did not run anything, including the scoring-script bug in issue #86; it is as reported by the issue author.
- Dates and arXiv identifiers are as the sources served them on 2026-12-13.

## 8. Sources

Benchmark and leaderboards
- WAA paper (ICML 2025): <https://arxiv.org/html/2409.08264>, repo <https://github.com/microsoft/WindowsAgentArena>, issues <https://github.com/microsoft/WindowsAgentArena/issues> (#74, #85, #86, #92)
- pwc.co boards: <https://paperswithcode.co/benchmark/windowsagentarena-50-steps>, <https://paperswithcode.co/benchmark/windowsagentarena>, submit page <https://paperswithcode.co/submit>, HF relaunch note <https://huggingface.co/blog/nielsr/paperswithcode-launch>
- Coarena registry: <https://coarena.ai/benchmark/catalog/windows-agent-arena>
- Sortech field table and run write-up: <https://frontier.sortech.co.kr/articles/waa-leadearboard>, <https://frontier.sortech.co.kr/articles/waa-leadearboard-1st-place>, press <https://www.etnews.com/20260710000004>

Systems
- UI-Mate: <https://arxiv.org/html/2608.15930>, <https://ui-mate.github.io/>
- OS-Helix: <https://arxiv.org/html/2610.22234>, <https://github.com/OS-Copilot/OS-Helix>
- OS-Symphony: <https://arxiv.org/html/2601.07779>, <https://github.com/OS-Copilot/OS-Symphony>
- Agent S3 / bBoN: <https://arxiv.org/html/2510.02250>
- UI-TARS-2: <https://arxiv.org/html/2509.02544>
- CoAct-1: <https://arxiv.org/html/2508.03923>
- RoTS: <https://arxiv.org/html/2605.29447>
- HybridCUA: <https://zjureal.com/HybridCUA>, <https://github.com/ZJU-REAL/HybridCUA>
- ToolCUA: <https://arxiv.org/html/2605.12481>
- HCU: <https://arxiv.org/abs/2610.41432>, <https://github.com/microsoft/Hybrid-Computer-Use>
- VLAA-GUI: <https://arxiv.org/html/2604.21375v3>, <https://ucsc-vlaa.github.io/VLAA-GUI>
- GUIDE: <https://arxiv.org/html/2603.26266>; GUI-HARVEST: <https://arxiv.org/html/2610.00948v1>; CUA-Skill: <https://arxiv.org/html/2601.21123>
- PC Agent-E and WAA-V2: <https://arxiv.org/html/2505.13909v1>, <https://github.com/GAIR-NLP/WindowsAgentArena-V2>
- oriel and harness notes: <https://github.com/YordiLorenzo/oriel>, <https://github.com/YordiLorenzo/oriel/blob/main/bench/waa/RESULTS.md>, <https://github.com/YordiLorenzo/oriel/blob/main/bench/waa/README.md>

Prior-art checks (section 6.1)
- Verification: StateAct <https://arxiv.org/html/2607.22798>, VeriCUA <https://arxiv.org/html/2610.40578>, Interactive Reward Agent <https://arxiv.org/html/2607.25904>, OpenComputer <https://arxiv.org/html/2605.19769>
- Skills and replay: Skill-Evo4GUI <https://arxiv.org/html/2609.04869>, TutorialGUI <https://arxiv.org/html/2611.41263>, EvoSkill-GUI <https://arxiv.org/html/2609.17653>, FlowEvo <https://arxiv.org/html/2607.21596v2>, SCAFFOLD <https://arxiv.org/html/2609.05511>, SkillWeaver <https://github.com/OSU-NLP-Group/SkillWeaver>, AWM <https://proceedings.mlr.press/v267/wang25bx>, SKILL.md mining <https://arxiv.org/html/2606.20363>
- Rollback and transactions: TClone <https://arxiv.org/html/2605.17320>, Planarian <https://arxiv.org/html/2609.35366v1>, Cordon <https://arxiv.org/html/2606.17573>, TaskVM <https://arxiv.org/html/2610.20100>, DeltaBox <https://arxiv.org/html/2605.22781>, Crab <https://arxiv.org/html/2604.28138>
