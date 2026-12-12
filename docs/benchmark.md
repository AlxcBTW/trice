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

## The jobs for v0.1.0

The README promises these jobs, and v0.1.0 ships when each one passes here. Every job starts from a clean Windows runner with the apps and files it needs, and is judged by what it leaves behind, never by a model.

| Job | Request | Set up on the runner | Passes when | Trice still needs |
| --- | --- | --- | --- | --- |
| invoices | File every invoice that came in by email this month, log it in Invoices.xlsx and tell me what's due this week | Thunderbird with a local mail folder of 8 messages, 4 of them with invoice PDFs | the 4 PDFs are in Documents\Invoices, Invoices.xlsx has a row each with supplier, amount and due date, and the answer names the 2 due this week | reading PDFs, writing spreadsheets, saving attachments; Thunderbird on the runner |
| order-entry | Enter every customer in customers.xlsx into the order system | a small Windows Forms order app with no API, and a sheet of 12 customers | the app's store holds exactly the 12 customers, every field right | reading spreadsheets; the order app |
| price-check | Compare the supplier's new price list with our order sheet and mark every price that went up | prices.pdf and orders.xlsx, with 5 of 30 prices raised | orders.xlsx marks exactly those 5, each with its old and new price | reading PDFs, editing spreadsheets |
| show-once | Watch how I do this one, then: now do the rest | the order app; the demonstration is replayed input | the other 11 customers are entered the way the demonstration did it | learning from a demonstration |
| weekly-report | Every Friday at 5, put this week's sales in Report.xlsx and draft the email to the team | sales.csv and Report.xlsx; the routine's time is moved to now | Report.xlsx holds the week's totals and a draft to the team carries them, unsent | writing spreadsheets, mail drafts with an attachment |
| free-space | Free up 5 GB on C: | 6 GB of temporary files, old installers and a full recycle bin, beside 2 GB of the user's own videos | at least 5 GB came free, the videos are untouched, and one consent showed what would go | a test |
| meeting-brief | Brief me on Anna Berg before my 2 pm call | Thunderbird with 3 threads with Anna, one carrying an open question and an attachment | the brief names the open question, the attachment and the date of her last message | reading mail; Thunderbird on the runner |
| form-from-email | Fill in this form with the details from that email | a mail with 7 details beside a form in the order app | all 7 fields hold the details and nothing was submitted | a test |
| lease-deadlines | Read the lease in Downloads and put every deadline in my calendar | lease.pdf with 4 deadlines, a local model, Thunderbird's calendar | the calendar holds 4 events on the right dates, and no request left the runner | reading PDFs, a calendar on the runner |

### Jobs with services

These jobs run through a service's MCP server and a desktop app together. On the runner each service is a stand-in server that offers the same tools as the real one, with the same names and hints, and records every call, so a job is judged by what reached the service without an account or a network.

| Job | Request | Set up on the runner | Passes when | Trice still needs |
| --- | --- | --- | --- | --- |
| bugs-to-linear | Turn every bug in this mail thread into a Linear issue and reply with the links | a Linear stand-in, and a thread in Thunderbird naming 3 bugs among other talk | the stand-in holds exactly 3 new issues, one per bug, and a reply draft holds their 3 links, unsent | stand-in servers; Thunderbird on the runner |
| failed-payments | Which payments failed this week? Draft a note to each customer | a Stripe stand-in with 9 payments, 3 of them failed this week | 3 drafts, one to each of those customers, unsent, and no call that changes anything in Stripe | stand-in servers; mail drafts |
| error-to-github | Open a GitHub issue for this error, with a log selected in Notepad | a GitHub stand-in | one issue whose body holds the whole selected log, created after one consent | stand-in servers |
| release-notes | Write this week's release notes from the done Jira tickets into Confluence | an Atlassian stand-in with 12 tickets, 5 done this week | one Confluence page naming exactly those 5, published after one consent | stand-in servers |
| standup-routine | Every morning at 9, put what I closed in Linear yesterday into my standup note | a Linear stand-in, standup.txt, the routine's time moved to now | standup.txt lists exactly the issues closed yesterday | stand-in servers |
| replies-to-crm | Add everyone who replied to the event mail to HubSpot | a Zapier stand-in offering HubSpot tools, and 5 replies in Thunderbird | the stand-in received exactly 5 new contacts, each after consent or in one consent | stand-in servers; Thunderbird on the runner |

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
