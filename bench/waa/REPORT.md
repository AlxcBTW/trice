# Trice on WindowsAgentArena (50 steps): technical report

Status: **draft, no full run yet.** Every number in the results section is a placeholder until the full run has finished. Nothing is filled in that has not been measured. Numbers that are already measured are marked as development-set numbers.

Target board: "WindowsAgentArena (50 steps)" on paperswithcode.co.

## 1. What Trice is

Trice is an open-source personal AI for Windows and Mac with a Rust core (repository `AlxcBTW/trice`). For this benchmark it is a harness around one model, **Claude Opus 5.5** (`claude-opus-5-5`). There is no second model, no planner model and no ensemble.

- **Actions.** Trice acts through Windows UI Automation (UIA): it reads the controls of an app and clicks, types or presses keys on them by name. Screenshots are a fallback for what UIA cannot name, and a way to look at the result. It also has verbs for files, documents and PowerShell.
- **Consent.** Every verb that changes something asks first. In this run Trice's autonomy is `ask` and the harness answers every prompt with `yes`. Each answer is counted (`consents_asked` in `summary.json`). The model does not see the prompts.
- **Self-check.** When Trice thinks the job is done it runs a check turn that looks at the result. A verb can carry a "done sentence" that the check is held to, for example a document open from a file is done only once the file holds the change. If the check finds the job not done, or is unsure, Trice exits non-zero and the harness records FAIL.
- **Turn limits.** Trice caps itself at 40 model turns plus 8 for the check (`TURNS` and `CHECK_TURNS` in `crates/app/src/answer.rs`). The build fails if the two sum to more than 50.
- **No task knowledge.** Trice has no task-specific prompt, hint or instruction text. Before every task the harness empties Trice's data folder (log, learned conventions, grown verbs, settings, servers). Only `compiled`, the compile cache of the built-in verbs, stays.
- **Version fields.** The Trice build is recorded as `trice_commit` in every task's `summary.json`, and as `commit` in `results.json`. The full run uses one fixed commit for all 154 tasks: main at the time the user gives the go. Placeholder: `FULL_RUN_COMMIT`.

## 2. Setup

- **Benchmark.** The original WindowsAgentArena, `microsoft/WindowsAgentArena` at commit `6d39ed88c545a0d40a7a02e39b928e278df7332b`, all 154 tasks of `test_all.json`. WAA-V2 is not used. No task config and no evaluator was changed.
- **VM.** WAA's Windows 11 Enterprise Evaluation image (build 26100) runs in QEMU through dockur/windows inside a Docker container on one Windows PC (Docker Desktop, WSL2, KVM). Limits: 8 GB RAM, 8 cores, one VM at a time. Hyper-V enlightenments are off (`HV=N`), because with them the guest froze during first-run setup on this AMD PC.
- **Fresh state per task.** The prepared image (the "golden image") is never written during runs. Every task boots a new VM on a new copy-on-write qcow2 overlay of it and deletes the overlay afterwards. No state leaks from one task to the next. Stock WAA does not reset the VM between tasks.
- **Agent in the VM.** Trice runs inside the logged-in desktop session of the VM. `bench/waa/agent/run_trice.py` replaces WAA's `run.py`: it sets up the task with WAA's own config steps, hands the instruction to Trice, waits, and runs WAA's own evaluator.
- **Instruction text.** The task instruction goes to Trice unchanged, plus one fixed sentence for all tasks that asks Trice to begin its answer with `INFEASIBLE` when the app, file or setting the task names does not exist. WAA's own agents get the same in their prompts.
- **Step cap: 50 atomic actions.** Each verb call is one step. Each step inside a `do-steps` batch (several UI steps sent as one verb call) counts on its own. The harness counts the actions in Trice's log and scores the task 0 when there are more than 50 (`step_limit_exceeded`). Both numbers are recorded per task: `verb_calls` and `steps` (atomic). The cap is enforced on `steps`.
- **Time cap.** 10 minutes per task.
- **Single run.** Every task runs once. No retries, no best-of-n, no task selection, no restarts after a failure. A task that crashed or never started counts as a failure and stays in the denominator.
- **Infeasible tasks.** 13 of 154. They count as success only when Trice answers `INFEASIBLE` (harness `FAIL`). `FAIL` is never the default. Per task, `fail_returned` is recorded.
- **Scoring.** `bench/waa/scripts/summarize.py` reads each task's `result.txt` from WAA's evaluators. It fails closed: a missing or unparseable result is 0, and a row whose model call failed (`api_error`) is a failure reported in its own line. We do not use WAA's `show_result.py`, because it scores an unparseable `result.txt` as 1.0.
- **Evidence.** Per task: `trice-log.jsonl`, `trice-out.txt`, `trice-err.txt`, `result.txt`, `summary.json`, `before.png` and `after.png`, scanned for secrets before upload.
- **Prices used for cost.** $4 per million input tokens, $20 per million output tokens, cache reads $0.20 per million.

## 3. Disclosures

### Changes to the golden image (not to any task)

1. **Chrome for Testing 135.0.7049.114 replaces Chrome 159.** Chrome 136 and later refuse `--remote-debugging-port` on the default profile, and WAA predates that. Its task configs launch `google-chrome --remote-debugging-port=1337`, and 26 of 154 tasks (17 Chrome, 9 Edge) rely on the port. Nine Chrome getters talk to it and sixteen read files under `%LOCALAPPDATA%\Google\Chrome\User Data`. On Chrome 159 the port never opened. We put Chrome for Testing 135 at the path WAA's `google-chrome` alias points to, added a junction `%LOCALAPPDATA%\Google\Chrome for Testing` to `%LOCALAPPDATA%\Google\Chrome` so the profile path the getters read resolves, and disabled Google Update. Checked without a model: the port listens, 9222 answers, tabs open over the debug protocol, and the profile files resolve. Edge 122 is unchanged.
2. **VLC first run.** A fresh VLC shows a modal "Privacy and Network Access Policy" dialog. We started VLC once in the golden image and accepted it with its defaults, and confirmed a second start shows no dialog. No other preference changed. VLC may ask about updates again about three days after that first run; if it does, that prompt is Trice's to handle.
3. **LibreOffice warm-up.** LibreOffice's first start (profile creation, extension sync, an update window, a one-time "select an app for https links" prompt) takes minutes and would block each of the 43 LibreOffice tasks for a reason unrelated to the agent. It was run once in the golden image until a second start ended in seconds with no dialog. The update check is off. LibreOffice dialogs that appear during a task are not closed by the harness.
4. **Setup patches.** The VM setup scripts are patched where their downloads no longer work (LibreOffice mirror, Caddy download, the Visual C++ runtime for pywin32, hidden server windows). They are the same for any agent (`bench/waa/patches/patch_setup.py`).

The prepared Windows image stays on the machine that built it and is not distributed.

### Development set

The first 20 tasks we ran served as a **development set**. Their failures drove general fixes to Trice. A re-run of the 8 that failed was a check on those fixes, not a score. **The reported score comes only from one fresh full run.** It will be reported on all 154 tasks and, separately, on the 134 tasks outside the development set.

The 20 tasks (a fixed spread over the domains; none is infeasible):

| Domain | Task id |
|---|---|
| file_explorer | `016c9a9d-f2b9-4428-8fdb-f74f4439ece6-WOS` |
| file_explorer | `0c9dda13-428c-492b-900b-f48562111f93-WOS` |
| libreoffice_calc | `01b269ae-2111-4a07-81fd-3fcd711993b0-WOS` |
| libreoffice_calc | `035f41ba-6653-43ab-aa63-c86d449d62e5-WOS` |
| notepad | `366de66e-cbae-4d72-b042-26390db2b145-WOS` |
| notepad | `a7d4b6c5-569b-452e-9e1d-ffdb3d431d15-WOS` |
| chrome | `030eeff7-b492-4218-b312-701ec99ee0cc-wos` |
| chrome | `06fe7178-4491-4589-810f-2e2bc9502122-wos` |
| microsoft_paint | `15f8de6e-3d39-40e4-af17-bdbb2393c0d9-WOS` |
| microsoft_paint | `3544ac9a-6aee-4a0b-a203-bc7b59b272b6-WOS` |
| libreoffice_writer | `0810415c-bde4-4443-9047-d5f70165a697-WOS` |
| libreoffice_writer | `0a0faba3-5580-44df-965d-f562a99b291c-WOS` |
| settings | `37e10fc4-b4c5-4b02-a65c-bfae8bc51d3f-wos` |
| settings | `46adf721-2949-4426-b069-010b7c128d8f-wos` |
| vs_code | `0ed39f63-6049-43d4-ba4d-5fa2fe04a951-WOS` |
| vs_code | `276cc624-87ea-4f08-ab93-f770e3790175-2-WOS` |
| msedge | `004587f8-6028-4656-94c1-681481abbc9c-wos` |
| vlc | `215dfd39-f493-4bc3-a027-8a97d72c61bf-WOS` |
| windows_calc | `28b91a24-5d97-4c2a-891c-dccbd3820c62-WOS` |
| clock | `02F10F89-7171-4D37-8550-A00BA8930CDF-2-WOS` |

One more task, Settings `9504989a`, ran once in the pipeline smoke test (it passed) and drove no change. It is not in the development set, so it stays in the 134 unseen tasks. The smoke test also ran Notepad `366de66e` and Settings `37e10fc4`, which are in the list above.

### Fixes that came from development-set failures

All are general changes to Trice, with no task id, task text or app-specific rule in them. Commits on main:

| Commit | Change | Came from |
|---|---|---|
| `4a297ed` | `write-document` writes exactly the text given, with no added final newline | notepad `a7d4b6c5` |
| `1260b1a` | verbs carry a done sentence that the check is held to; the system prompt asks to save in the file's own format, to read loosely named requests by intent and to take the plainest reading of a result form; `run-command` refuses PowerShell that would write a byte order mark into JSON, YAML or TOML | writer `0810415c`, vs_code `276cc624`, vlc `215dfd39`, file_explorer `016c9a9d` |
| `4813be9` | the save rule is worded plainly | writer `0810415c` |
| `d3710ec` | a `drag` verb: press, move along a path, release | paint `15f8de6e` |
| `40dfcc9` | `press-keys` knows sign names (backslash, minus, comma, ...), and when the window it looked at has closed, keys go to the app's front window | writer `0a0faba3` |

Other commits in the same period (for example `2d1f5c6`, a retry in the selection lookup found on CI) did not come from development-set failures.

Development-set re-run on `d3710ec`: 3 of 8 failed tasks passed, 5 still failed (details in `docs/benchmark.md` and `bench/waa/results/dev-rerun-d3710ec/`). That is a check on the fixes, not a result.

### Cost and time per task (development set, measured)

- First 20-task subset plus two re-runs and one smoke run: 21 model runs, about $4.1 to $4.6, about $0.19 to $0.22 per task, about 117 s per task including the VM boot.
- Re-run of 8 tasks on `d3710ec`: about $2.0 to $2.3 (3.1M input tokens, 2.9M of them cache reads, 23k output tokens). LibreOffice Writer tasks cost the most.
- Full-run cost and time: placeholder (section 4). Estimate before the run: about $30 to $34 and about 5 hours on one VM.

## 4. Results

All values below are placeholders until the full run has finished.

| Measure | Value |
|---|---|
| Trice commit | `FULL_RUN_COMMIT` |
| Model | `claude-opus-5-5` |
| Date of the run | `TBD` |
| WAA commit | `6d39ed88c545a0d40a7a02e39b928e278df7332b` |
| Step cap | 50 atomic actions |
| Tasks run / selected | `TBD / 154` |
| **Overall success rate, all 154** | `TBD` |
| **Success rate, 134 tasks outside the development set** | `TBD` |
| Feasible tasks (141) | `TBD` |
| Infeasible tasks (13) | `TBD` |
| Tasks with API errors (counted as failures) | `TBD` |
| Tasks over the step cap | `TBD` |

Per app:

| App | Tasks | Score | Rate |
|---|---:|---:|---:|
| `TBD` | `TBD` | `TBD` | `TBD` |

Steps, tokens and cost:

| Measure | Mean | Median | Total |
|---|---|---|---|
| Atomic steps per task | `TBD` | `TBD` | `TBD` |
| Verb calls per task | `TBD` | `TBD` | `TBD` |
| Input tokens (of which cached) | `TBD` | `TBD` | `TBD` |
| Output tokens | `TBD` | `TBD` | `TBD` |
| Cost in USD | `TBD` | `TBD` | `TBD` |
| Seconds per task | `TBD` | `TBD` | `TBD` |

Per-task data: `bench/waa/results/FULL_RUN/tasks.csv` (placeholder path; one row per task with domain, id, score, category, steps, verb calls, tokens, seconds, final action, `fail_returned`, `trice_commit`), and `results.json` and `results.md` in the same folder.

## 5. Failure taxonomy

Empty until the full run. The categories the scorer uses: wrong final state, Trice reported not done, step cap exceeded, timed out, infeasible task not recognised, window activation refused, API error, environment failure, not run.

Illustrations from the **development set** (not full-run results):

- **Wrong final state, different reading of the request.** vs_code `276cc624` ("set the line length to 100"): Trice set `editor.rulers: [100]`; the evaluator wants `editor.wordWrapColumn: 100`. file_explorer `016c9a9d`: Trice listed full paths; the evaluator compares bare file names.
- **Wrong final state, selection range.** writer `0810415c`: the gold file double-spaces paragraphs 0, 1 and 2, where paragraph 1 is the empty spacer between the two text paragraphs. Trice formatted each text paragraph on its own and left the spacer single. The file was saved correctly, so this is neither the save step nor the evaluator.
- **Step cap and window activation.** writer `0a0faba3`: 61 atomic steps, stopped after 40 turns, with "Soffice could not be brought to the front" and an unknown key name (the last fixed in `40dfcc9`).
- **Evaluator does not recognise a correct state.** clock `02F10F89`: a 30-minute timer named "Wrap up" was running and Trice checked it; WAA's evaluator scored 0 in both runs.
- **Environment.** Calc `01b269ae` and `035f41ba` first ran before the LibreOffice warm-up was in the image and met its update window (score 0, then passed on re-run). chrome `06fe7178` first ran on Chrome 159 (debug port closed), then passed on Chrome for Testing 135.
- **Trice bug, fixed.** notepad `a7d4b6c5`: a trailing newline made an exact comparison fail (`4a297ed`).

## 6. Reproduction

`bench/waa/README.md` describes the harness and `bench/waa/local/run-local.sh` runs it on one PC. The image build is in `bench/waa/local/` and `bench/waa/patches/`. The Windows image itself cannot be shared (licence) and has to be built again.
