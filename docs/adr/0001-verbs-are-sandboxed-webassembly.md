# Verbs run as sandboxed WebAssembly with a declared contract

Every capability is a verb compiled to WebAssembly and run in Wasmtime, with only the permissions its verb contract declares. We chose this over native plugins, and over running MCP servers as they are, because a verb must be safe to install from the registry and cheap enough to start on every gesture. An imported MCP server is taken apart into verbs: its schemas are kept, its prose descriptions are discarded as untrusted, and every verb starts with no permissions.

## Consequences

Wasmtime shipped several critical security fixes in 2026, so the verb host has to update itself quickly.
