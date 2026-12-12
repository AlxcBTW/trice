# Trice

- Everything in this repo is English: code, docs, commit messages.
- Vocabulary comes from `CONTEXT.md`. Use its terms; add a term there once it is settled.
- Record decisions that are hard to reverse in `docs/adr/`.
- No ballast: add a crate, module or dependency only when something needs it now.
- Before calling a change done, run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
