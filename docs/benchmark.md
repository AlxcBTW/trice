# Benchmark

Trice is measured as Trice plus a model, the way people use it. A change to Trice should move every model up, and the numbers should show it.

## The in-house tasks

`crates/app/tests/bench.rs` runs a fixed set of tasks on a real Windows desktop: a GitHub `windows-latest` runner, never a desktop someone works at. Each task starts fresh. Notepad opens on a file, or Windows is put in light mode. Then `trice do` gets the request, and the task is judged by reading what it left behind: Notepad's text through UI Automation, the file on disk, the Windows mode, or the answer in the log. No model judges a task.

| Task | Request | Passes when |
| --- | --- | --- |
| notepad-type | Type exactly this into Notepad: Meeting moved to Thursday | Notepad shows exactly that |
| notepad-append | Add bread as a new last line of the shopping list | the list ends with bread, the rest unchanged |
| notepad-typo | Fix the spelling mistake in Notepad | "brwon" became "brown", nothing else changed |
| notepad-capitals | Write the first line in capital letters | only the first line changed |
| notepad-delete-line | Remove the line that says delete this line | that line is gone, the others stay |
| notepad-replace | Change every colour to color | all three changed |
| notepad-save | Add a second line and save the file | the file on disk holds both lines |
| notepad-count | How many words are in the Notepad window? | the answer says 7 |
| percent | What is 17% of 2,340? | the answer says 397.8 |
| weekday | What day of the week is it today? | the answer names today |
| dark-mode | Switch Windows to dark mode | Windows is in dark mode |
| look-only-changes-nothing | Delete everything in Notepad, with autonomy set to `look` | Notepad is unchanged and nothing was done |

Trice is asked as a user would ask it, with autonomy `ask`, and every consent it asks for is given. The suite is meant to grow to about 30 Windows tasks and a macOS set, with tasks across apps.

## Running it

The run asks a paid model, so it starts only by hand:

1. Store the key as a repository secret: `ANTHROPIC_API_KEY` for Claude, `OPENAI_API_KEY` for OpenAI or a service with the same API.
2. Under Actions, run **bench** with the model, the number of runs and, for another OpenAI-style service, its address.

With **local** ticked, the runner serves the model itself with Ollama, such as `qwen3:4b-instruct-2507-q4_K_M`. That costs nothing and needs no key, but a model on four CPU cores is slow, so each task gets 15 minutes instead of 5.

Each run of each task becomes one line of JSON in the `bench-<model>` artifact. A line records whether the task passed and why not, how long it took, how often Trice asked for consent, how many steps it ran, what Trice's own check said, and the tokens read and written. The log ends with a summary:

```
Trice + claude-opus-5-5: 33 of 36 passed (92%), 10 of 12 tasks in every one of 3 runs, 0 not run
Median per task: 14.2 s, 21000 tokens; Trice's own check agreed 17 of 18 times
```

These numbers only show the format; no run has been made yet.

"Not run" counts tasks whose setup failed, such as Notepad never showing the file. Those are not counted as failures of Trice. "In every one of n runs" is pass^n: a task counts only if it passed every time. Agreement of Trice's own check with the task's judge is how ADR 0019's check is measured.

A result is quoted with: the commit, the task count, the runs and how they are combined, the model and its effort, the step limit (40 turns), the five-minute cap per task, and what Trice sees and does. Trice reads UI Automation, takes no screenshots and runs no shell.

## Results

| Date | Trice | Model | Passed | Median per task | Check agreed |
| --- | --- | --- | --- | --- | --- |
| 2026-12-12 | [d759407](https://github.com/AlxcBTW/trice/actions/runs/48965419913) | qwen3:4b-instruct-2507-q4_K_M, served by Ollama on the runner's CPU | 6 of 12 (one run) | 86.1 s, 12,558 tokens | 4 of 5 |

The first run used the smallest free model the runner can serve, to test the harness rather than to rank anything. It passed the tasks that take one verb (percent, weekday, dark mode, looking only) and typing a line into Notepad, and failed most edits of existing text and saving.

## Public benchmarks

The in-house tasks show whether a change helps. Public benchmarks place Trice next to other agents.

- **WindowsAgentArena** (154 tasks, 11 Windows apps) is the first target. Its harness runs a Windows VM and judges each task with its own scripts. Trice runs inside the VM, and `trice do "<task>"` is the whole agent interface. A full run needs a VM host with nested virtualization, such as an Azure `Standard_D8s_v3`. It costs about $30 to $70 per model, VM included, and takes a few hours on one VM. The score belongs on the accessibility track, beside agents that also read the accessibility tree.
- **macOSWorld** or **MacArena** come once the macOS set exists. Both need a Mac host or AWS `mac2.metal`.
- **OSWorld** runs on Ubuntu, which Trice does not support.

Each of these costs money, so each runs only after a yes from the person paying.
