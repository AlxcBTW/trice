<p align="center">
  <img src="docs/assets/island.svg" width="224" alt="The Trice Island: a small dark pill with sound bars">
</p>

<h1 align="center">Trice</h1>

<p align="center"><strong>The more you use it, the less you say.</strong></p>

<p align="center">
  Hold a key and say what you want. Trice does it on your Mac or PC, in the apps you already use,<br>
  and asks before anything you can't take back.
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#hand-over-the-whole-job">What it does</a> ·
  <a href="#why-trice">Why Trice</a> ·
  <a href="#roadmap-to-v010">Roadmap</a>
</p>

<p align="center">
  <a href="https://github.com/AlxcBTW/trice/actions/workflows/ci.yml"><img src="https://github.com/AlxcBTW/trice/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-161618" alt="Runs on macOS and Windows">
  <img src="https://img.shields.io/badge/built%20with-Rust-161618" alt="Built with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-161618" alt="Apache-2.0 license"></a>
</p>

> **Beta.** You can install Trice today, and it still has rough edges. It needs a Claude API key or a local model to act on what you say; dictation works without one. The program is not code-signed yet, so Windows SmartScreen or macOS Gatekeeper may warn you. [Install it below](#quick-start). `v0.1.0` ships when Trice can do every job in [Hand over the whole job](#hand-over-the-whole-job).

## Hand over the whole job

Hold a key, say the job, and go back to what you were doing. Trice works through it in your apps, your files and the services you add with `trice add`, and asks you before anything that leaves your computer or can't be taken back.

| You say | Trice |
| --- | --- |
| "File every invoice that came in by email this month, log it in Invoices.xlsx and tell me what's due this week" | Saves each PDF to your Invoices folder, adds supplier, amount and due date as a row, and names the ones due by Friday |
| "Turn every bug in this mail thread into a Linear issue and reply with the links" | Opens one issue per bug in Linear, asks before each goes out, and writes the reply with the links in your mail app |
| "Enter every customer in this sheet into our order system" | Types each row into the desktop app your company runs on, the one with no API, and checks every record it saved |
| "Which payments failed this week? Draft a note to each customer" | Looks the payments up in Stripe without asking, since that only reads, and leaves one draft per customer in your mail app |
| "Compare the supplier's new price list with our order sheet" | Reads the PDF and the spreadsheet side by side and marks every price that went up, with the old price beside it |
| "Watch how I do this one" | Follows along while you do it once, then does the next forty the same way |
| "Open a GitHub issue for this error", with the log selected | Files the issue with the log attached, once you have seen exactly what it will post |
| "Every Friday at 5, put this week's sales in the report and draft the email to the team" | Fills in the report and leaves the email ready for you to send |
| "Write this week's release notes from the done Jira tickets into Confluence" | Collects the tickets, drafts the page and shows it to you before it publishes |
| "Free up 20 GB on C:" | Shows what it would remove and how much each part frees, cleans up after your yes, and says what you got back |
| "Brief me on Anna before my 2 pm call" | Reads your last threads with her, what she sent and what is still open, and puts a one-page brief in front of you |
| "Every morning at 9, put what I closed in Linear yesterday into my standup note" | Runs as a routine and has the note ready before your standup |
| "Fill in this form with the details from that email" | Reads both windows and fills every field, then leaves Submit to you |
| "Add everyone who replied to the event mail to HubSpot" | Reads the replies in your mail app and adds each person through Zapier's server, which reaches the apps you connected there |
| "Read the lease in Downloads and put every deadline in my calendar" | Adds an event for each deadline. With a local model, the lease never leaves your computer |

Linear, GitHub, Stripe, Atlassian, Zapier, Notion, Sentry and Supabase are known by name, so `trice add linear` opens your browser to sign in; those that take an access token accept one too. The sign-in follows the MCP authorization specification and is tested against a stand-in authorization server, not yet against each service. Other services come in by address or, as a program on your computer, with `--command`.

Trice reads text, CSV, XLSX, PDF and Word files in your own folders and edits XLSX and CSV files and writes text, Markdown and Word files directly, keeping what a file held so one key puts it back.

Each job is a task in Trice's benchmark, judged by the files, rows and records it leaves behind on a clean Windows PC. [See where each one stands.](docs/benchmark.md#the-jobs-for-v010)

The small things work too: "next song", "dark mode", "translate this" with text selected. Tap the key and press Ctrl+Z to undo any of them.

## Why Trice

**Every app you have is already an integration.** Trice reads windows the way a screen reader does, through Windows UI Automation and macOS Accessibility, then clicks, types and presses keys. Spotify, Outlook, the admin tool your company built in 2009: if an app works with a screen reader, Trice can work it.

**It asks at the moment that matters.** Anything that sends, shares, buys or deletes waits for your yes, in plain words, with the exact command or the real numbers in front of you. Everything else just happens, and one key undoes it.

**It checks its own work.** After it acts, Trice looks at the app again in a separate conversation that never sees what the model claimed, and tells you whether the task is done. If something is missing, it tries once more, then shows you what is still open.

**It gets faster the more you use it.** Once the model has answered the same words with the same action in two different apps, Trice does it at once the next time, without the model and without a network. Undo it once and Trice asks the model again.

**Your computer, your model.** Use Claude, any OpenAI-compatible API, or a local model through Ollama. Speech recognition runs on your device, your history stays in a local file, and the code is open under Apache-2.0.

## Fast by design

| What | Time on an AMD Ryzen AI 9 365 laptop |
| --- | --- |
| 4.6 s of speech to text | 194 ms on a laptop CPU |
| 24 s of speech to text | 929 ms |
| Running a verb | about 40 µs, so the model is the only real wait |
| Idle | no measurable CPU; the speech model stays loaded so your first word is never late |

## Quick start

Paste one line into a terminal. It downloads the newest release (20 to 30 MB), checks its SHA-256 checksum, installs it for your user only and starts the setup. It needs no administrator rights.

**Windows** (64-bit), in PowerShell:

```powershell
irm https://raw.githubusercontent.com/AlxcBTW/trice/main/install.ps1 | iex
```

**macOS** (Apple silicon), in Terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/AlxcBTW/trice/main/install.sh | sh
```

Setup takes about 3 minutes and counts its steps:

1. **Speech model.** A one-time 670 MB download that stays on your computer. If you stop it, run `trice onboard` again; finished files are kept.
2. **Microphone.** You say a sentence and see what Trice heard. On macOS, allow the microphone and, under Accessibility, control of the computer.
3. **Hotkey.** Trice checks that **Ctrl+Shift+Space** is free. `trice config set TRICE_HOTKEY` changes it.
4. **Answers.** Pick a model: a Claude API key (kept in your system keychain), a local model through Ollama, or skip it and use dictation only.
5. **Start.** Trice runs in the background and starts when you log in. You finish with your first real gesture.

What to know before you install:

- **It is a beta.** Expect rough edges, and tell us what breaks in an [issue](https://github.com/AlxcBTW/trice/issues).
- **The program is not signed.** The checksum shows that the download is intact, not who made it. If Windows SmartScreen or macOS Gatekeeper stops it, you can allow it once; macOS keeps that under System Settings, Privacy & Security.
- **Acting needs a model.** Dictation runs on your device. Questions and jobs go to Claude, which needs an API key from [console.anthropic.com](https://console.anthropic.com), or to a local model that you run yourself.

`trice doctor` checks everything Trice needs and offers to fix what it can.

| Gesture | What happens |
| --- | --- |
| Hold **Ctrl+Shift+Space**, speak, let go | Trice says what it will do, then does it |
| Tap **Ctrl+Shift+Space**, type, press Enter | The same, typed |
| Tap, then **Ctrl+Z** (⌘Z on a Mac) | Undoes the last action, if nothing changed it since |
| **Esc** | Closes the panel |

### Build from source

To work on Trice, or if you prefer to build it yourself, you need Rust 1.97 or newer; on Windows, the MSVC toolchain.

```sh
rustup target add wasm32-wasip2
git clone https://github.com/AlxcBTW/trice
cd trice
cargo run --release -p trice
```

The first start runs the same setup as the installer.

### Choose how much Trice does on its own

| `TRICE_AUTONOMY` | Trice |
| --- | --- |
| `look` | changes nothing and tells you what it would do |
| `ask` (default) | asks before anything that reaches other people or can't be undone |
| `autopilot` | sends and shares on its own, and still asks before anything that can't be undone |

Set it with `trice config set TRICE_AUTONOMY ask`.

### Add services when you want them

Trice works the apps on your computer. A service such as Linear, GitHub or Notion can also come in from outside, through its remote MCP server:

```sh
trice add linear                      # opens your browser to sign in
trice add https://example.com/mcp     # any remote server, by address
trice add github --token              # an access token instead of the browser
trice add https://search.parallel.ai/mcp --header x-api-key   # a key the server takes in a header
```

`trice add` with a word it does not know lists the servers it knows: Linear, GitHub, Stripe, Atlassian, Zapier, Notion, Sentry and Supabase.

Servers you already use in Claude Code, Claude Desktop or Cursor come over in one step: `trice add --from claude` adds them all, and `trice add --from claude context7 exa` only those named (`--from cursor`, or the path of a settings file, work the same way). Their keys, whether in a header, in the address or in the environment, go to your system keychain and never into Trice's own file.

Each of the server's tools becomes a verb, such as `linear-create-issue`. Tools that say they only read run unasked; every other call first shows you the server, the tool and the exact arguments. Sign-ins and access tokens stay in your system keychain, and Trice renews a sign-in itself; when that stops working it tells you to run `trice add` again.

A program on your computer can be a server too:

```sh
trice add --command "npx -y @modelcontextprotocol/server-everything" demo
trice add --command "my-server --root D:\notes" notes --env REGION=eu --secret API_KEY
```

It runs with your rights, so Trice shows the exact command and asks once before adding it. It starts when a verb of it is first needed and stops when Trice quits or after ten idle minutes. Secret values are asked for without echo and kept in the keychain. See [ADR 0023](docs/adr/0023-remote-servers-are-optional-add-on-verbs.md) and [ADR 0028](docs/adr/0028-oauth-and-local-servers.md).

<details>
<summary><strong>All settings</strong></summary>

`trice config` shows every setting and `trice config set NAME [VALUE]` changes one. An environment variable of the same name overrides a saved setting.

| Setting | What it does |
| --- | --- |
| `ANTHROPIC_API_KEY` | Claude API key, kept in the keychain |
| `OPENAI_API_KEY` | key for OpenAI or a service with the same API, kept in the keychain |
| `OPENAI_BASE_URL` | address of such a service, such as Ollama at `http://localhost:11434/v1` |
| `TRICE_MODEL` | the model to ask; needed for OpenAI-style services |
| `TRICE_HOTKEY` | the gesture key, for example `ctrl+alt+space` |
| `TRICE_AUTONOMY` | `look`, `ask` or `autopilot`, as above |

</details>

<details>
<summary><strong>Command line</strong></summary>

| Command | What it does |
| --- | --- |
| `trice start`, `trice stop`, `trice status` | Control the background instance, which starts at login |
| `trice doctor [--fix]` | Checks the model, microphone, hotkey and background instance. In a terminal it offers to fix what it can; `--fix` does so without asking |
| `trice do "turn on dark mode"` | Does one request from a terminal or script; consent is asked there, and the command fails when the task was not done. In a terminal it shows what it is doing and ends with `Done in 12 s · 4 steps` or `Not done`; `--verbose` adds the tokens it used |
| `trice learned`, `trice learned forget N` | Lists the paths Trice learned from its own checked work, and forgets one |
| `trice routines` | Lists your routines and when each runs next |
| `trice report` | Summarises your local log: what Trice learned, how often its own check found the work done, how many tokens a request took, and where its time went |
| `trice add URL [NAME]`, `trice remove NAME` | Adds or removes a remote MCP server and its tools |
| `trice add --from claude [NAME ...]` | Adds the MCP servers you already use in Claude Code and Claude Desktop (or `--from cursor`) |
| `trice run` | Runs Trice in the terminal, for development |
| `trice transcribe <file.wav>` | Measures speech recognition on a recording |
| `trice uninstall` | Removes Trice from login |

</details>

## Roadmap to v0.1.0

- [x] Works any app a screen reader can read, on Windows and macOS
- [x] Runs shell commands, each one shown exactly and run only after your yes
- [x] Checks its own work, undoes with one key, learns your shortcuts
- [x] Takes your selected text along ("translate this", "reply to this")
- [x] Three autonomy presets: look, ask, autopilot
- [x] Every action reports what it changed, so long tasks need fewer model turns
- [x] Add-ons from remote MCP servers, behind the same consent
- [x] Routines: "every Friday at five, put this week's invoices in one folder"
- [x] Screen pictures for apps a screen reader can't see, on Windows
- [x] Paths learned from its own checked work, replayed without the model
- [x] Reads PDFs, spreadsheets and Word files, and edits spreadsheets directly, with totals as formulas that stay right when a number changes
- [x] Writes documents directly, such as a one-page brief
- [ ] Learns a job from watching you do it once
- [x] Browser sign-in for services that need it, such as Notion and Sentry (tested against a stand-in)
- [x] Services that run on your computer: local MCP servers, started and stopped by Trice
- [x] Several requests in one breath: "move my 3 pm, tell the team and mute Slack until 4"
- [ ] Every job in [Hand over the whole job](#hand-over-the-whole-job) passing in the benchmark
- [x] One-line install for Mac and Windows (beta)
- [ ] Public benchmark results for Trice with each major model

## How it works

Trice is one Rust binary with a small webview for the Island. Each capability is a **verb**: a sandboxed WebAssembly component that reaches your desktop and the web only through the permissions it declares, and that knows how to undo what it did. Trice asks for consent inside the verb, at the effect, never earlier. Every decision that is hard to reverse is written down in [`docs/adr`](docs/adr), and the project's vocabulary lives in [`CONTEXT.md`](CONTEXT.md).

<details>
<summary><strong>Repository layout</strong></summary>

| Path | Contents |
| --- | --- |
| `crates/core` | Domain rules shared by every part: episodes, the log, action classes, conventions, the check |
| `crates/voice` | Microphone capture and on-device speech recognition |
| `crates/desktop` | The operating system's side: reading and operating apps, the Island's surface, the shell, media |
| `crates/verbs` | The verb host and the verbs Trice ships with |
| `crates/app` | The desktop app: the gesture loop, the Island, answers and the command line |
| `docs/benchmark.md` | How Trice is measured with each model |

</details>

## Benchmarks

Every model gets measured the same way. A benchmark workflow gives Trice a fixed set of real tasks on a clean Windows desktop, from one-line edits up to the jobs above, and judges each one by what it left behind: the file, the row, the record, the setting. Public results on [WindowsAgentArena](https://github.com/microsoft/WindowsAgentArena) come with v0.1.0. See [docs/benchmark.md](docs/benchmark.md).

## Contributing

Trice is built in the open, and early contributors shape what it becomes. The verbs are WebAssembly components, so the build needs one extra target:

```sh
rustup target add wasm32-wasip2
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Set `TRICE_REPLAY_WAV` to a recording to drive the whole gesture without speaking. CI also drives real gestures on a Windows desktop: speech, questions, verbs, consent and undo in Notepad and the browser. Those tests press keys, so they run only where `TRICE_E2E_WAV` names a recording, never on a desktop someone is working at.

## License

[Apache-2.0](LICENSE).

The `weather` verb uses [Open-Meteo](https://open-meteo.com/) weather data and [GeoNames](https://www.geonames.org/) places under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); Open-Meteo's free API is for non-commercial use. The `exchange` verb uses the reference rates of [Frankfurter](https://frankfurter.dev/), free for any use, and Trice names it beside each converted amount.
