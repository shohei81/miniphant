# A bot's tools for remote agents (#72)

Grok Bot, ChatGPT (and so dots) and other consumer agents call remote MCP
servers: from their vendor's servers, over the internet, with OAuth or a
static token. This memo designs how such an agent could use one Miniphant
bot's tools (`remember`, `notify`, routines, sessions and the bot's
connectors) without the hub giving up what it guarantees today: nothing is
sent, shared, posted or deleted unless the user approves it on one of their
own devices, and paying is never done for a bot. It also records what is
built: phase 1 below, a local server off by default. The vendors' pages were
read on 2026-12-17; nothing here was tried with a real Grok Bot or ChatGPT
account.

## In short

| Area | Decision |
| --- | --- |
| Transport | MCP Streamable HTTP, one endpoint `/mcp`, POST only. Revisions 2024-11-05 to 2025-11-25 (with `initialize`), the ones `mph mcp` speaks. No protocol session. |
| Who calls | A **client**: one remote agent, holding one token, acting as one bot. |
| Auth, phase 1 | A per-client bearer token, `mphmcp_` and 64 hex digits, made on the hub machine with `mphd mcp token new`. The hub keeps its SHA-256 only. |
| Auth, phase 3 | OAuth 2.1 as the MCP authorization spec has it, with the hub as resource server and the user's paired device as the consent screen. |
| Exposure | Loopback only (`MPHANT_MCP_LISTEN=127.0.0.1:<port>`), off when unset, a non-loopback address refused. Reached from outside only through the relay, over TLS (phase 2). Never an open port. |
| Tools | An explicit allow-list per client, of tool names as `mph mcp` lists them. Anything else does not exist for the client. |
| Approvals | Unchanged: the hub's own (`Hub::bot_tool`). Outward calls wait for the user on their devices; the request names the client (`mail: send_mail (for grok, over MCP)`). |
| Revocation | `mphd mcp token revoke <client>`; the registry is read on every request, so the next request is refused. |
| Logging | One line per refused request and per tool call, naming the client and tool, never the token or arguments. |

## What the consumer agents speak

- **Grok Bot** ([MCP support](https://docs.grok.com/grok-bot/mcp)): Streamable
  HTTP (the default for remote servers), legacy HTTP+SSE as a fallback, and
  stdio on the bot's own cloud computer. Authentication: OAuth 2.1 with PKCE
  and refresh tokens (pre-registered clients or Dynamic Client
  Registration), Client ID Metadata Documents, and "Static Bearer tokens &
  custom HTTP headers". Requests come from published egress addresses. It
  refuses `localhost` and private addresses and points to a tunnel
  ([custom MCP tunneling](https://docs.grok.com/grok/connectors/custom-mcp-tunneling)).
  It honours `readOnlyHint` and supports form and URL elicitation.
- **ChatGPT** ([custom MCP server](https://developers.openai.com/api/docs/guides/custom-mcp-server),
  [help article](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)):
  a public HTTPS URL or OpenAI's Secure MCP Tunnel; authentication **OAuth**,
  **No authentication**, or both mixed per tool. No static bearer token.
  OAuth with static client credentials, CIMD or DCR; without
  `offline_access` it may lose access when the first grant expires.

So a static bearer token is enough for Grok Bot, and ChatGPT needs OAuth.
Neither can reach a hub that listens on loopback, which is the point of
phase 2.

## Transport

The [2025-11-25 Streamable HTTP transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http),
which every client above speaks:

- One endpoint, `/mcp`. Every JSON-RPC message from the client is its own
  POST. A request is answered with `application/json`, or, for `tools/call`
  when the client accepts `text/event-stream`, with a stream scoped to that
  request: an event (`: waiting`, or `notifications/progress` when the
  client gave a progress token) every 10 s while the call waits for the
  user, then the response, then the connection closes. Clients give up on a
  silent tool call after 30 to 60 s; the user may take minutes (the same
  reason `mph mcp` sends progress, see
  [Tools over MCP](engines.md#tools-over-mcp)).
- A notification, or a response from the client, is `202 Accepted`.
- GET and DELETE are `405 Method Not Allowed`: the server never starts a
  message of its own, so it has no stream for the client to open and no
  session to end. It assigns no `Mcp-Session-Id`, which the spec makes
  optional; every request carries its token and stands alone.
- A client closing the stream cancels the call. A call waiting for the
  user drops its approval request, exactly as when a harness cancels a
  `mph mcp` call. There is nothing to resume, so the hub does not keep
  waiting for a client that left.
- `MCP-Protocol-Version`, when sent, must be one the server speaks, else
  `400` with the supported list. Without it the client is taken to speak
  2025-03-26, as the spec allows.
- `Origin`, when sent, must be a loopback origin, and `Host` must name
  loopback, else `403` (the spec's DNS-rebinding rule). This also turns
  away a third-party tunnel that passes its own host name on, so phase 1
  cannot be put on the internet by accident.
- Limits: 16 connections at once (more get `503`), 16 KiB of headers,
  1 MiB of body (the hub protocol's own message cap), 10 s to send a
  request, no chunked bodies.

Revision [2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)
drops `initialize`, sessions and the GET stream, and carries the version in
every request's `_meta` and headers. Its clients try a modern request first
and fall back to `initialize` on a `400` whose body is not a modern error,
which is what this server answers. Speaking 2026-07-28 natively is a later
step; the shape above (POST only, no session, one stream per request)
already matches it.

The JSON-RPC handling is the stdio server's: the same revisions, server
name, instructions and error codes (`mphant_protocol::mcp`), the same tool
list (`Hub::tools_for_mcp`, with the hub's `readOnlyHint`s) and the same
calls (`Hub::bot_tool`). Only the transport and the client's allow-list
differ.

## Authentication

The [MCP authorization spec](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization)
makes authorization optional, and says an HTTP server that supports it
should do OAuth 2.1: the server is a resource server that publishes
Protected Resource Metadata (RFC 9728) and answers `401` with
`WWW-Authenticate: Bearer resource_metadata=…`; an authorization server
issues tokens with PKCE (S256) for the resource the client names (RFC 8707),
and the server accepts only tokens issued for itself.

**Phase 1: a per-client bearer token.** Reasons:

- Grok Bot takes one as a custom header, so a real client can use it.
- OAuth needs an authorization server with a public HTTPS issuer and a page
  where the user signs in and consents. The hub has neither until it is
  reachable (phase 2), and the user has no password on it to sign in with.
- A token made on the hub machine is the same kind of credential as a
  pairing secret (`mphd pair`): 256 random bits, shown once, stored as a
  digest, revoked by name. It adds no new kind of secret to protect.
- What it costs: the token does not expire, the client vendor keeps it, and
  whoever copies it from the vendor's settings has the client's tools until
  it is revoked. The allow-list and the approvals bound what that is worth.

Tokens are made with `mphd`, on the hub machine, not with `mph` from a
paired device as first proposed: minting a credential that reaches a bot's
tools is the owner's act on the hub, like pairing, and no device or bot can
do it remotely. Managing clients from the app is phase 4, for control
devices only.

**Phase 3: OAuth 2.1.** The hub becomes both resource and authorization
server for its public `/mcp` URL (phase 2):

- `/.well-known/oauth-protected-resource` and
  `/.well-known/oauth-authorization-server`; `401` with `resource_metadata`.
- Clients registered by CIMD (preferred; ChatGPT and Grok Bot support it)
  or DCR, with redirect URIs checked against the vendor's documented ones.
- **Consent on a paired device.** The authorization page shows a short code
  and nothing else; the user's devices get an approval-like request ("Let
  `chatgpt.com` act as Pal with these tools?", the code, the tools), and
  picking the bot and its tools there makes the client. No password exists
  to phish, and the decision travels on the pinned channel the relay
  cannot forge.
- Access tokens short-lived (1 hour), audience-bound to the `/mcp` URL,
  stored hashed; refresh tokens rotated on use and revocable with the
  client; `offline_access` offered, since ChatGPT needs it.
- The phase-1 bearer token stays for clients that take one.

## Exposure

Phase 1 listens on loopback only, and only when `MPHANT_MCP_LISTEN` is set;
`run` refuses any other address and has no flag to override it. Nothing
outside the machine reaches it.

Phase 2 puts it behind the relay. The trust is not the device path's: a
device pins the hub's own certificate and the relay carries ciphertext
([relay.md](relay.md#what-runs-through-the-relay)), but a vendor's servers
check web PKI certificates for a public name and pin nothing. Whoever
terminates that TLS sees the MCP traffic: tool names, arguments, results and
the bearer or access token. The options:

1. **The relay terminates TLS** at `https://<relay>/mcp/<hub id>` and
   forwards each request to the hub over the pipe the hub already keeps
   open, as a separate stream kind. The relay operator can read and replay
   requests to the client's allowed tools until the token is revoked.
2. **TLS passthrough to a certificate the hub holds** for a per-hub name.
   Workers cannot route raw TLS, and whoever runs the DNS for the name can
   get a certificate for it too, so a hostile operator gains the same
   access; it buys little for much more machinery.
3. **The owner's own tunnel** (Cloudflare Tunnel, Tailscale Funnel) or a
   vendor's (OpenAI's Secure MCP Tunnel): the same trust as 1, given to
   another party.

Proposal: option 1, opt-in per hub (`mphd relay mcp on`), with the
self-deployed relay as the default so the operator is the owner. The doc
for the user says plainly that the relay sees what the remote agent sends
and receives. Device traffic stays pinned and unreadable; only `/mcp`
changes. The hub then also accepts the relay's host name in `Host`, and
the relay adds its own limits for `/mcp` (below).

## Which bot and which tools

- A client acts as one bot: its tools are that bot's (`may_use` applies, so
  a connector the bot may not use is not there either), its memory and
  routines are that bot's.
- The client's allow-list names tools exactly. `--tools` is required; there
  is no "all". A tool not on the list is not listed and its call is
  answered `Unknown tool`, as if it did not exist.
- Outward tools still ask the user on their devices, and the request names
  the client. A denial is final, and the call's result says so to the
  remote model. An unanswered request fails after 15 minutes. Paying is
  refused.
- Results carry no vault secret (`[hidden]`), as for every app call.
- Worth knowing when choosing tools: everything a read tool returns goes to
  the vendor's servers and model; `remember` writes into the bot's memory,
  which the bot then trusts; `routine_set` schedules runs that happen later
  without the client; `session_prompt` types into a coding agent and always
  asks. The owner allows these one by one, knowing that.

## Revocation, limits and logging

Built:

- `mphd mcp token revoke <client>` deletes the entry. The registry
  (`mcp-clients.json`, owner-only, locked for each change) is read on every
  request, so the next request is refused. A call already running
  finishes; an outward one is still waiting for the user, who can deny it.
- `mphd mcp token list` shows client, bot, tools and when the token was
  made.
- The connection, header, body and time limits under Transport; the
  hub's approval timeout.
- Logs on the hub's standard error: a refused request (no token, or one
  never issued or revoked), each call with client and tool name, a call
  refused for being off the list, a client that went away. Never a token,
  never arguments or results.

Next:

- Per client: 60 requests a minute and 3 approval requests waiting at once,
  so a client cannot flood the user's devices; over that, `429` and a tool
  result that says so.
- The relay, for `/mcp`: requests per minute per hub and per source address,
  body size, and refusing hubs that did not turn MCP on.
- When each client was last used, in `mphd mcp token list`, as
  `mphd devices` has it.

## Threat model

What is protected: the bot's connectors and what they reach (mail, files,
accounts), the bot's memory and routines, the user's attention (approval
requests), and the hub's secrets (vault, pairing secrets), which no tool
returns.

| Who | Can | Cannot | Because |
| --- | --- | --- | --- |
| Someone on the internet | nothing (phase 1); with the relay, reach `/mcp` | call anything | no port; a 256-bit token is needed |
| Another process on the hub machine | reach the loopback port | call anything without a token; read tokens | digests only, in an owner-only file |
| A web page in the user's browser | send requests to the loopback port, by DNS rebinding | get an answer, or past the token | `Host` and `Origin` checks; no CORS; token |
| The client's vendor, its model, or a prompt injected into what the model reads | call the client's allowed tools; read what they return; ask the user to approve outward ones | act outward without the user; reach other bots or tools; pay | allow-list; the hub's approvals on the user's devices |
| Whoever copies the token | as the vendor, until revoked | as the vendor | revocation; allow-list |
| The relay operator (phase 2) | read and replay MCP traffic; drop it | approve anything; reach the device channel; read device traffic | approvals travel over the pinned device channel |
| A flood of calls | fill 16 connections; queue approval requests | lock out paired devices (their own listener and limits) | separate listener; per-client limits next |

Residual risks the owner accepts by making a client: what allowed read
tools return leaves for the vendor; approval fatigue (the request names the
client to help the user tell it apart); a token that does not expire until
phase 3.

## Phases

1. **Built.** Local server, off by default, loopback only; per-client
   bearer tokens with an allow-list (`mphd mcp token new|list|revoke`);
   calls carried out by `Hub::bot_tool` with the client named in
   approvals. Tests: the hub test `mcp_http` (initialize, list and call
   with a token; refusals without a token, with a forged or revoked one,
   for tools off the list, and for a rebinding `Origin`; an outward call
   waiting for approval; a non-loopback address refused) and unit tests of
   the token registry.
2. **Through the relay.** `/mcp/<hub id>` on the relay, TLS terminated
   there, forwarded over the hub's pipe; opt-in per hub; relay limits;
   per-client limits on the hub. Then a real Grok Bot with a bearer token.
3. **OAuth 2.1.** Protected Resource Metadata, an authorization server with
   CIMD and DCR, consent on a paired device, short-lived audience-bound
   tokens, refresh rotation. Then a real ChatGPT.
4. **The app.** Clients listed, made and revoked from a control device
   (a protocol command, refused to bots and read-only devices), and
   2026-07-28 spoken natively.

For the owner to decide: whether option 1 of Exposure (the relay reads MCP
traffic) is acceptable, or remote MCP stays limited to the owner's own
relay; and whether to sign up a Grok Bot account to try phase 2.
