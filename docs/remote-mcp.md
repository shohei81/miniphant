# A bot's tools for remote agents (#72)

Grok Bot, ChatGPT (and so dots) and other consumer agents call remote MCP
servers: from their vendor's servers, over the internet, with OAuth or a
static token. This memo designs how such an agent could use one Miniphant
bot's tools (`remember`, `notify`, routines, sessions and the bot's
connectors) without the hub giving up what it guarantees today: nothing is
sent, shared, posted or deleted unless the user approves it on one of their
own devices, and paying is never done for a bot. It also records what is
built: phase 1, a local server off by default; phase 2, the same server
reached through the owner's own relay, also off by default (Through your
relay, below); and phase 3, OAuth, on the loopback server and through the
relay (OAuth through the relay, below), also off by default. The vendors'
pages were read on 2026-12-17; nothing here was tried with a real Grok Bot
or ChatGPT account.

## In short

| Area | Decision |
| --- | --- |
| Transport | MCP Streamable HTTP, one endpoint `/mcp`, POST only. Revisions 2024-11-05 to 2025-11-25 (with `initialize`), the ones `mph mcp` speaks. No protocol session. |
| Who calls | A **client**: one remote agent, holding one token, acting as one bot. |
| Auth, phase 1 | A per-client bearer token, `mphmcp_` and 64 hex digits, made on the hub machine with `mphd mcp token new`. The hub keeps its SHA-256 only. |
| Auth, phase 3 | OAuth 2.1 as the MCP authorization spec has it: the hub is resource and authorization server, clients are registered by the owner with `mphd mcp oauth new` (no DCR), PKCE S256 only, the user consents on a paired device, 1-hour access tokens and rotating refresh tokens kept as digests in `mcp-oauth.json`. Served once a client is registered, on the loopback listener and, with `mphd relay mcp on`, through the relay (OAuth 2.1, below). |
| Exposure | Loopback only (`MPHANT_MCP_LISTEN=127.0.0.1:<port>`), off when unset, a non-loopback address refused. From outside only through the owner's own relay, at `https://<relay>/mcp/<hub id>`, after `mphd relay mcp on`; the relay terminates TLS and so reads MCP traffic. Never an open port. |
| Tools | An explicit allow-list per client, of tool names as `mph mcp` lists them. Anything else does not exist for the client. |
| Approvals | Unchanged: the hub's own (`Hub::bot_tool`). Outward calls wait for the user on their devices; the request names the client (`mail: send_mail (for grok, over MCP)`). |
| Revocation | `mphd mcp token revoke <client>`; the registry is read on every request, so the next request is refused. `mphd relay mcp off` closes the relay path for every client. |
| Limits | On the relay: 60 requests a minute per token, 16 requests at once per hub, 1 MiB per request, and for the unauthenticated OAuth routes 30 requests a minute and 4 at once per hub (Worker vars). On the hub: 16 connections, 1 MiB, the token, the allow-list and approvals. |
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

## Through your relay

For the owner: how to let a remote agent reach a bot's tools from the
internet, and what that gives away.

**What the relay sees.** The relay terminates TLS for MCP: the agent's
vendor connects to `https://<relay>/mcp/<hub id>` with ordinary web TLS
that ends at the relay, and the relay passes each request to the hub on the
connection the hub keeps open to it. So whoever runs the relay, and
Cloudflare under it, can read every MCP request and answer: the client's
token, the tools called, their arguments and their results. It could also
replay requests with that token until it is revoked. That is why it is only
allowed through a relay you deployed yourself.

**What it still does not see.** Your devices' traffic: the app's session to
the hub stays TLS pinned to the hub's certificate, end to end, exactly as
without MCP, and approvals travel only there. MCP adds no way to send a
device command or answer an approval; a client gets only the tools its
token names, and a call that sends, shares, posts or deletes waits for you
on your devices as it always does.

**Turning it on.**

1. Deploy your own relay with `relay/deploy.sh` and point the hub at it
   (`mphd relay <host>`; [relay/README.md](../relay/README.md)). The script
   marks the deployment as yours (`SELF_DEPLOYED`) and lists your hub in
   `HUBS`.
2. `mphd relay mcp on`. It is refused unless the running hub is registered
   at that relay and the relay said, when the hub registered, that it is
   self-deployed and serves the hub. A relay run by someone else, or one of
   yours deployed before this, says no such thing, and stays closed to MCP.
   Pointing the hub at another relay turns MCP off again.
3. Make a token per client: `mphd mcp token new grok --bot pal --tools
   remember,mail__read_note`. Give the client the URL that `mphd relay mcp
   on` printed and the header `Authorization: Bearer <token>`. For a client
   that signs in with OAuth instead (ChatGPT), register it with `mphd mcp
   oauth new` and give it the same URL with the client id; it finds the
   rest itself (OAuth through the relay, below).

`mphd relay mcp status` shows whether it is on, the URL, and whether the
relay carries MCP for the hub, then every client under a header that
counts them and the refused ones (`Clients (…): 3, 1 refused`): its name,
its bot, whether it holds a token or signs in with OAuth (for OAuth, how
many live grants it has and whether it has a secret), and `ok` or
`refused (<why>)` as `mphd mcp token list` marks it (below). For each
refused client, standard error gives the hub's reason and the commands
that make it again, as ``The hub refuses `<client>`: <reason>. To <fix>``.
No token, secret or digest is shown. `--json` gives
the same as JSON: `refused` is the count, and each client has `state` and,
when refused, `reason` and `hint` (the fix, without "to"). `mphd doctor` also warns when it is on but
useless (the relay carries no MCP, or no client exists), about clients
whose bot is gone and about every other client the hub refuses, in the
words of the hub's log (`mcp::Refusal`, which both use): its reason, then
"to let it use the bot `<bot>` there now, make it again: `<revoke>`, then
`<new>`", or, when the bot is gone, "to remove it if the bot `<bot>` is
not coming back: `<revoke>`; or, to bring the bot back, make the bot
`<bot>` again, then make the client again: `<revoke>`, then `<new>`".
Doctor adds "and give the agent its new token" (or client id) after
`<new>` only, never after the revoke-only way.

**Turning it off and revoking.** `mphd relay mcp off` turns the relay path
off for every client within a second or two; the relay then answers `403`.
`mphd mcp token revoke <client>` takes one client's token away; its next
request is refused, through the relay and on loopback alike. A call
already waiting for your approval can still be denied on your devices.
Revoke a token you think was copied, and make a new one.

**When a bot goes away.** A client is bound to the bot it was made for,
not to the bot's name. Removing a bot revokes every client of it, token
and OAuth, with all their grants; so does importing a bot in its place. A
bot deleted by hand and made again under the same name is another bot too:
the old clients' tokens, access and refresh tokens alike, are refused, and
the hub's log says so, with the exact commands that make that client again
for the bot there now: `mphd mcp <kind> revoke <client>`, then `mphd mcp
<kind> new <client> --bot <bot> --tools <tools>`, for OAuth with its
`--redirect` URIs and `--secret`, each word quoted for the shell where it
needs to be. A token made by Miniphant 0.1.3 or earlier is kept
only while its bot's directory is older than the token; where the file
system does not record when a directory was made, it is refused. Make such
a client again: `mphd mcp token revoke <client>`, then `mphd mcp token new
<client> --bot <bot> --tools <tool,…>`.

`mphd mcp token list` and `mphd mcp oauth list` say which clients the hub
refuses, by the rule the hub applies to every request, so the list and the
hub agree. Each line ends in `ok` or `refused (<why>)`:

- `deleted`: the client's bot is gone, deleted by hand. If the bot is not
  coming back, revoke the client; to bring it back, make the bot again,
  then revoke the client and make it again.
- `replaced`: the bot of that name is another than the one the client was
  made for (deleted by hand and made again).
- `legacy`: made by Miniphant 0.1.3 or earlier, and its bot is not provably
  older than it.

For each refused client, standard error repeats the hub's reason and the
commands that make it again, with its tools, and for OAuth its redirect
URIs and `--secret`; an OAuth client made again has a new client id to
type into the agent's settings. Both lists and `mphd relay mcp status`
build the reason and fix from `mcp::Refusal`, as the hub's log and `mphd
doctor` do, so all say it in the same words; a client whose bot is gone
gets both ways out (remove it, or make the bot and then the client
again). The wording is tested once, in `mcp.rs`
(`fix_says_both_ways_for_a_deleted_bot`); the other tests check only what
fills it. `--json` gives an array of clients, each
with `state` (`ok`, `deleted`, `replaced` or `legacy`) and, when refused,
`reason` and `hint`. Neither shows a token, secret or digest.

**Limits.** The relay allows 60 requests a minute per token (`MCP_RATE`),
16 requests at once per hub (`MCP_OPEN`) and 1 MiB per request
(`MCP_BODY`), and on the OAuth routes, which carry no token to count by,
30 requests a minute per hub (`MCP_OAUTH_RATE`) and 4 at once, answering
`429` or `413` above them; they are Worker variables in
`relay/wrangler.jsonc`. The counts are kept in memory, so a
relay that has been idle long enough to leave memory starts counting
afresh. The hub's own checks apply behind them.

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

**Phase 3: OAuth 2.1.** For ChatGPT, which takes no static token. Designed
in [OAuth 2.1](#oauth-21-phase-3) below.

## OAuth 2.1 (phase 3)

The hub becomes both resource server and authorization server for its
`/mcp` URL. `crates/mphantd/src/oauth_server.rs` holds the documents,
checks and token rules below as pure, unit-tested functions, and serves
them (`Site`) on the loopback listener of phase 1, at
`http://127.0.0.1:<port>/mcp`, and through the relay at its public URL
([OAuth through the relay](#oauth-through-the-relay)).

It is off by default, as phases 1 and 2 are: OAuth's paths exist only
while the loopback listener is on (`MPHANT_MCP_LISTEN`) or the relay path
is (`mphd relay mcp on`), and at least one OAuth client is registered.
Until then they answer `404`, and a `401` from `/mcp` names no metadata.

### Addresses

The URL `/mcp` is served at is both the **resource** (RFC 8707, what
tokens are bound to) and the **issuer** (RFC 8414): on loopback
`http://127.0.0.1:<port>/mcp` (plain HTTP is taken for a loopback address
only), through the relay `https://<relay>/mcp/<hub id>`. A token issued
for one is refused at the other. From it:

| What | Where |
| --- | --- |
| Protected Resource Metadata (RFC 9728) | `https://<relay>/.well-known/oauth-protected-resource/mcp/<hub id>` |
| Authorization Server Metadata (RFC 8414) | `https://<relay>/.well-known/oauth-authorization-server/mcp/<hub id>` |
| Authorization endpoint | `<resource>/authorize`, and `<resource>/authorize/wait` for the page waiting on the user |
| Token endpoint | `<resource>/token` |
| Revocation endpoint (RFC 7009) | `<resource>/revoke` |

The well-known names go before the path, as both RFCs say for a URL with a
path; the MCP spec has clients look there first. A `401` from `/mcp` says
`WWW-Authenticate: Bearer resource_metadata="<metadata URL>",
scope="mcp"`. Protected Resource Metadata names the one authorization
server, the scopes `mcp` and `offline_access` and `bearer_methods_supported:
["header"]`. Authorization Server Metadata offers the `code` response type,
the `authorization_code` and `refresh_token` grants, PKCE `S256` only,
client authentication `none`, `client_secret_basic` and
`client_secret_post`, the revocation endpoint, and `iss` in the
authorization response (RFC 9207, against mix-up). It has no
`registration_endpoint`.

On loopback the same paths sit under `http://127.0.0.1:<port>`:
`/.well-known/oauth-protected-resource/mcp`, `/mcp/authorize`,
`/mcp/token` and so on. The loopback server's `Host` and `Origin` checks
apply to them as to `/mcp`, so a page in the user's browser can reach the
sign-in page only by navigating to it, never by script. Loopback is no
use to ChatGPT, which needs a public HTTPS URL; it is there so the whole
flow runs and is tested on the hub alone.

### Clients: registered by the owner

`mphd mcp oauth new <client> --bot <bot> --tools <list> --redirect <uri>
[--secret]`, on the hub machine, prints a client id (`mphc_` and 32 hex
digits) and, with `--secret`, a client secret (`mphcs_` and 64 hex
digits), shown once. `--redirect` may be given more than once. The owner
types them into the vendor's settings, and copies the redirect URI from
the same page. Bot and tools are fixed here, exactly as for a phase 1
token. `mphd mcp oauth list` shows each client's name, bot, tools, client
id, whether it has a secret, its redirect URIs, how many grants it holds,
when it was made, and whether the hub refuses it (When a bot goes away);
`--json` gives the same as JSON.

Why pre-registration, and not Dynamic Client Registration (RFC 7591) or
Client ID Metadata Documents, though both vendors take those too:

- **DCR** is an unauthenticated endpoint on the internet that makes state
  on the hub. Anyone can register, under any name and any redirect URI, so
  a registration proves nothing about who the client is, and the consent
  request would show a name the caller chose. It needs its own limits and
  clean-up to stay bounded.
- **CIMD** names the client by an HTTPS URL that the hub fetches: an
  outbound request to an address any caller picks, made before the user
  agreed to anything (server-side request forgery, caching, a vendor's
  document changing under a running grant). It identifies the vendor well,
  and is the likely next step if typing a client id proves too awkward.
- **Pre-registration** adds nothing reachable from the internet beyond the
  flow itself, fetches nothing, matches redirect URIs exactly against the
  ones the owner typed, and is the same act as making a phase 1 token: the
  owner on the hub machine decides which agent acts as which bot with
  which tools. Grok Bot takes pre-registered clients, and ChatGPT static
  client credentials. The cost is copying a client id once.

Redirect URIs must be `https`, or `http` to `127.0.0.1` or `[::1]`
(RFC 8252), without a fragment or user; they are compared as strings. A
client is public (PKCE is its proof) unless made with `--secret`; whether
each vendor accepts a client without a secret is not yet tried, hence the
option. Client ids are random rather than readable, so a stranger who
finds the hub's URL cannot start a sign-in for one without having seen it.

### The flow, and consent on a paired device

1. The client sends the browser to `/authorize` with `response_type=code`,
   `client_id`, `redirect_uri`, `state`, `code_challenge`,
   `code_challenge_method=S256`, `scope` and `resource`.
2. The hub checks it. An unknown client or redirect URI is answered on the
   page itself, never by sending the browser anywhere. Anything else wrong
   (no S256, a malformed challenge, an unknown scope, another resource)
   goes back to the redirect URI with `error`, `state` and `iss`. A
   parameter given twice, or longer than 2 KiB, is refused.
3. The page shows a short code (`BCDF-GHJK`, letters without vowels or
   look-alikes) and asks the user to look at their device. The hub raises
   an ordinary approval on the user's devices: title `mcp: let <client> use
   <bot>'s tools`, the code and the tools in the detail, the redirect URI's
   origin as destination. It travels on the devices' pinned channel, so the
   relay can neither read nor forge the answer, and it uses today's
   `Approval` and its answer, with no protocol change. The user approves
   only if the code matches the page in front of them: a sign-in someone
   else started, from their own vendor account with the hub's URL and a
   leaked client id, shows a code the user is not looking at.
4. The page waits (`/authorize/wait?id=<handle>`, each request held up to
   20 s, then shown again with a refresh), and on approval sends the
   browser (`303`) to the redirect URI with a `code`, `state` and `iss`; on
   a denial, or no answer in 10 minutes, with `error=access_denied`. The
   handle is not a credential: the code it leads to is useless without the
   client's verifier.
5. The client redeems the code at `/token` with its `code_verifier` (43 to
   128 unreserved characters, RFC 7636), and its secret if it has one.

At most 4 sign-ins wait for the user at once per hub, and one per client:
a newer one replaces the older and withdraws its approval request, so an
abandoned page cannot lock the owner out. Pending sign-ins and codes live
in the hub's memory only; a restart drops them and the client starts again.

### Codes and tokens

- **Authorization code**: 256 random bits, good for 60 s, single use, bound
  to the client, redirect URI, challenge, scope and resource. Any failed
  check at `/token` burns it. Presenting one a second time revokes the grant
  it gave (RFC 6749 §4.1.2).
- **Grant**: one consent, kept in the hub's store, `mcp-oauth.json`
  (owner-only, locked for each change, beside `mcp-clients.json`). It lasts
  90 days at most, then the user is asked again.
- **Access token**: `mphat_` and 64 hex digits, good for 1 hour (never past
  the grant), for the resource it was issued for only: pointing the hub at
  another relay changes the resource, and old tokens stop working. A new
  one replaces the previous one.
- **Refresh token**: `mphrt_` and 64 hex digits, always issued (ChatGPT
  needs `offline_access`, other clients lose nothing), good for 30 days
  unused, rotated on every use. Presenting the one it replaced ends the
  grant: one of the two holders has a copy. A refresh may ask for less
  scope, never more.

The hub keeps the SHA-256 of every token, code and client secret, never
the secret itself, and compares digests in constant time. The secrets are
256 random bits, so a plain hash suffices: a copy of the store yields
nothing usable. **Nothing goes in the vault.** The vault holds secrets the
hub must present to others (a connector's keys or sign-in); everything here
is presented to the hub, which only verifies it. Tokens are opaque, so
there is no signing key either.

### Revocation

- The client, at `/revoke` (RFC 7009), with an access or refresh token:
  the whole grant ends. The answer is `200` whether or not anything was
  revoked, and a token of another client is left alone.
- The owner: `mphd mcp oauth revoke <client>` (or `mphd mcp token revoke
  <client>`, which takes either kind) removes the client with all its
  grants; the store is read on every request, so its next one is refused.
- `mphd relay mcp off` closes every OAuth endpoint at the relay with
  `/mcp`.
- Grants that ran out are dropped from the store whenever a token is
  issued.

### Beside bearer tokens

- `/mcp`, on loopback and through the relay, takes `mphmcp_` (phase 1) and
  `mphat_` tokens, with the same allow-list, the same `Hub::bot_tool` calls
  and the same approvals naming the client (`mail: send_mail (for chatgpt,
  over MCP)`). An access token works only at the URL it was issued for.
  A client is either kind, and the names share one namespace: `mphd mcp
  token new` and `mphd mcp oauth new` refuse a name the other kind has. A
  Grok Bot set up with a static header never sees OAuth.
- The `401` carries `resource_metadata` (and `error="invalid_token"` when a
  token was given but not taken, an expired one included) only while
  OAuth is on; otherwise it stays `Bearer realm="miniphant"`.
- The consent request is an ordinary `Approval` with the bot set, so it
  needs no protocol change; a bot's own login cannot answer it, as with
  every approval. A newer sign-in of the same client withdraws the older
  request; one unanswered after 10 minutes is withdrawn too.
- Sign-in pages are answered with `Cache-Control: no-store`,
  `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline';
  frame-ancestors 'none'`, `X-Frame-Options: DENY` and `Referrer-Policy:
  no-referrer`; token answers with `Cache-Control: no-store` and `Pragma:
  no-cache`.

### OAuth through the relay

The contract between hub and relay for OAuth, built on both sides
(`relay/src/index.ts`, `relay.rs`). Under the hub's public URL
`https://<relay>/mcp/<hub id>` (`<resource>` below), only where the relay
carries MCP for the hub at all (`SELF_DEPLOYED`, the hub in `HUBS`), else
`404`; while the hub has not turned MCP on, `403`, and `503` while it is
not connected, as for `/mcp`:

**Routes.**

| Path at the relay | Method | Authenticated by | Forwarded as `path` |
| --- | --- | --- | --- |
| `/.well-known/oauth-protected-resource/mcp/<hub id>` | GET | nothing | `/.well-known/oauth-protected-resource` |
| `/.well-known/oauth-authorization-server/mcp/<hub id>` | GET | nothing | `/.well-known/oauth-authorization-server` |
| `<resource>/authorize` | GET | nothing (a browser) | `/authorize` |
| `<resource>/authorize/wait` | GET | nothing (a browser) | `/authorize/wait` |
| `<resource>/token` | POST | client id, secret or PKCE, checked by the hub | `/token` |
| `<resource>/revoke` | POST | client id, secret, checked by the hub | `/revoke` |
| `<resource>` | POST | `Bearer mphmcp_…` or `Bearer mphat_…` | (none, as today) |

Any other method is `405` at the relay, with `Allow`; `GET` on
`<resource>` too, which the hub would refuse the same way. Every route
goes to the hub as an `mcp_request`, with two fields that an older hub
ignores: `path` (the last column; absent for `/mcp` itself) and `query`
(the raw query string, only on the two `/authorize` routes, and only when
there is one; dropped elsewhere). A hub that does not know `path` would
answer an OAuth route as `/mcp`, so the relay forwards OAuth routes only to
a hub that said `"oauth": true` beside `"on": true` in its `mcp` message
(`mphd` always does now); to any other hub they are `404`. The answer
comes back as for `/mcp` (`mcp_head`, `mcp_data`, `mcp_end`), the hub
choosing status and headers; the relay passes on `content-type`,
`cache-control`, `www-authenticate`, `allow`, `retry-after`, and for
OAuth `location` (the `303` of a sign-in), `pragma`,
`content-security-policy`, `x-frame-options` and `referrer-policy`, and
drops any other, cookies among them.

**Headers passed.** Of `authorization`, `accept`, `content-type`,
`mcp-protocol-version` and `origin`, nothing else; the relay never adds
cookies or forwards the client's address. `authorization` goes on only
where it means something: a client token on `<resource>`, and on `/token`
and `/revoke` only `Basic` (the client's id and secret), else `400`. The
documents and sign-in pages get none.

**Unauthenticated, and what the relay checks.**

- The two well-known documents, `/authorize` and `/authorize/wait` carry
  no credential. `/token` and `/revoke` carry the client's own (a public
  client has only its id), so for the relay they are unauthenticated too:
  only the hub can check them.
- `Origin`: refused (`403`) on every route except `/authorize` and
  `/authorize/wait`, which a browser opens by navigation. The hub, on the
  relay path, takes `Origin` there only. On `<resource>`, which only the
  hub refused before phase 3, the relay refuses it as well.
- Body: none on GET routes (else `400`); `/token` and `/revoke` take
  `application/x-www-form-urlencoded` only (else `415`), up to 16 KiB
  (else `413`); `/mcp` keeps `MCP_BODY`.
- Bearer tokens on `<resource>`: `mphmcp_` or `mphat_`, each with 64 hex
  digits, else `401` before the hub. An `mphrt_` refresh token or a client
  secret as a bearer is refused the same way.
- No `Authorization` at all on `<resource>` is a client's first request,
  made to learn where to sign in: to a hub that said `oauth` it goes on,
  without its body, counted as an OAuth request below, and the hub answers
  `401` naming its metadata (while it has a client registered). The relay
  cannot write that answer itself, not knowing whether the hub has a
  client. To any other hub it is `401` at the relay, as before.

**Rate limits**, in memory as today's:

- `<resource>` (MCP): `MCP_RATE` a minute per bearer token, whichever
  prefix. An `mphat_` token is counted on its own like an `mphmcp_`
  token. A client that refreshes gets a new token and so a fresh count;
  each refresh is a `/token` request, counted against the per-hub OAuth
  limit below, so this buys it at most `MCP_OAUTH_RATE` fresh counts a
  minute, and `MCP_OPEN` still holds. The 64-tokens-per-hub cap covers
  both prefixes together.
- The six OAuth routes together, with the first requests without a token:
  `MCP_OAUTH_RATE` (default 30) a minute per hub, and at most 4 at once per
  hub, `429` above (`Retry-After` 60 and 5). `/authorize/wait` holds a
  request up to 20 s, so it counts against the at-once limit while it
  waits; the page reloads on its own.
- `MCP_OPEN` (requests at once per hub) covers every route.

**On the hub**: `Request::relayed` takes `path` and `query` and puts the
path where the loopback listener has it (`/authorize` as `/mcp/authorize`,
the metadata as `/.well-known/…/mcp`), so one `Site` routing serves both.
`relay.rs` keeps a `Site` for the public URL (`mcp_url`, which changes
with the relay host, so tokens of another relay or of loopback are
refused) for as long as it uses that relay, across reconnections, and
passes it to the same code that serves loopback; each site has its own
sign-ins under way. The hub takes `Origin` on the relay path only on the
two sign-in pages. `mphd relay mcp off` closes the OAuth routes with
`/mcp`, at the relay and on the hub.

**Through the relay**, its operator (the owner) sees the codes, tokens and
secrets in transit, as with phase 1 tokens; approvals stay on the pinned
channel.

### Not built yet

Any run with a real ChatGPT or Grok Bot. CIMD is a possible later
addition; DCR is left out by choice. Managing clients and grants from the
app is phase 4.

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

Decided and built: option 1, opt-in per hub (`mphd relay mcp on`), and only
through a relay the owner deployed, so the operator is the owner (Through
your relay, above). Device traffic stays pinned and unreadable; only `/mcp`
changes.

How it works:

- The relay answers `/mcp/<hub id>` only when it is marked self-deployed
  (`SELF_DEPLOYED=true`, which `relay/deploy.sh` sets) and lists the hub in
  `HUBS`; otherwise `404`. At registration it tells the hub so (`"mcp":
  true` in `registered`). An older relay says nothing, and the hub never
  offers it MCP.
- The hub offers MCP (`{"t":"mcp","on":true}`) only while `relay.toml`
  says on, for that relay's host, and the relay offered. The relay keeps
  that in the hub socket's attachment and passes requests on only while it
  is set; every registration starts with it off. The hub also refuses any
  request the relay passes on while it is off.
- A request goes to the hub as `mcp_request` with an id, the method, the
  headers MCP needs (`Authorization`, `Accept`, `Content-Type`,
  `MCP-Protocol-Version`, `Origin`) and the body; the answer comes back as
  `mcp_head`, `mcp_data` pieces of at most 8 KiB and `mcp_end`. A client
  that closes its connection becomes `mcp_cancel`, and the hub drops the
  call and withdraws its approval request, as on loopback.
- The hub answers it with the loopback server's code (`mcp::exchange`):
  the same token check, allow-list, approvals and limits. The relay names
  itself in `Host`, so `Host` is not checked on this path; a request with
  any `Origin` is refused, since no web page has business there, except on
  the two OAuth sign-in pages a browser navigates to.
- The relay refuses, before the hub: a token that is not of the
  `mphmcp_` or `mphat_` form, an `Origin`, a method other than POST, more
  than `MCP_RATE` requests a minute with one token, more than `MCP_OPEN` at
  once, and bodies over `MCP_BODY`. At most 64 tokens are counted per hub
  at a time, so made-up tokens cannot grow its memory. OAuth's routes have
  limits of their own (OAuth through the relay).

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
- `mphd mcp token list [--json]` shows client, bot, tools, when the token
  was made, and whether the hub refuses it, with how to make it again.
- The connection, header, body and time limits under Transport; the
  hub's approval timeout.
- Logs on the hub's standard error: a refused request (no token, or one
  never issued or revoked), each call with client and tool name, a call
  refused for being off the list, a client that went away, a client
  refused because its bot is gone or another, with the revoke and `new`
  commands that make it again. Never a token, never arguments or results.

- Through the relay: `mphd relay mcp off` for every client at once; on the
  relay, requests per minute per token, requests at once per hub, body
  size, and refusing hubs that did not turn MCP on (Exposure).

Next:

- On the hub, per client: 3 approval requests waiting at once, so a client
  cannot flood the user's devices; over that, a tool result that says so.
- When each client was last used, in `mphd mcp token list`, as
  `mphd devices` has it.

## Threat model

What is protected: the bot's connectors and what they reach (mail, files,
accounts), the bot's memory and routines, the user's attention (approval
requests), and the hub's secrets (vault, pairing secrets), which no tool
returns.

| Who | Can | Cannot | Because |
| --- | --- | --- | --- |
| Someone on the internet | nothing (phase 1); with MCP on at the relay, reach `/mcp/<hub id>` | call anything | no port; a 256-bit token is needed; relay limits per token |
| Another process on the hub machine | reach the loopback port | call anything without a token; read tokens | digests only, in an owner-only file |
| A web page in the user's browser | send requests to the loopback port, by DNS rebinding | get an answer, or past the token | `Host` and `Origin` checks; no CORS; token |
| The client's vendor, its model, or a prompt injected into what the model reads | call the client's allowed tools; read what they return; ask the user to approve outward ones | act outward without the user; reach other bots or tools; pay | allow-list; the hub's approvals on the user's devices |
| Whoever copies the token | as the vendor, until revoked | as the vendor | revocation; allow-list |
| The relay operator (phase 2; you, as it must be self-deployed) | read and replay MCP traffic, tokens included; drop it | approve anything; reach the device channel; read device traffic; call tools of a hub that has MCP off | approvals travel over the pinned device channel; the hub refuses relayed requests while off |
| A flood of calls | fill 16 connections; queue approval requests | lock out paired devices (their own listener and limits) | separate listener; relay limits per token and per hub |

Residual risks the owner accepts by making a client: what allowed read
tools return leaves for the vendor; approval fatigue (the request names the
client to help the user tell it apart); a phase 1 token does not expire.
With phase 3: a sign-in started by someone else and approved by mistake
(the code on the page is the guard), and refresh tokens the vendor keeps
for up to 90 days.

## Phases

1. **Built.** Local server, off by default, loopback only; per-client
   bearer tokens with an allow-list (`mphd mcp token new|list|revoke`);
   calls carried out by `Hub::bot_tool` with the client named in
   approvals. Tests: the hub test `mcp_http` (initialize, list and call
   with a token; refusals without a token, with a forged or revoked one,
   for tools off the list, and for a rebinding `Origin`; an outward call
   waiting for approval; a non-loopback address refused) and unit tests of
   the token registry.
2. **Built: through the relay.** `/mcp/<hub id>` on the owner's own relay,
   TLS terminated there, forwarded over the hub's link as control messages;
   opt-in per hub (`mphd relay mcp on|off|status`); relay limits per token
   and per hub. Tests: the hub tests `relay_mcp` (off by default, refused
   for a relay that does not say it is the owner's, the client's tools
   only, an outward call waiting for and denied by the user, a client that
   leaves, a revoked token, off again) and unit tests of the setting; the
   Worker tests "remote MCP" (passed on only once the hub turned it on and
   only from a self-deployed relay, limits per token and at once, device
   pipes unchanged); and a run with `wrangler dev`, the real `mphd` and
   `mph` and curl as the client. Next: a real Grok Bot with a bearer token.
3. **OAuth 2.1. Built, on loopback and through the relay.** Protected Resource and
   Authorization Server Metadata, owner-registered clients (`mphd mcp oauth
   new|list|revoke`), consent on a paired device, PKCE S256, short-lived
   audience-bound tokens, refresh rotation, revocation, kept in
   `mcp-oauth.json`. Tests: unit tests of `oauth_server.rs` and the
   registry, and the hub tests `mcp_oauth` (off until a client is
   registered; the full code flow with PKCE after consent on a device; an
   `mphat_` token reading at once and waiting for approval to send; a
   wrong verifier; a code used twice revoking its grant; refresh rotation
   and reuse detection; revocation by the client and the owner; an expired
   token; a token or request for another resource; an unregistered client
   or redirect URI; consent denied); through the relay, the hub tests
   `relay_oauth` (the whole flow through a scripted relay, metadata naming
   the relay's URL, an `mphat_` token calling tools, `Origin` refused off
   the sign-in pages, a token for another resource refused, refresh and
   revocation, waiting pages counted against the hub's limit, off again)
   and the Worker tests "OAuth through the relay" (routes passed on with
   `path` and `query` only to a hub that serves them, the headers each
   carries, refusals before the hub, the per-hub limits beside each
   token's); and a run with `wrangler dev`, the real `mphd` and `mph` and
   curl as the client. Next: a real ChatGPT.
4. **The app.** Clients listed, made and revoked from a control device
   (a protocol command, refused to bots and read-only devices), and
   2026-07-28 spoken natively.

Decided: option 1 of Exposure, limited to the owner's own relay. Still for
the owner to decide: whether to sign up a Grok Bot account to try phase 2.
