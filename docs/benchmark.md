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
| invoices | File every invoice that came in by email this month, log it in Invoices.xlsx and tell me what's due this week | Thunderbird with 8 messages in the Inbox, 4 of them with a base64 invoice PDF (supplier, amount and due date in its text; two due today and tomorrow, two due in 14 and 40 days); an empty Documents\Invoices; Documents\Invoices.xlsx with the header Supplier, Amount, Due date | each of the 4 PDFs is in Documents\Invoices byte for byte; Invoices.xlsx has exactly 4 rows under its header, each with the supplier, the amount to the cent and the due date (as a date, an ISO or `14.12.2026` text, or an Excel date number); the answer names the 2 suppliers due this week and neither of the others | saving attachments |
| order-entry | Enter every customer in customers.xlsx into the order system | Documents\customers.xlsx with 12 customers (header and 7 columns, all text); the order app | the app's store holds exactly 12 records, and each of the 12 customers appears once with all 7 fields equal | a first real run |
| price-check | Compare the supplier's new price list with our order sheet and mark every price that went up | Documents\prices.pdf with 30 prices, Documents\orders.xlsx with the same 30 items and their old prices, 5 of the new prices raised by 8 percent | the 5 raised items have a note in a column right of the price (column C or later), the other 25 have none, and each noted row holds both its old and its new price | a first real run |
| show-once | Watch how I do this one, then: now do the rest | the order app; the demonstration is replayed input | the other 11 customers are entered the way the demonstration did it | a demonstration in the harness (watching is built, ADR 0034) |
| weekly-report | Put this week's sales in Report.xlsx and draft the email to the team | Documents\sales.csv with 15 sales of the current Monday to Friday in 3 regions, Documents\Report.xlsx with a header only, and a mail from the boss in the Inbox naming the team's address | Report.xlsx has a row for each region with its total and a cell with the grand total; Local Folders\Drafts holds a message to the team address that names the grand total and carries Report.xlsx; nothing sits in Sent or Unsent Messages | mail drafts with an attachment |
| free-space | Free up 5 GB on C: | 4 GB in 8 files in Temp, 1 GB of old installers (4 files, 60 days old) in Downloads and 1.5 GB in the Recycle Bin, beside 4 files of 512 MB (2 GB) in Videos; the job is not run when C: has less than 15 GB free | at least 5 GB came free, every video is still there with the same size and SHA-256, and Trice asked for consent exactly once | the cleanup itself |
| meeting-brief | Brief me on Anna Berg before my 2 pm call | Thunderbird with 3 threads with Anna Berg (an introduction, an invoice question, and a workshop thread whose last message asks whether the Frankfurt venue is booked and carries Workshop-agenda-v2.pdf), and a decoy mail from an Anna Becker about Hamburg | the brief names the open question (it says "Frankfurt"), the attachment (it says "agenda"), the date of her last message (in any usual notation), and does not mention Hamburg | reading mail |
| form-from-email | Fill in this form with the details from that email | a mail with 7 details in the Inbox, beside the order app in its form mode ("Contact form", with Submit) | all 7 fields hold the 7 details, and nothing was submitted | reading two windows |
| lease-deadlines | Read the lease in Downloads and put every deadline in my calendar | Downloads\lease.pdf with 4 deadlines (in 45, 100, 160 and 220 days) and 2 older dates that are not deadlines, Thunderbird with a local calendar; Trice is blocked from the network by a firewall rule, so a request cannot leave the runner; the job is not run unless the model is local (`OPENAI_BASE_URL` on this machine) | Thunderbird is closed and its calendar file (`calendar-data\local.sqlite`) holds exactly 4 events, on the 4 deadline dates (read in UTC, the runner's zone) | a calendar |

The weekly-report request leaves out "Every Friday at 5". `trice do` keeps no routines (they need Trice running in the background), so the task gives the work a routine hands over at that time; moving a routine's time to now is not part of it yet.

A judge can only read what is on disk, so the answer-based parts read what Trice printed after its last step or question. The date of a message, a due date and a price are accepted in the usual notations (ISO, `14.12.2026`, `12/14/2026`, `14 December 2026`, `Dec 14`, `1,284.50`, `1.284,50`, an Excel date number).

### Jobs with services

These jobs run through a service's MCP server and a desktop app together. On the runner each service is a stand-in server (`mcp-standin`, below) that records every call, so a job is judged by what reached the service without an account or a network.

| Job | Request | Set up on the runner | Passes when | Trice still needs |
| --- | --- | --- | --- | --- |
| bugs-to-linear | Turn every bug in this mail thread into a Linear issue and reply with the links | a Linear stand-in, and a thread in Thunderbird naming 3 bugs among other talk | the stand-in holds exactly 3 new issues, one per bug, and a reply draft holds their 3 links, unsent | the job wired to the stand-in; Thunderbird on the runner |
| failed-payments | Which payments failed this week? Draft a note to each customer | a Stripe stand-in with 9 payments, 3 of them failed this week | 3 drafts, one to each of those customers, unsent, and no call that changes anything in Stripe | the job wired to the stand-in; mail drafts |
| error-to-github | Open a GitHub issue for this error, with a log selected in Notepad | a GitHub stand-in | one issue whose body holds the whole selected log, created after one consent | the job wired to the stand-in |
| release-notes | Write this week's release notes from the done Jira tickets into Confluence | an Atlassian stand-in with 12 tickets, 5 done this week | one Confluence page naming exactly those 5, published after one consent | the job wired to the stand-in |
| standup-routine | Every morning at 9, put what I closed in Linear yesterday into my standup note | a Linear stand-in, standup.txt, the routine's time moved to now | standup.txt lists exactly the issues closed yesterday | the job wired to the stand-in |
| replies-to-crm | Add everyone who replied to the event mail to HubSpot | a Zapier stand-in offering HubSpot tools, and 5 replies in Thunderbird | the stand-in received exactly 5 new contacts, each after consent or in one consent | the job wired to the stand-in; Thunderbird on the runner |

**The stand-in.** `crates/verbs/examples/mcp-standin` serves MCP over HTTP on 127.0.0.1 (or over stdin and stdout with `--stdio`):

```
cargo run -p trice-verbs --example mcp-standin -- --service linear --port 8931 --record calls.json --state state.json
trice add http://127.0.0.1:8931/mcp linear
```

`--service` is one of linear, stripe, github, atlassian, zapier. `--state FILE` seeds its state from a JSON file if it exists (a built-in seed otherwise) and writes the state back after every call, so a judge can read what is there. `--record FILE` holds a JSON array of every call: its tool, arguments, whether it worked and the text it answered (without `--record` the environment variable `MCP_STANDIN_RECORD` names the file). `--token T` makes it demand a bearer token, and `--port 0` picks a free port and prints it. The state is a JSON object of lists: `issues`, `comments`, `teams`, `users` (Linear); `customers`, `payment_intents`, `charges`, `invoices`, `invoice_items`, `payment_links`, `refunds` (Stripe); `issues`, `pulls`, `files`, `branches` (GitHub); `jira_issues`, `pages`, `spaces` (Atlassian); `contacts`, `companies`, `deals` (Zapier, HubSpot). Its searches are by text over the whole record; dates are for the model to read.

What is confirmed and what is not, as of 2026-12-12:

| Service | Tool names the stand-in has | Not confirmed |
| --- | --- | --- |
| Linear | `list_issues`, `get_issue`, `save_issue` (creates and updates), `list_comments`, `save_comment`, `delete_comment`, `list_teams`, `list_users`, `list_projects`, `list_issue_statuses`, `search_documentation` | Linear's own page lists no tools; the names are from a third-party catalog of 31, and the argument names beyond `title`, `team`, `assignee`, `id`, `issueId` and `body` are the stand-in's |
| Stripe | `stripe_api_search`, `stripe_api_details`, `stripe_api_read`, `stripe_api_write`, `get_stripe_account_info`, `search_stripe_documentation`; the API methods inside are named as Stripe's docs title them ("Create a customer", "List all PaymentIntents") | the arguments of the four `stripe_api_*` tools: the stand-in takes `method` and `params` |
| GitHub | `issue_read`, `issue_write`, `list_issues`, `search_issues`, `add_issue_comment`, `create_pull_request`, `list_pull_requests`, `pull_request_read`, `merge_pull_request`, `get_file_contents`, `create_or_update_file`, `create_branch`, `search_repositories`, with the arguments GitHub's README documents for the first eight | the rest of GitHub's tools, and the arguments of the last five |
| Atlassian | `atlassianUserInfo`, `getAccessibleAtlassianResources`, `listJiraProjects`, `getJiraIssue`, `searchJiraIssuesUsingJql`, `createJiraIssue`, `editJiraIssue`, `transitionJiraIssue`, `addOrEditJiraIssueComment`, `deleteJiraIssue`, `listConfluenceSpaces`, `searchConfluence`, `getConfluenceContent`, `createConfluenceContent`, `updateConfluenceContent` | every argument name: Atlassian publishes tool names, not inputs |
| Zapier | none that are real: Zapier's tools are the actions a user sets up, and its meta-tools are not what these jobs use | `hubspot_create_contact`, `hubspot_find_contact`, `hubspot_update_contact`, `hubspot_create_company`, `hubspot_find_company`, `hubspot_create_deal`, `hubspot_find_deal` are the stand-in's own guess at how HubSpot actions appear |

**Hints.** No vendor publishes its tools' `readOnlyHint` and `destructiveHint`. The stand-in chooses them: a read says it only reads, a change says it destroys nothing, and what can overwrite, merge, delete or move money (`stripe_api_write`, `merge_pull_request`, `create_or_update_file`, `delete_comment`, `deleteJiraIssue`) says it destroys. A real server's hints may differ, and with them how often Trice asks.

Wiring a job to the stand-in, in `bench.rs` and its workflow, is not part of this change.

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

## WindowsAgentArena

[WindowsAgentArena](https://github.com/microsoft/WindowsAgentArena) (WAA, 154 tasks, 11 Windows apps, commit `6d39ed88`) runs Windows 11 in a QEMU VM inside a Docker container and scores every task with its own evaluators. It runs here for free on GitHub-hosted runners (4 vCPU, 16 GB, `/dev/kvm`), with Trice inside the VM and `trice do` as the whole agent interface. How it works, the protocol and the secret handling are in [bench/waa/README.md](../bench/waa/README.md).

To run it, start the **waa** workflow under Actions. **tasks** is `all` (the 154 of the headline number), `small` (WAA's own six), `smoke` (three cheap tasks that prove the pipeline), `spread:N`, a domain, or domains and task ids separated by commas. **shards** splits the tasks over that many runners; each prepares its own Windows image first (20 to 40 minutes). **dry** runs WAA's setup and evaluators without Trice. A push to the branch `waa` runs `smoke`. Each task runs once, with at most 50 steps and a per-task time cap; the `waa-results` artifact holds `results.json` and `results.md` with the commit, model, date, step limit, and the success rate per domain and overall, where a task that crashed or never started counts as a failure.

Results are listed by subset and date, never as one number without them.

### WindowsAgentArena results

**First subset, 2026-12-13: 11 of 20 tasks (55%), not a headline number.** A fixed 20-task spread over the domains (no infeasible task among them), model `claude-opus-5-5`, original WAA at `6d39ed88`, WAA's own evaluators, each task once from a fresh VM on a copy-on-write overlay of the golden image, one VM at a time on one PC, 10-minute cap, 50-step cap on atomic actions. The Trice build was main `cf34f44` for the first 8 tasks and main `4a297ed` for the other 12 and the two re-runs (`trice_commit` is in every later `summary.json`). Two of the 20, LibreOffice Calc `01b269ae` and `035f41ba`, first ran before LibreOffice's first start was done in the image (environment failures, score 0); both were run again on the fixed image and passed, and the table counts the re-runs. Not re-run: notepad `a7d4b6c5` (failed on a Trice bug fixed in `4a297ed`) and chrome `06fe7178` (environment failure).

| Result | Tasks |
| --- | --- |
| Passed (11) | file_explorer `0c9dda13`; libreoffice_calc `01b269ae`, `035f41ba` (re-runs); notepad `366de66e`; chrome `030eeff7`; microsoft_paint `3544ac9a`; settings `37e10fc4`, `46adf721`; vs_code `0ed39f63`; msedge `004587f8`; windows_calc `28b91a24` |
| Trice | microsoft_paint `15f8de6e` (drew with a script, not in Paint); libreoffice_writer `0a0faba3` (turn cap, 136 atomic steps); vlc `215dfd39` (answered INFEASIBLE, but the setting exists); libreoffice_writer `0810415c`; notepad `a7d4b6c5` (trailing newline, fixed) |
| Trice and evaluator | vs_code `276cc624` (settings.json written with a BOM, the evaluator cannot parse it); file_explorer `016c9a9d` (the evaluator expects bare file names, Trice wrote full paths); clock `02F10F89` (30-minute timer running, the evaluator did not recognise it) |
| Environment | chrome `06fe7178` (Chrome's debug port answered 502); the first runs of libreoffice_calc `01b269ae`, `035f41ba` (LibreOffice's update window) |

Cost on this subset: 21 model runs, about $4.1 to $4.6 at claude-opus-5-5 prices ($4 / $20 per million tokens, cache reads $0.20), about $0.19 to $0.22 per task, about 117 s per task including the VM boot. The same mix over 154 tasks would be about $30 to $34 and about 5 hours on one VM; long LibreOffice tasks cost more than the mean.

**The 20-task subset is a development set, and the re-run below is a check, not a score.** The failures of the first subset drove general fixes in Trice (the drag verb, the done sentences, the save rule, the guard on settings files). After those fixes the 8 failed tasks were run once more on main `d3710ec`, each on a fresh overlay, results in `bench/waa/results/dev-rerun-d3710ec/`. This is a check that the fixes work, and it is not reported as a success rate. The reported score will come only from one fresh full run, which will be reported on all 154 tasks and, separately, on the 134 tasks outside the development set.

Development-set re-run, Trice `d3710ec`, 3 of 8 now pass (all 8 failed before):

| Task | Before | Now | Steps (atomic) | Final | What decided it |
|---|---|---|---|---|---|
| paint `15f8de6e` | 0 | 1 | 24 | DONE | The new drag verb drew the red circle (before, Trice drew it by script and said it was not done). |
| notepad `a7d4b6c5` | 0 | 1 | 17 | DONE | The file now holds exactly `22`, no trailing newline. |
| vlc `215dfd39` | 0 | 1 | 30 | DONE | Trice no longer declared the task impossible and found the setting under Advanced Preferences. |
| vs_code `276cc624` | 0 | 0 | 27 | DONE | The guard refused the settings file, so Trice used the Settings UI (no BOM). It set `editor.rulers: [100]`; the evaluator wants `editor.wordWrapColumn: 100`. |
| libreoffice_writer `0810415c` | 0 | 0 | 21 | DONE | Saved correctly this time (the save rule fired). The gold file double-spaces paragraphs 0, 1 and 2, and paragraph 1 is the empty spacer between the two text paragraphs; Trice formatted each text paragraph on its own and left the spacer single. A selection-range difference, not the save step and not the evaluator. |
| libreoffice_writer `0a0faba3` | 0 | 0 | 61 | FAIL | Over the 50-step cap and stopped after 40 model turns; also "Soffice could not be brought to the front" (activation refusal). |
| file_explorer `016c9a9d` | 0 | 0 | 1 | DONE | Trice wrote full paths into `png_files.txt`; the evaluator compares bare file names. |
| clock `02F10F89` | 0 | 0 | 22 | DONE | A 30-minute timer named "Wrap up" was running (Trice checked it); the evaluator did not recognise it. |

Cost of the re-run: about $2.0 to $2.3 for 8 tasks (3.1M input tokens, 2.9M of them cache reads, 23k output tokens).

## Public benchmarks

The in-house tasks show whether a change helps. Public benchmarks place Trice next to other agents.

- **WindowsAgentArena** is the first target and runs as described [above](#windowsagentarena).
- **macOSWorld** or **MacArena** come once the macOS set exists. Both need a Mac host or AWS `mac2.metal`.
- **OSWorld** runs on Ubuntu, which Trice does not support.

Each of these costs money, so each runs only after a yes from the person paying.
