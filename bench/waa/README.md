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
2. Every task runs once. There are no retries, no best-of-N and no selection of tasks. WAA resets the desktop for each task (`env.reset`: it closes apps, cleans task files and sets the task up again) in the VM started from the golden image of this run.
3. At most 50 steps per task. A step is a model turn of Trice's agent loop, including the turns of its own check. Trice caps those at 40 plus 8 (`TURNS` and `CHECK_TURNS` in `crates/app/src/answer.rs`); the `build` job fails if the two sum to more than 50. The harness also counts every action Trice logged for the task and scores the task 0 if there are more than 50 (`step_limit_exceeded`). A batch of UI steps run from one model turn counts as the actions it holds, so the count is the stricter of the two.
4. Nothing is tuned on the test tasks: no task-specific prompt or hint, no task text in Trice. Before every task `run-trice.ps1` empties Trice's data folder (log, learned conventions, grown verbs, settings, servers); only `compiled`, the compile cache of the built-in verbs, stays. General fixes to Trice from failure analysis are fine.
5. Evidence per task, uploaded as an artifact after a secret scan: `trice-log.jsonl` (the episode log, including its actions), `trice-out.txt`, `trice-err.txt`, WAA's `result.txt` and `summary.json` (evaluator score and cause), and `before.png` / `after.png` (screens from before Trice started and after it ended).
6. `results.json` and `results.md` hold the commit, model, date, step limit, number of tasks, and the success rate per domain and overall. A task that crashed or never started counts as a failure with its reason; the denominator is the selected list, not the tasks that reported.

## Secret hygiene

The repository and its artifacts are public. The key reaches the container only as an environment variable of `docker exec` (`-e ANTHROPIC_API_KEY`, no value on the command line), is sent to the VM as a file, is removed from the VM by `run-trice.ps1` right after Trice starts and again by the agent, and appears in no command text, URL or log line. Before upload, `scripts/check-secrets.sh` greps every evidence folder, in text and binary files, for `sk-ant` and for the key itself, and the job fails if it finds either. WAA's own `run.py` is not used: its launcher scripts echo the key into the log.

## Running it

Under Actions run **waa** with:

- **tasks**: `all`, `small` (WAA's `test_small.json`), `smoke` (three cheap tasks, to prove the pipeline), `spread:N` (N tasks spread over the domains, always the same), a domain such as `settings`, or domains and task ids separated by commas;
- **shards**: how many runners share the tasks. Each shard prepares its own Windows image (a Windows 11 Enterprise evaluation ISO from Microsoft and WAA's own setup, 20 to 40 minutes) before it runs tasks;
- **model**, **max_minutes** (per task, default 10) and **dry**, which does not start Trice and only runs WAA's setup and evaluators, giving the score of doing nothing.

A push to the branch `waa` runs `smoke`; `[dry]` in the commit message makes it a dry run. The `summary` job writes the tables to the job summary and uploads `results.json` and `results.md` in the `waa-results` artifact.

## Layout

- `agent/agent.py`, `agent/run_trice.py`: the WAA agent and the runner (copied into WAA's `client/` folder)
- `vm/run-trice.ps1`: what runs in the VM
- `scripts/shard.sh`: builds the container image from WAA, prepares the golden image, boots the VM, runs the client
- `scripts/select_tasks.py`: task selection and sharding
- `scripts/summarize.py`: merges shards into `results.json` and `results.md`
- `scripts/check-secrets.sh`: the secret scan
