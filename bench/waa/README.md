# Trice on WindowsAgentArena

[WindowsAgentArena](https://github.com/microsoft/WindowsAgentArena) (WAA, 154 tasks, commit `6d39ed88`) runs a Windows 11 VM in QEMU inside a Docker container on a Linux host with `/dev/kvm`. A Flask server in the VM executes what an agent sends; WAA's own evaluators score each task from the state the PC is left in. This folder runs Trice on it, for free, on GitHub-hosted runners. The workflow is `.github/workflows/waa.yml`.

## How it plugs in

Trice works through UI Automation, so it runs inside the VM, in the logged-in desktop session. The WAA agent (`agent/agent.py`, installed as `mm_agents/trice/agent.py`) therefore does not choose actions. Its `predict()`:

1. uploads the task text, the model name and the API key as files through the VM server's `/setup/upload`;
2. starts `vm/run-trice.ps1` in the background through `/execute_windows`; the script runs `trice do "<task>"` with autonomy `ask` and a stdin full of `yes` lines (the in-house bench's setting: nobody can answer consent prompts), deletes the key file when Trice ends and writes `result.json`;
3. polls `/file` every 8 seconds for `result.json` (no request is held open for a task's length), then downloads Trice's output and episode log;
4. returns `DONE`, or `FAIL` (below).

`run_trice.py` replaces WAA's `run.py` and `lib_run_single.py` for this agent. It uses WAA's `DesktopEnv`, task configs and evaluators unchanged: `env.reset(task)`, the agent, `env.step(DONE|FAIL)`, `env.evaluate()`. Nothing in `agent/` reads the evaluator or the expected state.

Trice is built from the commit under test by the `build` job (`trice.zip`: `trice.exe`, `DirectML.dll`, the Visual C++ runtime DLLs) and uploaded into the VM per run, so a fix can be measured.

### What `FAIL` means

`FAIL` only when Trice says it did not do the task: its exit status is not zero (its own check found the task not done or unsure, the model gave up or failed, or the time cap ran out), or its final answer begins with `INFEASIBLE`. The request carries one added sentence asking for that word when the app, file or setting the task names does not exist; WAA's own agents are told the same in their prompts. Everything else is `DONE`, and the evaluator judges the state. Per task the summary also records `state_score_if_done`: what the evaluator says about the final state when Trice's "not done" is ignored. That is a diagnostic and never part of the score.

## The protocol every result follows

1. The original WAA, all 154 tasks of `test_all.json` for a headline number, scored by WAA's own evaluators. WAA-V2 is a separate board and is not used.
2. Every task runs once. There are no retries, no best-of-N and no selection of tasks. On this PC every task gets a freshly booted VM on a new copy-on-write overlay of the golden image, deleted afterwards (`local/run-local.sh`); the stock harness does not reset the VM between tasks and an earlier task's leftovers (open apps, LibreOffice's Document Recovery, files) would otherwise reach the next. On the GitHub runners the VM is shared by a shard's tasks and only WAA's own `env.reset` (it closes apps, cleans task files and sets the task up again) runs between them.
3. At most 50 steps per task, counted two ways, and both are always reported.
   - **Official**, as WAA counts: in WAA's `lib_run_single.py` one `agent.predict()` call, which may hold several actions, is one step. For Trice that is one model turn of its agent loop (`pace.turns` in the log). Trice caps those at 40, plus 8 for its own check (`TURNS` and `CHECK_TURNS` in `crates/app/src/answer.rs`); the `build` job fails if the two sum to more than 50. `score` in `results.json` uses this count.
   - **Strict**: every verb call is a step and every step a do-steps batch actually ran counts on its own (a rejected batch ran none). `score_strict` uses this count.

   Amendment, 2026-12-13, during the full run on `c418db8`: until then the harness enforced only the strict count while running (`step_limit_exceeded` and `score` in `summary.json`, which also counted a rejected batch's steps). `summarize.py` now computes both scores from the same artifacts, with WAA's evaluator score recorded for every task, so no task is rerun. The strict count was our choice before the run; the official one is the count the benchmark's own harness and the leaderboard entries use.
4. Nothing is tuned on the test tasks: no task-specific prompt or hint, no task text in Trice. Before every task `run-trice.ps1` empties Trice's data folder (log, learned conventions, grown verbs, settings, servers); only `compiled`, the compile cache of the built-in verbs, stays. General fixes to Trice from failure analysis are fine.
5. Evidence per task, uploaded as an artifact after a secret scan: `trice-log.jsonl` (the episode log, including its actions), `trice-out.txt`, `trice-err.txt`, WAA's `result.txt` and `summary.json` (evaluator score and cause), and `before.png` / `after.png` (screens from before Trice started and after it ended).
6. `results.json` and `results.md` hold the commit, model, date, step limit, number of tasks, and the success rate per domain and overall. A task that crashed or never started counts as a failure with its reason; the denominator is the selected list, not the tasks that reported.

## Harness choices that are not Trice, and are disclosed

- **The VM setup is patched where its downloads no longer work** (`patches/patch_setup.py`, the same for any agent): LibreOffice's pinned mirrors answer 404 (the Document Foundation's archive is used), Caddy's build API hangs (the official GitHub release, checksum checked), pywin32's `win32ui` needs the Visual C++ runtime (installed), and WAA's server and proxy windows run hidden so nothing can type into them. Found by others running WAA in 2026 and confirmed in this VM's own logs.
- **Windows runs without Hyper-V enlightenments** (`HV=N`) under Docker Desktop on this AMD PC: with them the guest froze in OOBE.
- **LibreOffice's first start is done once, in the golden image.** Its first start (profile creation, bundled extension sync, the "LibreOffice Update - please wait while we update your installation" window, and a one-time "Select an app to open this https link" prompt) took a few minutes and, left to each task, would block every LibreOffice task (43 of 154) for a reason that has nothing to do with the agent. It was run once on the golden image itself, headless and then with Calc, until a second start ended in seconds and Calc opened a file with no update window and no dialog; the update check is also switched off in the profile (`AutoCheckEnabled` false). The same image serves every task. Dialogs Trice meets during a task (Document Recovery after a kill, save-format prompts, firewall prompts) are not closed by the harness; they are Trice's to handle.
- **Chrome in the golden image is Chrome for Testing 135.0.7049.114.** Chrome 136 and later refuse `--remote-debugging-port` on the default profile, and WAA predates that: its task configs launch `google-chrome --remote-debugging-port=1337`, and 26 of 154 tasks (17 Chrome, 9 Edge) rely on the port; nine Chrome getters talk to it and sixteen read files in `%LOCALAPPDATA%\Google\Chrome\User Data`. The image shipped Chrome 159, where the port never opens (the 9222 forward returned 502). We replaced the files at the path WAA's `google-chrome` alias points to (`C:\Program Files\Google\Chrome\Application`) with Chrome for Testing 135.0.7049.114, which honours the flag on the default profile. We added the junction `%LOCALAPPDATA%\Google\Chrome for Testing` -> `%LOCALAPPDATA%\Google\Chrome` so the profile path the getters read resolves, and disabled Google Update (services, scheduled task, policy). The profile was left in its first-run state. Edge (122) is untouched.
- **VLC first run is done in the golden image.** A fresh VLC shows the modal "Privacy and Network Access Policy" dialog. We started VLC once and accepted it with its defaults (`vlcrc` now records `qt-privacy-ask=0`), then started it again to confirm there is no dialog. No other preference was changed. VLC may offer its own update again three days after that first run (`qt-updates-days=3`); if that prompt appears in a task it is Trice's to handle.
- **Environment failures of the first subset run.** The first 20-task subset ran on an image whose LibreOffice first start had not completed, so its libreoffice_calc tasks `01b269ae` and `035f41ba` met the update window in a fresh VM. Those two results are kept and labelled environment failures; the tasks were run again on the fixed image and both results are reported.
- **Trice build:** a local release build of `trice` from a recorded commit; every `summary.json` carries `trice_commit`. The first subset tasks ran a build of main `cf34f44`; later runs use 4a297ed or newer.
- **Infeasible tasks** (13 of 154) pass only when the agent answers `FAIL`. Trice returns `FAIL` only when its final words say the task cannot be done (see above); it is never the default. `summary.json` records `fail_returned` per task.
- **Scoring** is this folder's `summarize.py` over each task's `result.txt` from WAA's evaluators, which fails closed: a missing or unparseable result is 0. WAA's `show_result.py` is not used (it scores an unparseable `result.txt` as 1.0). A row whose model call failed (`api_error` in `summary.json`: an API error, rate limit or authentication failure) counts as a failure and is reported in its own line, so it is not read as the agent's mistake.
- **The step cap** is 50, under both counts of protocol point 3; `steps_official` and `steps_strict` per task are in `results.json` and `tasks.csv`.

## Secret hygiene

The repository and its artifacts are public. The key reaches the container only as an environment variable of `docker exec` (`-e ANTHROPIC_API_KEY`, no value on the command line), is sent to the VM as a file, is removed from the VM by `run-trice.ps1` right after Trice starts and again by the agent, and appears in no command text, URL or log line. Before upload, `scripts/check-secrets.sh` greps every evidence folder, in text and binary files, for `sk-ant` and for the key itself, and the job fails if it finds either. WAA's own `run.py` is not used: its launcher scripts echo the key into the log.

## Running it

Under Actions run **waa** with:

- **tasks**: `all`, `small` (WAA's `test_small.json`), `smoke` (three cheap tasks, to prove the pipeline), `spread:N` (N tasks spread over the domains, always the same), a domain such as `settings`, or domains and task ids separated by commas;
- **shards**: how many runners share the tasks. Each shard prepares its own Windows image (a Windows 11 Enterprise evaluation ISO from Microsoft and WAA's own setup, 20 to 40 minutes) before it runs tasks;
- **model**, **max_minutes** (per task, default 10) and **dry**, which does not start Trice and only runs WAA's setup and evaluators, giving the score of doing nothing.

The workflow runs only when started by hand; a push to `waa` does not start it. Tick **dry** for a dry run. The `summary` job writes the tables to the job summary and uploads `results.json` and `results.md` in the `waa-results` artifact.

### Running it on one PC

Docker Desktop (WSL2 backend) has no `/dev/kvm` by itself: `local/kvm.sh` loads the kernel's KVM modules into its VM (from WSL's `modules.vhd`; redo after each Docker Desktop restart). `local/Dockerfile` builds the slim client image `winarena-slim` (WAA's container with a CPU-only torch and the setup patch). The golden image is prepared once in the Docker volume `waa-storage` (`entry.sh --prepare-image true`, about 3 hours here) and never written again. `local/run-local.sh <selection> <name> [model] [max_minutes]` then runs the tasks as described in protocol point 2 and reads the key from the Windows user environment by name. It refuses to start a task with less than 22 GB free on C:.

### The full run (154 tasks), one command

Only after the user says yes. From the repository root, in Git Bash:

```
bash bench/waa/local/full-run.sh --go
```

Without `--go` the same command runs the preflight and builds, and starts nothing. It takes an optional main commit as its last argument (default: `origin/main`), and `WAA_WORK` (default `~/.trice-waa`) holds the build, the zip and the golden-image stamp. One-time setup: after the golden image was changed on purpose, run `full-run.sh --record-golden`.

Preflight, every item must pass before a paid task starts:

1. CI of that main commit is green (`gh run list --commit`).
2. Trice is built at exactly that commit: main's Rust sources are merged into this branch, compared with the commit's, and `cargo build --release -p trice` runs.
3. C: has at least 22 GB free (28 GB to build).
4. KVM is loaded (`local/kvm.sh`).
5. The golden image is untouched (size and mtime of `data.img` equal the recorded stamp) and no WAA container is running.
6. `ANTHROPIC_API_KEY` is set for the user. It is checked by name; the value is never printed.

The run goes through the 154 tasks of `test_all.json` in that fixed order, each on a fresh overlay of the golden image. It is resumable: if it stops, run the same command again and tasks that already have a `summary.json` are skipped, not paid for twice. Results go to `bench/waa/results/full-<commit>/`; `summary/` there holds `results.json`, `results.md` and `tasks.csv`. A hard stop at an estimated $60 (`MAX_SPEND_USD`, summed from the finished tasks' token counts at $4 / $0.20 / $20 per million input / cached / output tokens) ends the loop before the next task. Screenshots (`*.png`) stay on the PC and are not committed; the logs and summaries are.

`tasks.csv` has one row per task: `task_id`, `app`, `feasible`, `dev_set`, `score` (official count), `score_strict`, `steps_official`, `steps_strict`, `steps` (as the harness recorded it while running), `verb_calls`, `tokens_in`, `tokens_cached`, `tokens_out`, `cost_usd`, `seconds`, `final_action`, `fail_returned`, `api_error`, `activation_failure`, `trice_commit`. `results.json` and `results.md` add totals for all 154, for the 134 tasks outside the development set (`dev_set.txt`) and for feasible against infeasible tasks. `cost_usd` is an estimate: uncached input is billed at the plain input price.

## Layout

- `agent/agent.py`, `agent/run_trice.py`: the WAA agent and the runner (copied into WAA's `client/` folder)
- `vm/run-trice.ps1`: what runs in the VM
- `scripts/shard.sh`: builds the container image from WAA, prepares the golden image, boots the VM, runs the client
- `local/`: the local run (image, KVM loader, per-task driver); `patches/patch_setup.py`: the VM setup repairs
- `scripts/select_tasks.py`: task selection and sharding
- `scripts/summarize.py`: merges shards into `results.json`, `results.md` and `tasks.csv`; `dev_set.txt`: the 20 development-set ids
- `local/full-run.sh`: preflight and the full 154-task run
- `scripts/check-secrets.sh`: the secret scan
