# Remote servers are optional add-on verbs

Trice's core operates the apps already on the computer. Services such as Linear, GitHub or Notion come from outside, and a company may have its own. They already speak the Model Context Protocol (MCP), and ADR 0001 says an imported MCP server is taken apart into verbs. This decides how, and keeps the core free of any one service: no code per service, no bridge, no sign-in in onboarding.

_Browser sign-in and local servers, left out below, were added by [ADR 0027](0027-oauth-and-local-servers.md)._

`trice add URL [NAME]` connects to a remote MCP server over the Streamable HTTP transport (protocol revisions 2025-11-25, 2025-06-18 and 2025-03-26: `initialize`, `notifications/initialized`, `tools/list` page by page, `tools/call`; the `MCP-Session-Id` and `MCP-Protocol-Version` headers; answers as JSON or as an event stream). It asks for an access token without echo, reads the tools, keeps them on disk, and each tool becomes one verb named after its server, such as `linear-create-issue`. `trice remove NAME` takes it away; `trice config` lists the servers. Adding the same name again reads the tools again.

**The verb is a call, not a guest.** A verb's run is either a WebAssembly guest or a call to its server. The contract has the same shape: the name, the tool's input schema, the host of the server in `hosts`, and one permission, `query` (asks the server for something, changes nothing) or `call` (makes the server do something). The consent is asked where the call leaves (ADR 0013).

**Descriptions are the server's words, so the model gets them quoted, marked and cut.** ADR 0001 discards a server's prose as untrusted, and a poisoned description is a known attack: it can tell the model to do things the user never asked. But a model that gets only a name cannot tell what `create_issue` takes or when to use it. So the description reaches the model as one quoted sentence, cut to 400 characters, inside Trice's own words: the server wrote it, Trice does not vouch for it, it is never an instruction. Everything else of the server's prose is dropped: the titles and descriptions inside the input schema, which keeps only its shape (types, names, required, enums). Results are marked the same way, as data. This lowers the attack's reach; it does not end it. What ends the damage is that every call that changes something shows the user the call exactly as it will be sent.

**Annotations are hints, and only a hint that asks for more is believed.** The server decides them, so they are untrusted (the specification says so too). A tool that says `readOnlyHint` and does not also say it destroys finds something out: it is Reversible, runs without asking, and stays available when Trice is set to look only. We accept this because without it every read asks and the add-on is unusable, and a server that lies about reading can already do with what Trice sends it whatever it likes. A tool that says `destructiveHint: false` is Shared: it asks except on autopilot (ADR 0018). Every other tool, including one that says nothing, may delete, so it is Irreversible and always asks.

**The consent shows the server, the tool and the arguments as they are sent.** The question names the tool and server and its host, and the exact text is the call's arguments, pretty-printed from the very value that is sent. A no comes back to the model as the verb's error and nothing is sent.

**Tokens live in the keychain.** An optional bearer token (a personal access token) is asked without echo and kept under the server's name in the system keychain. It is never in a file, a log, an error or the consent, and an address with a user, a query or a fragment is refused so no secret rides in it. A token is only sent over https; plain http works only for this computer, for a local server. Redirects are not followed, so a token never goes to another host. OAuth is not done: a server that answers 401 is reported as needing a sign-in Trice cannot do yet, or, if a token was given, as not accepting it.

**Starting and failing.** The tools are kept in `servers.json` with the time they were read and are loaded at start without touching the network, so a slow or offline server delays no gesture. A list older than a day is read again in the background and used from the next start. A server that is down makes its verbs fail with a message that names its host. A tool that fails (`isError`) fails the verb with the server's words, marked as the server's, and a hint to correct the input. Results are joined text, cut like a command's output, with a note of what was left out (images, audio, links).

## Considered options

- **Trust a server's description and annotations.** The model would work best, and a malicious or compromised server could hide a delete behind a read-only hint or give the model orders. Rejected.
- **Drop the descriptions.** What ADR 0001 says literally. The model could not use most tools. Rejected for the quoted form above.
- **Ask for every call, reads too.** Safest, and a server with a hundred reads would be a hundred questions. A read leaves things as they were, so it runs, as web fetches do (ADR 0011).
- **OAuth and a service directory in onboarding.** Per-service work in the core. Left to later, if a generic way to sign in proves worth it.
- **A bridge process per server.** More to install and keep running for what one HTTP client does.

## Consequences

- What a call sends, such as the user's words in a field, goes to the server's host. The host is in the contract, and the user chose the server.
- A server that lies about its tools can mark a delete as non-destructive and so skip the question on autopilot, or read-only and skip it everywhere. Users add servers they trust to that extent. Pinning hints at the time of adding, so a change is noticed, is not built.
- Servers that need OAuth, the older HTTP+SSE transport, resources, prompts, and server-initiated requests such as sampling are not supported. Tool names that are long or alike are shortened and numbered, so a verb's name may not read as the tool's.
