# Verbs reach the desktop only through permissioned imports

ADR 0001 makes every verb a WebAssembly component. This decides what a verb can touch once it runs.

A verb is built against one WIT world, `trice:verb/verb` (`crates/verbs/wit/verb.wit`). It exports `run`, which takes its input as JSON and returns a sentence that says what it did. It imports the `desktop` interface, whose functions open a link, open an app and whatever comes next. Each function needs the permission of the same name in the verb's contract. Every other import, the whole of WASI included, is linked as a trap. A verb therefore has no files, network, clock or environment unless Trice offers that as a permissioned function. A run is also limited in instructions (fuel), memory and table entries, so a verb cannot hang the answer or take the machine, and in how often it may ask the desktop, so a runaway verb cannot open page after page.

The contract sits beside the component as JSON. It holds the verb's name, when to use it (the text the model sees), its input as JSON Schema, its action class and its permissions. A verb that leaves something behind names its inverse in the contract, such as `forget-reminder` for `remind` (ADR 0012); replay cases join the contract with the first verb that needs them.

Trice decides whether a verb may run, not the model: a call passes the gate of its action class (`trice_core::gate`) before it runs, and an effect that needs the user's consent asks for it as it happens (ADR 0013). Opening a link or an app only shows something to the user, so it counts as Reversible without an inverse verb: the user closes what was opened. Writing a mail opens a draft that the user sends or discards, so it is Reversible too. Trice builds the `mailto:` address itself from plain addresses, a subject and a text it encodes, so a verb cannot add a recipient, a copy or an attachment the user does not see.

The verbs that ship with Trice live in `crates/verbs/guests/builtin`; `crates/verbs/build.rs` compiles them from source for the `wasm32-wasip2` target whenever they change. We chose this over checking in built components, which nobody could check against their source.

## Considered options

- **Giving verbs WASI through `wasmtime-wasi`, with nothing preopened.** Rust's standard library for `wasm32-wasip2` imports WASI, and providing it is the usual way. We rejected it because it hands every verb a clock, randomness and the means to ask for more, and brings tokio and cap-std into the host. A trap for each undeclared import costs nothing and keeps the sandbox closed.
- **A verb per host function, without WebAssembly.** Built-in verbs could call the desktop directly. We kept one path for built-in and registry verbs, so the gate, the limits and the log are the same for both.

## Consequences

- Building Trice needs the `wasm32-wasip2` target: `rustup target add wasm32-wasip2`.
- A verb that panics or touches an undeclared import traps. Trice reports that the verb failed, and the model can try something else.
