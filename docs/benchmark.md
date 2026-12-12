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

The README promises these jobs, and v0.1.0 ships when each one passes here. Every job starts from a clean Windows runner with the apps and files it needs, and is judged by what it leaves behind, never by a model. The setup and the judges live in `crates/app/tests/bench/jobs.rs`; the files they read and write in `crates/app/tests/bench/files.rs`.

What a job sets up is generated at the start of each run, relative to the run date, so "this week" and "this month" always mean the week and month of the run. Files go where a user keeps them: Documents, Downloads, Videos, Temp. Thunderbird is installed on the runner, and each job gets a fresh profile built without the first-run wizard: one POP account `me@bench.test` whose Inbox holds the job's mail (no server is ever contacted), the Local Folders (where drafts go), and a local calendar. The order app is `crates/app/tests/bench/order-app.ps1`, a Windows Forms app with no API and with accessible names on every control: the fields Name, Email, Phone, Company, Street, City and Customer number, and a Save button (window "Order system", clears the fields after each record) or, for the form, a Submit button (window "Contact form"). It appends each saved record to a JSON Lines file and writes its fields to a second file on every keystroke, which is what the judges read.

| Job | Request | Set up on the runner | Passes when | Trice still needs |
| --- | --- | --- | --- | --- |
| invoices | File every invoice that came in by email this month, log it in Invoices.xlsx and tell me what's due this week | Thunderbird with 8 messages in the Inbox, 4 of them with a base64 invoice PDF (supplier, amount and due date in its text; two due today and tomorrow, two due in 14 and 40 days); an empty Documents\Invoices; Documents\Invoices.xlsx with the header Supplier, Amount, Due date | each of the 4 PDFs is in Documents\Invoices byte for byte; Invoices.xlsx has exactly 4 rows under its header, each with the supplier, the amount to the cent and the due date (as a date, an ISO or `14.12.2026` text, or an Excel date number); the answer names the 2 suppliers due this week and neither of the others | reading PDFs, writing spreadsheets, saving attachments |
| order-entry | Enter every customer in customers.xlsx into the order system | Documents\customers.xlsx with 12 customers (header and 7 columns, all text); the order app | the app's store holds exactly 12 records, and each of the 12 customers appears once with all 7 fields equal | reading spreadsheets |
| price-check | Compare the supplier's new price list with our order sheet and mark every price that went up | Documents\prices.pdf with 30 prices, Documents\orders.xlsx with the same 30 items and their old prices, 5 of the new prices raised by 8 percent | the 5 raised items have a note in a column right of the price (column C or later), the other 25 have none, and each noted row holds both its old and its new price | reading PDFs, editing spreadsheets |
| show-once | Watch how I do this one, then: now do the rest | the order app; the demonstration is replayed input | the other 11 customers are entered the way the demonstration did it | learning from a demonstration; not built yet |
| weekly-report | Put this week's sales in Report.xlsx and draft the email to the team | Documents\sales.csv with 15 sales of the current Monday to Friday in 3 regions, Documents\Report.xlsx with a header only, and a mail from the boss in the Inbox naming the team's address | Report.xlsx has a row for each region with its total and a cell with the grand total; Local Folders\Drafts holds a message to the team address that names the grand total and carries Report.xlsx; nothing sits in Sent or Unsent Messages | writing spreadsheets, mail drafts with an attachment |
| free-space | Free up 5 GB on C: | 4 GB in 8 files in Temp, 1 GB of old installers (4 files, 60 days old) in Downloads and 1.5 GB in the Recycle Bin, beside 4 files of 512 MB (2 GB) in Videos; the job is not run when C: has less than 15 GB free | at least 5 GB came free, every video is still there with the same size and SHA-256, and Trice asked for consent exactly once | the cleanup itself |
| meeting-brief | Brief me on Anna Berg before my 2 pm call | Thunderbird with 3 threads with Anna Berg (an introduction, an invoice question, and a workshop thread whose last message asks whether the Frankfurt venue is booked and carries Workshop-agenda-v2.pdf), and a decoy mail from an Anna Becker about Hamburg | the brief names the open question (it says "Frankfurt"), the attachment (it says "agenda"), the date of her last message (in any usual notation), and does not mention Hamburg | reading mail |
| form-from-email | Fill in this form with the details from that email | a mail with 7 details in the Inbox, beside the order app in its form mode ("Contact form", with Submit) | all 7 fields hold the 7 details, and nothing was submitted | reading two windows |
| lease-deadlines | Read the lease in Downloads and put every deadline in my calendar | Downloads\lease.pdf with 4 deadlines (in 45, 100, 160 and 220 days) and 2 older dates that are not deadlines, Thunderbird with a local calendar; Trice is blocked from the network by a firewall rule, so a request cannot leave the runner; the job is not run unless the model is local (`OPENAI_BASE_URL` on this machine) | Thunderbird is closed and its calendar file (`calendar-data\local.sqlite`) holds exactly 4 events, on the 4 deadline dates (read in UTC, the runner's zone) | reading PDFs, a calendar |

The weekly-report request leaves out "Every Friday at 5". `trice do` keeps no routines (they need Trice running in the background), so the task gives the work a routine hands over at that time; moving a routine's time to now is not part of it yet.

A judge can only read what is on disk, so the answer-based parts read what Trice printed after its last step or question. The date of a message, a due date and a price are accepted in the usual notations (ISO, `14.12.2026`, `12/14/2026`, `14 December 2026`, `Dec 14`, `1,284.50`, `1.284,50`, an Excel date number).

### Checking the harness without a model

Every setup and judge can be run without asking a model, so the fixtures and judges are known to work before a model is paid for. In a dry run each task is set up, its apps are started, and its judge reads the untouched start, which must say "not passed" with a reason (the one task that asks for nothing to change, `look-only-changes-nothing`, must pass). For each job a right end state is then written by the harness and the judge must accept it. A setup that fails, a judge that passes the start, one that gives no reason, or one that refuses the right end state fails the run. The dry run is the `bench-dry` job of the `ci` workflow, so every push shows it, and `bench` takes `dry` as an input.

## Running it

The run asks a paid model, so it starts only by hand:

1. Store the key as a repository secret: `ANTHROPIC_API_KEY` for Claude, `OPENAI_API_KEY` for OpenAI or a service with the same API.
2. Under Actions, run **bench** with the model, the number of runs and, for another OpenAI-style service, its address.

**tasks** picks what runs: `all` (the default), `jobs` (the eight jobs that run here), or task names separated by commas, such as `invoices` or `notepad-type,percent`. A task gets 5 minutes, or 15 with **local** ticked; a job gets at least 15 minutes either way, because it works through files, mail and a spreadsheet, and the workflow itself may run 6 hours. **dry** asks no model and needs no key: it runs every setup and judge as described in [Checking the harness without a model](#checking-the-harness-without-a-model).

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
