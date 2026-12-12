# Trice

**The more you use it, the less you say.**

Open-source personal AI for Mac and Windows. Hold a key and say what you want, or tap it and type: Trice says what it will do, then does it on your computer.

> Pre-alpha: Trice runs from source. It writes where you are working, answers questions about the app you're in, opens websites, apps and your folders, plays, pauses and skips music, sets the volume, switches to dark mode, drafts mail, keeps reminders, looks up the weather, exchange rates and the time elsewhere and, once you say yes, empties the trash. Trice is a working name.

## Principles

- **One gesture, no windows.** The interface is a small island at the top of the screen. Speaking, typing, context and answers all happen there. There is no chat history and there are no modes.
- **Conventions earn their place.** Trice learns shorter ways to ask for what you do often. Each convention is replayed against your past episodes, kept only while it saves effort, and expires.
- **Small verbs.** Each capability is a sandboxed verb. It carries its own permissions and, when its effect needs undoing, an inverse that undoes it.
- **Local first.** Speech recognition runs on the device. You choose the model: a local one, your own API key, or your own subscription where the provider allows it.

## Layout

| Path | Contents |
| --- | --- |
| `crates/core` | Domain rules shared by every shell and verb host: episodes, the log, action classes |
| `crates/voice` | Microphone capture during a gesture and on-device speech recognition |
| `crates/desktop` | What the operating system must do for Trice: which app has focus, a surface that never steals it, opening links and apps |
| `crates/verbs` | Runs verbs, WebAssembly components that reach the desktop and the web only through the permissions they declare, and the verbs Trice ships with |
| `crates/app` | The desktop app: the gesture loop, the Island, answers and the command line |
| `CONTEXT.md` | The project's vocabulary |
| `docs/adr` | Decisions that are hard to reverse, and why we made them |
| `docs/benchmark.md` | How Trice is measured with each model, on its own tasks and on public benchmarks |

## Try it

Requires Rust 1.97 or newer. On Windows, use the MSVC toolchain, because ONNX Runtime has no GNU build.

```sh
cargo run --release -p trice
```

The first start sets Trice up: it downloads the speech model (670 MB), listens to your microphone once, checks the key and starts Trice at login. Then:

- **Say it:** hold Ctrl+Shift+Space, say what you want, and let go. Trice says what it will do, then the Island shows each step as it happens: "open Spotify", "open the Rust docs", "a bit quieter", "next song" or "mail Anna that I'm running late"; a mail opens as a draft in your mail app for you to send.
- **Type it:** tap Ctrl+Shift+Space, type, and press Enter. An answer in words goes into the app you came from with another Enter; Esc closes.
- **Write:** say or type what should appear where your cursor was, such as "reply that I'll send it on Friday" or "write: see you at three". Trice goes back to that app and types it. If the app drops the text, as one running as administrator does, Trice notices and puts it on the clipboard for you to paste.
- **Work in any app:** "search Spotify for lofi and play the first one", "put Anna in the To field". Trice reads the app's window the way a screen reader does, then clicks, types and presses keys there. Clicks and keys that may send, share, buy or delete something wait for your yes. Trice never types passwords.
- **Commands:** "rename the photos in Holiday to Italy-2026 and a number", "how much space is left on C:?" Work that no window shows Trice does in the computer's own shell, PowerShell or zsh. Every command waits for your yes, and the Island shows it exactly as it will run.
- **Checked:** after it clicked, typed or pressed keys, Trice looks at the app again with a second conversation that never sees what the model claimed, and says whether the task is done. It finishes what is missing once, and a result that still falls short stays on the Island with what is missing.
- **Undo and more:** Not what you meant? Tap the key and press Ctrl+Z, or ⌘Z on a Mac: the volume, the mode, the music or the reminder goes back to how it was, unless it changed since. "Remind me at 3 to call Anna" comes back on the Island at 3 and stays until your next gesture. What cannot be undone waits for your yes: "empty my recycle bin" first shows how many items and how much space will be deleted for good. Ask "will it rain in Hamburg tomorrow?" or "what are 80 dollars in euros?" and a verb looks it up, so the answer stays in the panel with its source below.
- **Teach:** once the model has answered the same ask with the same action in two apps, such as "next song", Trice does it at once the next time, without the model and without a network. Undo it once, and Trice asks the model again. Trice also notes whether you keep, edit or remove text it typed. `trice report` lists what it learned.

Every gesture needs a model. Onboarding asks for a Claude API key and keeps it in the system keychain; Trice then asks Claude Opus 5.5. `trice config` shows every setting, and `trice config set NAME [VALUE]` changes one:

| Setting | What it does |
| --- | --- |
| `ANTHROPIC_API_KEY` | Claude API key, kept in the keychain |
| `OPENAI_API_KEY` | key for OpenAI or a service with the same API, kept in the keychain |
| `OPENAI_BASE_URL` | address of such a service, such as Ollama at `http://localhost:11434/v1` |
| `TRICE_MODEL` | the model to ask; needed for OpenAI-style services |
| `TRICE_HOTKEY` | the gesture key, for example `ctrl+alt+space` |
| `TRICE_AUTONOMY` | how much Trice does on its own: `look` changes nothing and says what it would do, `ask` (the default) asks before anything that reaches other people or cannot be undone, `autopilot` sends and shares on its own and still asks before what cannot be undone |

An environment variable of the same name overrides a saved setting. On macOS, allow Trice to use the microphone and, under Accessibility, to control the computer.

Trice then runs in the background and starts when you log in. `trice stop`, `trice start` and `trice status` control it, and `trice uninstall` removes it from login. `trice doctor` checks the model, the microphone, the hotkey, the answer service and the background instance, and says how to fix what fails; `trice doctor --fix` repairs what it can. `trice run` runs Trice in the terminal instead, for development. `trice do "turn on dark mode"` does one request from a terminal or a script: the steps print as they happen, consent is asked there, and the command fails when the task was not done. Every gesture is written to a local log, and so is what you did with its text: at your next press in the same field, Trice reads that field once and notes whether you kept, edited or removed it. `trice report` summarises the log, with how often Trice found its own work done and how many tokens a request took, and `trice transcribe <file.wav>` measures recognition speed on a recording.

### Adding a server

Trice operates the apps already on your computer. A service such as Linear, GitHub or Notion comes in from outside, when you add its remote MCP server:

```
trice add https://mcp.linear.app/mcp
```

Trice asks for an access token if the server takes one, typed unseen and kept in the system keychain, then lists the server's tools. Each becomes a verb named after the server, such as `linear-create-issue`. A tool that says it only reads runs when the model calls it; any other asks first, showing the server, the tool and the arguments exactly as they will be sent. The server's own descriptions reach the model quoted and marked as the server's. `trice config` lists your servers and `trice remove NAME` removes one with its token. Servers that need a browser sign-in (OAuth) do not work yet; use a personal access token where the service offers one. [ADR 0023](docs/adr/0023-remote-servers-are-optional-add-on-verbs.md) has the reasons.

## Speed

Transcription time on an AMD Ryzen AI 9 365 laptop CPU, with the model loaded:

| Recording | Time |
| --- | --- |
| 4.6 s, English | 194 ms |
| 7.6 s, German | 314 ms |
| 24 s, English | 929 ms |

End to end, the 4.6 s recording was typed into a text field 231 ms after the key came up.

In the background, once the model has loaded (about 3 s after start), Trice uses no measurable CPU and its webview 0.4 % of one core. They hold about 840 MB of their own memory: 700 MB is the speech model, which stays loaded so the first word is never late, and 140 MB the webview. A dictation needs at most about 600 MB of working memory on top, however long it runs, and gives it back when it is done: speech over 30 s is recognised in pieces, so five minutes take 8 s. Learning conventions from 5 000 episodes takes 14 ms, and judging what the user did with inserted text in a 40 000-word document takes at most 71 ms, off the gesture's path.

At start, Trice compiles its thirteen verbs side by side in 0.2 s; compiled one after the other, six of them took 0.53 s. Running a verb, from its input to its report, takes about 40 µs, so what a verb costs an answer is the model's turn, not the verb.

## Develop

Verbs are WebAssembly components, so the build needs one more target:

```sh
rustup target add wasm32-wasip2
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

To drive the whole gesture without speaking, set `TRICE_REPLAY_WAV` to a recording: Trice then uses it in place of the microphone.

CI also runs the gestures on a Windows desktop: dictation into Notepad with an edit that comes back as a reaction, a question whose answer, streamed by a stand-in model, goes into Notepad, and a request the stand-in model carries out by opening a page in the browser. Those tests press keys and take the foreground, so they run only where `TRICE_E2E_WAV` names a recording, never on a desktop someone is working at.

The benchmark runs Trice with a real model on a fixed set of tasks on a Windows runner and judges each task by what it left behind. It is started by hand, because it asks a paid model, or serves a free one on the runner with Ollama; see [docs/benchmark.md](docs/benchmark.md).

## License

Apache-2.0. The license choice is still a proposal; see [ADR 0004](docs/adr/0004-apache-2-license.md).

The `weather` verb uses [Open-Meteo](https://open-meteo.com/) weather data and [GeoNames](https://www.geonames.org/) places under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Open-Meteo's free API is for non-commercial use. The `exchange` verb uses the reference rates of [Frankfurter](https://frankfurter.dev/), free for any use; Trice names it beside each converted amount.
