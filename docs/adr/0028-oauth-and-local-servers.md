# Servers sign in through the browser, and local servers are asked for once

ADR 0023 made remote MCP servers add-on verbs and left two things out: servers that need a browser sign-in, and servers that are programs on this computer. This adds both without changing what ADR 0023 decided about verbs, consent, quoting and the keychain: a tool of any server is still one verb with a class from its hints, asks at the effect, carries the server's description quoted, and returns data from outside.

## Browser sign-in

`trice add ADDRESS` first talks to the server without a token. If it answers, nothing more is asked. If it answers 401, Trice follows the MCP authorization specification (revisions 2025-11-25 and 2026-07-28, read on the web while building):

- **Discovery.** The `resource_metadata` address of the `WWW-Authenticate` header, else the well-known protected resource metadata, first with the server's path and then at the root (RFC 9728). The metadata's `resource` must be the server's own address, or Trice does not sign in. The authorization server's metadata is read from the three well-known addresses in the order the specification gives (RFC 8414 with path insertion, OpenID Connect with path insertion, OpenID Connect with the path appended), and its `issuer` must be the one asked about. A server that does not list PKCE `S256` is refused. Every address must be https, or http to this computer, with no user or password.
- **Client ID.** Pre-registration is not used (Trice has no client registered anywhere). A client ID metadata document is used when the authorization server says it accepts them and Trice has one hosted; it has none yet, so in practice this is dynamic registration (RFC 7591): a public client (`token_endpoint_auth_method: none`) with the loopback redirect, `authorization_code` and `refresh_token`. A server that offers neither is named as such. The specification marks dynamic registration deprecated in 2026-07-28 and keeps it for servers without client ID metadata documents.
- **Authorization code with PKCE `S256`**, a random `state`, and the `resource` parameter (RFC 8707) in the authorization and token requests. Scope is the `scope` of the challenge, else the resource's `scopes_supported`, plus `offline_access` when the authorization server lists it, so a refresh token is issued.
- **The redirect is `http://127.0.0.1:PORT/callback`**, a random port on a listener that exists only until the answer arrives or five minutes pass. The `state` must match; a present `iss` must equal the recorded issuer, and an absent one is refused when the server promises it (RFC 9207). Anything else that knocks (a favicon) is answered and ignored. A mismatch throws the answer away before any code is sent anywhere.
- **Refresh.** A token is renewed 30 seconds before it runs out, and once when the server answers 401. A refresh token that rotates is kept. If the refresh fails because the authorization server rejects it, the verb fails with "The sign-in to NAME has ended. Run trice add ADDRESS NAME again to sign in." A refresh that fails because the network is down says to try again later and ends nothing.
- **Scope step-up** (403 `insufficient_scope`) is not done: the call fails with the server's words and the user adds the server again.

**The browser opens because the user ran `trice add`.** It is the one outward step, started by the user's own command in their own terminal, with the address printed too in case it does not open. Nothing opens at any other time.

**What is kept where.** The sign-in (access token, refresh token, expiry, client ID, endpoints) is one JSON value in the system keychain under `mcp:NAME`, marked `oauth1:` so it is told from a token the user typed. Windows takes 2560 bytes per entry, so a value over 600 characters is split over several entries. Nothing of it is in `servers.json`, a log, an error or the consent; the type that holds it does not print its tokens. A sign-in is staged in memory while the tools are read and kept only if the server was added.

**Tokens still work.** If the server offers no browser sign-in Trice can use, or the user passes `--token`, it asks for an access token without echo, as ADR 0023 did. Known servers that document both (Linear, GitHub, Stripe, Zapier, Notion, Supabase) accept either; Atlassian and Sentry are browser only.

## A short catalog

`trice add linear` needs no address. The built-in list holds the address and the way of signing in of eight servers, each from the vendor's own documentation on 2026-12-12: Linear, GitHub, Stripe, Atlassian, Zapier, Notion, Sentry, Supabase. It is a table in the app, not code per service. An unknown word prints the list. A vendor that moves its address is a change to one line; a server not on the list is added by address.

## Local servers

`trice add --command "PROGRAM ARGS" NAME` adds a program that Trice starts as a child process and speaks to over stdio: one JSON-RPC message per line on its input and output, `initialize` first, input closed to end it.

**It asks once, at add time, and shows what it will run.** A local server runs code with the user's rights, which no hint can bound, so the question is not asked per call (a hint from the program would decide it, and the program is the thing not to trust) but when the program is chosen: the exact command, the environment, and which variables are secrets. It needs a terminal and a yes. After that its tools are verbs like any server's: classes from hints, consent at the effect with the tool and arguments as sent, descriptions quoted, results marked as data from outside. A local verb has no host to name; the consent says it runs on this computer.

**Environment.** `--env NAME=VALUE` is kept in `servers.json`. `--secret NAME` asks for the value without echo and keeps it in the keychain under `mcp:NAME#env#VARIABLE`, so it is never in a file, a shell history or the command line shown. The program inherits Trice's environment plus these.

**Lifetime.** Not started when Trice starts; started by the first request of one of its verbs, stopped when Trice drops it, after ten minutes without a request, and started once more if it died under a request. Stopping closes its input and kills it after two seconds. Its standard error is discarded. Tool lists are kept in `servers.json` and are not refreshed in the background, so no program starts without a request.

## Stand-in servers

`cargo run -p trice-verbs --example mcp-standin -- --service linear --port N --record calls.json --state state.json` serves tools named after those of Linear, Stripe, GitHub, Atlassian and Zapier (HubSpot) on 127.0.0.1, with state seeded from a JSON file and every call recorded for a judge. Vendors publish tool names, not annotations, so the stand-in chooses the hints: reads are read-only, changes say they destroy nothing, and what can overwrite or move money says it destroys. The benchmark docs say which names are confirmed and which are not.

## Considered options

- **Ask for each local call.** Already true of every tool that is not read-only. The question that matters is whether the program may run at all, and a yes per call for a program the user already chose does not answer it.
- **Sandbox local servers.** No portable sandbox exists for arbitrary programs on both platforms; the verbs' sandbox (ADR 0001) is WebAssembly. Left out; the add-time question says so plainly.
- **Store tokens in a file with the OS's permissions.** Rejected; ADR 0023 keeps secrets in the keychain only.
- **A hosted client ID metadata document.** The specification prefers it, and it needs a URL Trice controls. Not built; dynamic registration serves until there is one.
- **A library for OAuth.** The flow is a few requests and the specification's checks are the product; a library hides them and brings a client for flows Trice does not use. It uses the HTTP client Trice has, and `url`, `sha2`, `getrandom` and `base64`.

## Consequences

- The sign-in is tested against a stand-in authorization server (discovery, registration, PKCE, state and issuer checks, the redirect, storage, refresh and failed refresh), not yet against any real service. A service whose metadata departs from the specification may need a fix.
- Anything that can read the user's keychain can use a sign-in; a refresh token that lives for weeks is a standing key. `trice remove NAME` forgets it; it is not revoked at the server.
- A local server's command is stored in `servers.json`. Whoever can edit that file can already run programs as the user, so the file is not a new door, and it is not signed.
- A local program may leave processes of its own behind when Trice is killed rather than quit; closing its input is what ends well-behaved servers, and `npx`-style launchers may need more.
- Protocol revision 2026-07-28's stateless request headers are not spoken; Trice still speaks 2025-11-25 and earlier for MCP itself and uses the 2026-07-28 authorization rules.
- Stdio servers' own authentication (credentials from the environment) is the user's to give with `--env` and `--secret`, as the specification says.
