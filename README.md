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
  <a href="https://github.com/AlxcBTW/trice/actions/workflows/ci.yml"><img src="https://github.com/AlxcBTW/trice/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-161618" alt="Runs on macOS and Windows">
  <img src="https://img.shields.io/badge/built%20with-Rust-161618" alt="Built with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-161618" alt="Apache-2.0 license"></a>
</p>

<p align="center">
  <a href="#what-you-can-say">What you can say</a> ·
  <a href="#why-trice">Why Trice</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#roadmap-to-v010">Roadmap</a>
</p>

> **v0.1.0 is close.** Trice is pre-release and changes every day. Star the repo and pick *Watch → Custom → Releases* to get the one-line installer for Mac and Windows the day it ships.

## What you can say

| You say | Trice does |
| --- | --- |
| "Play my playlist typaa on Spotify" | Opens Spotify, finds the playlist, starts it and tells you which song is playing |
| "Open YouTube, play a Fortnite video and skip the first two minutes" | Finds a video in your browser, plays it and jumps to 2:00 |
| "Translate this", with text selected | Shows the translation; Enter types it into your app |
| "Reply that I'll send the report on Friday" | Writes the reply where your cursor was |
| "Rename the photos in Holiday to Italy-2026 and a number" | Shows the exact PowerShell command and runs it once you say yes |
| "Empty the recycle bin" | Says how many items and how much space go for good, then waits for your yes |
| "Every weekday at 8, tell me what is in my calendar" | Keeps it as a routine and does it at 8 each weekday, as if you had asked, with the same questions before anything you can't take back |
| "A bit quieter", "next song", "dark mode" | Does it at once. Tap the key and press Ctrl+Z to undo |

Tap the key instead of holding it to type. While Trice works, the Island at the top of your screen says what it is about to do and shows every step.

## Why Trice

**Every app you have is already an integration.** Trice reads windows the way a screen reader does, through Windows UI Automation and macOS Accessibility, then clicks, types and presses keys. Spotify, Outlook, the admin tool your company built in 2009: if an app works with a screen reader, Trice can work it.

**It asks at the moment that matters.** Anything that sends, shares, buys or deletes waits for your yes, in plain words, with the exact command or the real numbers in front of you. Everything else just happens, and one key undoes it.

**It checks its own work.** After it acts, Trice looks at the app again in a separate conversation that never sees what the model claimed, and tells you whether the task is done. If something is missing, it tries once more, then shows you what is still open.

**It gets faster the more you use it.** Once the model has answered the same words with the same action in two different apps, Trice does it at once the next time, without the model and without a network. Undo it once and Trice asks the model again.

**Your computer, your model.** Use Claude, any OpenAI-compatible API, or a local model through Ollama. Speech recognition runs on your device, your history stays in a local file, and the code is open under Apache-2.0.

## Fast by design

| | |
| --- | --- |
| 4.6 s of speech to text | 194 ms on a laptop CPU |
| 24 s of speech to text | 929 ms |
| Running a verb | about 40 µs, so the model is the only real wait |
| Idle | no measurable CPU; the speech model stays loaded so your first word is never late |

Measured on an AMD Ryzen AI 9 365 laptop.

## Quick start

Trice runs from source today. The one-line installer comes with v0.1.0.

```sh
rustup target add wasm32-wasip2
git clone https://github.com/AlxcBTW/trice
cd trice
cargo run --release -p trice
```

You need Rust 1.97 or newer; on Windows, the MSVC toolchain. The first start sets everything up: it downloads the on-device speech model (670 MB), tests your microphone, asks for a Claude API key, which it keeps in your system keychain, and starts Trice at login. On macOS, allow Trice to use the microphone and, under Accessibility, to control the computer.

| Gesture | What happens |
| --- | --- |
| Hold **Ctrl+Shift+Space**, speak, let go | Trice says what it will do, then does it |
| Tap **Ctrl+Shift+Space**, type, press Enter | The same, typed |
| Tap, then **Ctrl+Z** (⌘Z on a Mac) | Undoes the last action, if nothing changed it since |
| **Esc** | Closes the panel |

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
trice add https://mcp.linear.app/mcp
```

Each of the server's tools becomes a verb, such as `linear-create-issue`. Tools that say they only read run unasked; every other call first shows you the server, the tool and the exact arguments. Access tokens stay in your system keychain. Servers that need a browser sign-in (OAuth) come later; see [ADR 0023](docs/adr/0023-remote-servers-are-optional-add-on-verbs.md).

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
| `trice doctor [--fix]` | Checks the model, microphone, hotkey and background instance, and repairs what it can |
| `trice do "turn on dark mode"` | Does one request from a terminal or script; consent is asked there, and the command fails when the task was not done |
| `trice learned`, `trice learned forget N` | Lists the paths Trice learned from its own checked work, and forgets one |
| `trice routines` | Lists your routines and when each runs next |
| `trice report` | Summarises your local log: what Trice learned, how often its own check found the work done, how many tokens a request took, and where its time went |
| `trice add URL [NAME]`, `trice remove NAME` | Adds or removes a remote MCP server and its tools |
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
- [ ] Screen pictures as a fallback for apps a screen reader can't see
- [ ] Multi-step tasks learned from your verified runs, replayed without the model
- [ ] One-line install for Mac and Windows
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

Every model gets measured the same way. A benchmark workflow gives Trice a fixed set of real tasks on a Windows desktop and judges each one by what it left behind: the file, the text, the setting. Public results on [WindowsAgentArena](https://github.com/microsoft/WindowsAgentArena) come with v0.1.0. See [docs/benchmark.md](docs/benchmark.md).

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
