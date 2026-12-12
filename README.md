# Trice

**The more you use it, the less you say.**

Open-source personal AI for Mac and Windows. Hold a key, say what you want, and it happens in the app you're in.

> Pre-alpha: there is nothing to install yet, and Trice is a working name.

## Principles

- **One gesture, no windows.** The interface is a small island at the top of the screen. There is no chat history and there are no modes.
- **Conventions earn their place.** Trice learns shorter ways to ask for what you do often. Each convention is replayed against your past episodes, kept only while it saves effort, and expires.
- **Small verbs.** Each capability is a sandboxed verb. It carries its own permissions and an inverse that undoes it.
- **Local first.** Speech recognition runs on the device. You choose the model: a local one, your own API key, or your own subscription where the provider allows it.

## Layout

| Path | Contents |
| --- | --- |
| `crates/core` | Domain rules shared by every shell and verb host |
| `CONTEXT.md` | The project's vocabulary |
| `docs/adr` | Decisions that are hard to reverse, and why we made them |

## Build

Requires Rust 1.85 or newer.

```sh
cargo test --workspace
```

## License

Apache-2.0. The license choice is still a proposal; see [ADR 0004](docs/adr/0004-apache-2-license.md).
