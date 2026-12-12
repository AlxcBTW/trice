# Verbs reach the web only on the hosts they name

ADR 0010 closes every door a verb does not hold a permission for, the network included. A verb that finds something out for an answer, such as the weather, needs the web. This decides how it gets it.

The WIT world gains a `web` interface with one function, `fetch`, which needs the `fetch` permission. It gets an https address and returns the body as text. The contract names the hosts the verb may reach, exactly, in lower case; a verb names hosts exactly when it may fetch, or it does not load. Trice checks every address before it leaves: https only, a host the contract names, and no user, password or port in the address, since any of those could make it mean another host. Redirects are not followed, a body may hold at most 1 MiB, a fetch may take at most 10 seconds, and fetches count towards the five requests a run may make. Only GET exists: a verb that sends something to a service would make its effect Shared, and that waits for the consent the gate asks for.

A verb that only finds something out leaves the desktop as it was, so its result goes into the answer, which stays in the panel to be read or inserted. A verb that acts, such as opening a page, ends the panel with a note of what it did.

Data from the web often comes under a licence that asks to be credited where it is shown. The contract carries that line as `credit`, and the Island shows it under every answer that used the verb's findings. The first such verb is `weather`, with data from Open-Meteo (CC BY 4.0), which needs no key and allows personal, non-commercial use.

## Considered options

- **`wasi:http` through `wasmtime-wasi-http`, filtered by host.** It would give verbs every method, header and streaming body. We rejected it for now: it brings tokio and hyper into the host, and its surface is larger than what Trice can check before a request leaves. A verb that needs more than GET can ask for it when it comes, with its own permission.
- **Letting the model fetch, with no verb.** The model would choose addresses itself, so anything it read could send the user's words anywhere. Named hosts in a contract can be read, reviewed and published before any run.

## Consequences

- What a verb sends to its hosts, such as the place the user asked about, leaves the device. The hosts are in the contract, so the user, the registry and a reviewer can see where a verb's input goes.
- A service that needs an account, a key or a request that changes something is not reachable yet.
