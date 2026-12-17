# Miniphant relay design

Status: milestone 1 built (issue #20): the hub's relay link, the client's
route choice, `mphd relay`, and the relay Worker in [`relay/`](../relay/),
tested in Cloudflare's local runtime. The relay is hosted on `workers.dev`
for now (`relay/deploy.sh` deploys it in one command) and its host can be
moved without pairing again (The relay's host, below); nothing is deployed
yet. Push (section 4) is not built. A self-deployed relay can also serve a
hub's remote MCP endpoint and its OAuth sign-in, off by default (Remote
MCP, section 3; issue #72). Tracks issue #5; the push part serves issue #2.
Prices and limits are as published on 2026-12-10 and linked where used.

## Problem

A device reaches a hub today only at an address it can route to: a Tailscale
address or an open port ([design.md](design.md), Transport). Someone who
installs `mphd` on a Mac at home and wants the phone to work on the train has
to set that up first. A relay removes the step: the hub connects outward, the
phone connects outward, and something in the middle joins the two.

## Goal

- Nothing to configure but the pairing link.
- The relay is not trusted with anything but availability. It cannot read or
  change what passes, and it never learns a secret that opens a hub.
- The direct path stays exactly as it is, and stays preferred.
- The relay is open source and anyone can deploy it. The hosted one adds
  accounts, limits and billing, and holds the push credentials.

## Decisions

| Area | Decision |
| --- | --- |
| Trust | The device–hub TLS 1.3 session, pinned to the hub's certificate, runs unchanged inside the relay's pipe. The relay carries ciphertext. |
| Platform | Cloudflare Workers with one Durable Object per hub, hibernatable WebSockets. |
| Hub identity | The SHA-256 of the hub's certificate, already in every pairing code. The hub proves it holds the certificate's key; no new secret. |
| Device admission | A value derived one-way from the pairing secret's digest. The hub tells the relay which values to admit; revoking removes one. |
| Pipe | One outward WebSocket per hub, shared by its devices; a 4-byte connection id per message; flow control between the two ends, not in the relay. |
| Link | `mphant://[host:port]/<code>[?relay=<host>]`. Links without `?relay` are today's links. The hub tells its devices when its relay changes, and they keep the new host in their link. |
| Route | Direct first; the relay 1.5 s later or at once when there is no direct address. |
| Push | The hub encrypts the notification to the device (RFC 8291); the relay only holds the FCM/APNs sender credentials and forwards ciphertext. |
| State | The pipe keeps none. The hosted service keeps accounts, hub ids and monthly usage counters. |
| Money | Cost follows the hours a pipe is busy, not the bytes. Assumed price US$4 a month; costs US$0.2 to US$1.7 per user. |

## 1. Security model

### What runs through the relay

```
direct   device ── TCP ─────────────────────────────── hub
                   └ TLS 1.3, hub certificate pinned ─┘
                     └ WebSocket, bearer secret, JSON and audio

relayed  device ── WSS ── relay ── WSS ── hub        outer: ordinary web TLS
                   └ TLS 1.3, hub certificate pinned ─┘  inner: unchanged
                     └ WebSocket, bearer secret, JSON and audio
```

The inner session is today's session byte for byte: the client's pinning
verifier (`mphant-client/src/lib.rs`, `Pinned`), the hub's TLS 1.3-only
acceptor (`mphantd/src/identity.rs`), then the WebSocket upgrade carrying the
bearer secret (`mphantd/src/lib.rs`, `handshake`). Only what is underneath
changes: a WebSocket to the relay instead of a TCP socket. The bearer secret
is sent after the hub has proved it holds the pinned certificate's key, inside
that encryption, so the relay never sees it. 0-RTT stays off, as it is now, so
there is nothing to replay.

The outer TLS to the relay uses the public web PKI, checked against root
certificates compiled into the client so that the Android build needs no
platform set-up. It hides the admission value and the metadata from the
network; the content does not depend on it.

**The one exception: remote MCP.** A hub may let its owner's own relay serve
its MCP endpoint for remote agents (`mphd relay mcp on`,
[remote-mcp.md](remote-mcp.md#through-your-relay)). That traffic is not
pinned: the agent's vendor speaks web TLS to the relay, which terminates it
and passes the requests to the hub as control messages on the hub's socket.
The relay reads MCP requests and answers, tokens included, and for an agent
that signs in with OAuth the sign-in pages and token requests beside them.
It is off unless the relay is marked self-deployed (`SELF_DEPLOYED`) and
the hub turned it on; device pipes, and the approvals that travel in them,
consent to a sign-in included, are unchanged.

### What the operator sees

The operator, and Cloudflare under it, sees:

- the account: e-mail address, plan, payment state (hosted only);
- the hub id, which is the certificate fingerprint: a stable name for one
  machine, and the certificate itself at registration;
- the hub's IP address, the Cloudflare location it enters at, and when it is
  connected;
- how many devices are paired (bots excluded) and a stable pseudonym for each
  (its admission value); device names are never sent;
- each device connection: IP address, location, start, end;
- size and timing of every message in both directions. TLS does not pad, so a
  steady 48 kB/s is recognisably a call and a burst is a chat reply;
- the inner TLS ClientHello, whose server name is the constant `mphantd`;
- for push: the device's FCM or APNs token, and the time, size and urgency of
  each notification. Google or Apple see the same.

It does not see machine names, device names, bot names, sessions, prompts,
replies, approvals, audio, app secrets, the pairing secret, or whether a
device is control or read-only.

With remote MCP on, a self-deployed relay also sees every MCP request and
answer in the clear: the client's token, tool names, arguments and results.
With an OAuth client registered it also sees each sign-in: the client's id
(and secret, for a confidential one), the code shown on the agent's page,
authorization codes, and access and refresh tokens. Still none of the
device traffic above, so not whether or where the user consented.

### What a hostile relay can and cannot do

It can drop, delay and throttle; refuse a device or a hub, always or
selectively; cut a call; say a hub is offline when it is not; withhold or
delay a push; send a device junk pushes; replay an old push; record all the
metadata above; let a stranger's bytes reach the hub's TLS listener, which is
what an open port exposes anyway; and fill the hub's connection slots.

It cannot read or alter content, send a command, answer an approval, learn the
pairing secret, pose as the hub to a device or as a device to the hub, or
downgrade the TLS version. Three consequences worth stating:

- **Denial never approves.** An approval nobody answers fails after 15 minutes
  (`APPROVAL_TIMEOUT`); pay is refused and send/share/post/delete still ask.
  A relay that withholds things stops work; it does not cause actions.
- **A cut is visible.** A command whose reply does not arrive fails in the
  client with "connection lost"; it is never reported as done.
- **Rights are unchanged.** Read-only devices stay read-only and bots cannot
  approve, because the hub decides both from the bearer secret inside TLS.

Measures against the things it can do:

- The hub caps relayed connections at 32 of its 64 (`MAX_CONNECTIONS`), so a
  hostile relay cannot lock out devices on the direct path.
- A TLS failure on the relay route is reported as "cannot reach" and retried.
  On the direct route it keeps meaning "pair again" (`Error::Untrusted`). A
  relay must not be able to make the app tell the user to re-pair.
- The app drops a push that fails to decrypt, repeats an id, or is older than
  an hour.

### Checked with a throwaway relay

A proof of concept, kept outside the repository, ran the unmodified `mph` and
`mphd` from this tree through a Worker and Durable Object in Cloudflare's
local runtime (`wrangler dev` 4.173, workerd 1.20261208), with a small adapter
at each end standing in for the changes of milestone 1:

| Case | Result |
| --- | --- |
| Honest relay | `mph sessions`, `bots`, `notify`, `bot new` work. The relay's scan of every relayed byte finds `mphantd` once per connection and never `Bearer` or the secret. |
| Relay flips one bit | `mph`: "cannot decrypt peer's message". The session ends. |
| Relay hands the device to another hub | `mph`: "the hub's certificate does not match the pairing code". The device stops after the first flight; the secret is not sent. |
| Stranger with a made-up secret | Relay answers 403. The hub sees no connection. |
| Another key registers as the hub | Relay closes with 4401. |
| Hub revokes the device | Relay closes the open pipe with 4403 and answers 403 to the next. |
| Hub idle 14 s, then a device connects | The object had left memory; the hub's socket and its admission list were still there. |
| 30 s call, audio echoed back | 1,440,000 B each way arrive bit for bit; 737 and 744 relay messages, 1.9% more bytes than the audio. |

This shows the framing and the security argument hold in the real runtime. It
says nothing about Cloudflare's network: latency, idle timeouts, how often
connections are cut, and the bill are unverified until milestone 2.

### Checked in this repository

Milestone 1 repeats those cases with the code that ships, in two places:

- `crates/mphantd/tests/relay.rs`: the real hub and client against a relay
  scripted in the test, which is honest, flips a bit, cross-wires two hubs,
  stalls, or opens more pipes than the hub allows.
- `relay/test/e2e/run.mjs`: `mphd` and `mph` built from this tree through the
  Worker in `wrangler dev` (4.173.1, workerd 1.20261208), first as deployed,
  then wrapped in `relay/test/e2e/hostile.ts`, which keeps every byte, flips a
  bit or hands the device to another hub. `relay/test/relay.test.ts` checks
  the Worker alone in the same runtime, including every limit.

| Case | Result |
| --- | --- |
| Honest relay | `mph sessions`, `bots`, `notify` work. Of the bytes carried, `mphantd` appears in the clear; `Bearer`, the secret and the notice's text never do. |
| Relay flips one bit | `mph`: "unexpected data from the hub: IO error: cannot decrypt peer's message". The command is not reported done. |
| Relay hands the device to another hub | `mph`: "cannot reach the hub: through the relay: invalid peer certificate". Not "pair again"; the client keeps retrying. The secret never reaches the other hub. |
| Stranger with a made-up secret | Relay answers 403; `mph`: "the relay does not admit this device". The hub sees no connection. |
| Another key registers as the hub, with its own certificate or the hub's | Relay closes with 4401; the hub stays registered. |
| A registration replayed to a new challenge or another relay | Does not verify. |
| Hub revokes the device | The open connection ends; the relay refuses the device with 403 from then on. |
| Hub idle 14 s, then a device connects | The object had left memory; the hub's socket and its admission list were still there. |
| Relay stops passing anything on | The hub sends one window (256 KiB) into the stalled pipe and no more, and keeps serving everyone else. |
| Relay opens 40 pipes | The hub refuses those beyond 32 at once; direct devices still connect. |
| 300 notices of 4 KB up and back | Arrive intact, over four windows each way. |
| Relay keeps its sockets open and passes nothing on | The client's keep-alive ping, which travels inside the pipe, goes unanswered: "the hub stopped answering", then a new connection once the relay recovers. |
| Hub moves to another relay | A device connected through the old relay and one on the direct path both hear the new host; the first comes back through the new relay with the link it was given, no new pairing. A device that was away comes back once the user gives it the new relay by hand. |

The 30-second call of the proof of concept is not repeated: calls need a
speech provider. The pipe carries call audio like any other bytes.

### How a hub authenticates

The hub id is the SHA-256 of the hub's certificate, hex. To register, the hub
answers a challenge with a signature made by the certificate's key:

```
sig = ECDSA(key, "mphant-relay-register-v1\0" || relay host || "\0"
                 || hub id (32 bytes) || nonce (32 bytes))
```

The relay checks that the certificate hashes to the hub id and that the
signature verifies under the certificate's key. `mphd` generates a P-384 key
(read from an identity made by this tree), so the signature is ECDSA P-384
with SHA-384; the relay accepts P-256 with SHA-256 too.

- No new secret and nothing extra in the link: a device already knows the
  fingerprint.
- The id cannot be taken over by anyone without the key, on a relay with no
  accounts at all.
- The relay's host is signed, so a relay cannot pass another relay's
  challenge to the hub and register there in its name.
- The prefix keeps the signature apart from TLS's own, whose signed content
  starts with 64 spaces
  ([RFC 8446, 4.4.3](https://www.rfc-editor.org/rfc/rfc8446#section-4.4.3)).

The hosted relay also asks for a hub token, issued when the hub is enrolled in
an account (section 5). It says who pays; the signature says which hub.

### How a device is admitted

The relay should turn strangers away before they cost the hub a handshake, yet
must not hold anything that opens a hub. The hub stores `d = SHA-256(secret)`
for each device (`devices.rs`) and never the secret. Both ends can compute:

```
admit    = SHA-256("mphant-relay-admit-v1\0" || d)     device → relay, bearer
verifier = SHA-256(admit)                              hub → relay, the list
```

The device sends `admit` in the `Authorization` header of its connect request.
The relay hashes it and looks in the list the hub gave at registration.

- `admit` is one-way from `d`, and `d` from the secret. The relay cannot go
  back, and `admit` is worth nothing at the hub, which wants the secret.
- The relay holds verifiers only, and only in memory tied to the hub's open
  socket. They vanish when the hub disconnects.
- A device needs no account and no key of its own.
- Bots (`bot:<name>` devices) connect over loopback and are left out of the
  list.

### Revocation

`mphd revoke` rewrites the registry; the hub already watches it
(`watch_devices`). On a change it sends the relay the new list, and the relay
closes pipes whose verifier is gone and refuses new ones. This is tidiness and
abuse control, not the security boundary: the hub drops a revoked device's
connections itself within a second and refuses its secret, whatever the relay
does. A hub is taken off a relay with `mphd relay off`; the hosted service can
also drop a hub id from an account.

### Abuse limits

Enforced by the relay, per hub. Starting values:

| Limit | Value | Why |
| --- | --- | --- |
| Admitted devices | 32 | 1 KB of list; more is not a personal setup |
| Open pipes | 8 | several devices at once |
| Frame | 1 MiB, else close 4400 | the inner protocol's own cap |
| Rate per pipe | 256 kB/s averaged over 10 s | a call needs about 100 kB/s both ways |
| Volume | 20 GB a month | about 56 hours of calls |
| Busy pipe time | 300 h a month | the real cost driver, section 2 |
| Connect attempts | 30 a minute per IP and hub | rate limiting rules apply to the upgrade request ([WebSockets](https://developers.cloudflare.com/network/websockets/)) |
| MCP requests | 60 a minute per client token, 16 at once per hub, 1 MiB each; 64 tokens counted per hub | remote MCP only; `MCP_RATE`, `MCP_OPEN`, `MCP_BODY` |
| OAuth requests | 30 a minute and 4 at once per hub, within the 16; 16 KiB per token or revocation form | remote MCP sign-in only, whose routes carry no token to count by; `MCP_OAUTH_RATE` |
| Push | 1,000 a day per hub, 60 an hour per device | FCM itself allows 240 a minute per device ([quotas](https://firebase.google.com/docs/cloud-messaging/throttling-and-quotas)) |

The relay is not an open proxy: a pipe only ever joins a device to the hub
whose pairing secret it holds. A device that knows a hub id can learn whether
that hub is online (503 or 403); the id is known only to devices that were
once paired and to the relay.

**Decision.** Pinned TLS inside the pipe, hub identity from the certificate
key, admission derived from the stored digest, revocation by list. The relay
is trusted for availability only, and the hub keeps half its connection slots
out of its reach.

## 2. Architecture on Cloudflare

### What was considered

**Workers and Durable Objects with WebSocket hibernation.** A Worker accepts
the upgrade and hands it to the Durable Object named after the hub id. The
object holds the hub's socket and its devices' sockets and copies messages
across. Hibernation lets it leave memory while sockets stay connected to
Cloudflare, and an object that may hibernate is not billed
([pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/),
[WebSockets](https://developers.cloudflare.com/durable-objects/best-practices/websockets/)).
Fits: one small script, deployable by anyone with `wrangler deploy`, Durable
Objects exist on the free plan, no charge for bytes.

**Cloudflare Tunnel.** Needs `cloudflared` beside `mphd` and a domain on
Cloudflare. A published hostname terminates TLS at Cloudflare, so the pinned
session would need the same TLS-in-WebSocket change anyway; raw TCP needs
`cloudflared` on the client too, and the documentation points long-lived
connections elsewhere
([routing](https://developers.cloudflare.com/tunnel/concepts/routing/)). An
account has 1,000 tunnels. It gives no place for accounts, limits or push
without a Worker in front. Rejected.

**Realtime TURN.** US$0.05 per GB sent to clients, first 1,000 GB a month free
([TURN](https://developers.cloudflare.com/realtime/turn/),
[pricing](https://developers.cloudflare.com/realtime/sfu/pricing/)). An hour
of call audio both ways is 0.35 GB, so US$0.017. It relays for WebRTC clients:
using it means ICE, TURN and DTLS or QUIC in the hub and both apps, a second
transport beside the one that exists. The Realtime SFU would also see the
audio. Rejected for now; worth another look only if calls over TCP through the
relay prove too laggy on mobile links.

**Spectrum.** Arbitrary TCP needs an Enterprise plan
([Spectrum](https://developers.cloudflare.com/spectrum/)). Rejected.

**Containers.** A Rust pipe in a container has to stay up to hold sockets:
256 MiB at US$0.0000025 per GiB-second is US$1.62 a month each, plus US$0.025
per GB out ([pricing](https://developers.cloudflare.com/containers/pricing/)).
Nothing hibernates. Rejected.

### How it fits the limits

| Question | Answer |
| --- | --- |
| Message size | A Worker receives WebSocket messages up to 32 MiB ([limits](https://developers.cloudflare.com/durable-objects/platform/limits/)). Pipe frames are at most 64 KiB, and the relay closes at 1 MiB. |
| Does raw TLS in WebSocket work | Yes. TLS is a byte stream; where it is cut into messages does not matter. Checked above. |
| CPU | 30 s per event, renewed by every message ([limits](https://developers.cloudflare.com/durable-objects/platform/limits/)). Forwarding one message is a copy. The registration signature is the only real work. |
| Throughput | One object takes about 1,000 requests a second (soft limit, same page). A call is 100 to 125 messages a second, so several at once fit. |
| Duration | No wall-clock limit while a client stays connected ([limits](https://developers.cloudflare.com/durable-objects/platform/limits/)). |
| Idle | Cloudflare closes a WebSocket with no data in either direction "for a period of time" and tells you to send pings ([WebSockets](https://developers.cloudflare.com/network/websockets/)). Protocol pings are answered by the runtime without waking the object and are not billed ([WebSockets](https://developers.cloudflare.com/durable-objects/best-practices/websockets/), [pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)). |
| Per-socket state | 16,384 bytes of attachment survive hibernation; 10 tags of 256 characters; 32,768 sockets per object ([WebSockets](https://developers.cloudflare.com/durable-objects/best-practices/websockets/), [state](https://developers.cloudflare.com/durable-objects/api/state/)). A hub's 32 verifiers are 1.4 KB. |

### Eviction, restarts and deploys

Three different things happen to an object:

- **Hibernation**, after 10 s with no event: memory is dropped, sockets stay
  ([lifecycle](https://developers.cloudflare.com/durable-objects/concepts/durable-object-lifecycle/)).
  The relay keeps everything it needs in socket attachments and tags (role,
  connection id, verifier, the hub's list), so nothing is lost. It sets no
  timers, which would prevent hibernation.
- **Shutdown**, when Cloudflare updates the runtime or moves the object: its
  WebSockets are closed (same page). Runtime updates give open connections up
  to 20 minutes and may cut them sooner
  ([limits](https://developers.cloudflare.com/workers/platform/limits/#runtime-updates)).
  Every pipe of that hub ends; the inner TLS sessions end with it and cannot
  be resumed, which is right, because a spliced stream must not be accepted.
  The hub registers again; devices reconnect. A call in progress ends with
  "the connection to the machine was lost", as it does today on any drop.
- **Our deploys**: an active object keeps its code until it hibernates, for at
  most `max_delay`, default 300 s
  ([code updates](https://developers.cloudflare.com/durable-objects/deployments/durable-objects-code-updates/)).
  The relay deploys with `max_delay` 3,600 s, so a deploy does not cut calls
  shorter than an hour.

How often shutdowns happen is not published. Milestone 2 measures it.

### Regions and latency

An object is created near the first request that reaches it and does not move
afterwards; a `locationHint` can steer it at creation
([data location](https://developers.cloudflare.com/durable-objects/reference/data-location/)).
A hub's object is created by the hub's first registration, since no link
names a relay before `mphd relay` has registered there, so it sits near the
hub. Traffic goes device → nearest Cloudflare site → the
object's site → hub. With the object in the hub's region the detour is the
two entries into Cloudflare's network. No number can be given without a
deployed relay; for a call, the speech model's own delay will be the larger
part. Two limits to know:

- The path is two TCP connections. A lost packet on a mobile link stalls
  everything behind it, exactly as on the direct path.
- A laptop hub that moves continents keeps its object where it was first
  registered. If that matters, the object's name gains a generation the hub
  can bump.

### Costs

Rates: Workers Paid is US$5 a month and includes 10 million requests, then
US$0.30 per million; no charge for bytes, and WebSocket messages through a
Worker are not requests
([Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/)).
Durable Objects include 1 million requests, then US$0.15 per million, with
incoming WebSocket messages counted 20 to 1 and outgoing ones free; and
400,000 GB-s of duration, then US$12.50 per million, charged at 128 MB while
the object is running and not while it may hibernate
([DO pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)).
Usage past the included amount is rounded up to the next million units.

So a busy object costs 0.128 GB-s per second, and a message costs
US$0.0000000075.

**An hour of call.** 24 kHz mono 16-bit is 48,000 B/s each way: 172.8 MB an
hour each way, 345.6 MB if both sides sounded the whole hour. The apps send
20 ms pieces, 50 a second; assume the same from the model. The proof of
concept counted 1.23 relay messages per piece (handshake, text and credit
included); take 1.25.

```
messages   2 × 50/s × 3,600 s × 1.25 = 450,000 → ÷20 = 22,500 requests = $0.0034
duration   3,600 s × 0.128 GB        = 460.8 GB-s                      = $0.0058
                                                              an hour ≈ $0.009
```

With framing (about 31 B per 960 B piece) that hour is 0.357 GB, so US$0.026
per GB at this piece size.

**Per GB in general.** Bytes are free; messages and time are not. A bulk
transfer in 16 KiB records is 61,035 messages a GB (US$0.0005) and, at
1 MB/s, 1,000 s of object time (US$0.0016): about US$0.002 per GB. Between
that and the US$0.026 of audio, the size of the pieces decides.

**An idle hub that is always connected.** Its object hibernates: no duration.
Pings are free. What is left is registering again after a cut: one Worker
request, one object request and one message. At 10 cuts a day that is 300
Worker requests and 315 object requests a month, US$0.0001. A thousand idle
hubs cost US$0.14 a month.

**A device connected while agents work.** This is the number that matters.
The hub publishes the session list at most every 150 ms (`DEBOUNCE`); while
that happens the object never gets its 10 quiet seconds and is billed
throughout: US$0.0058 an hour plus US$0.0002 of messages.

| Use in a month | Object hours | Cost |
| --- | --- | --- |
| Hub online, nobody connected | 0 | $0.0001 |
| App open an hour a day | 30 | $0.18 |
| 5 hours of calls | 5 | $0.05 |
| 3,000 pushes | – | $0.001 |
| **Typical: the four above** | 35 | **$0.23** |
| Phone connected all day, agents busy 8 h a day | 240 | $1.43 |
| The same, plus 30 hours of calls | 270 | **$1.70** |
| Phone connected and busy all month | 720 | $4.28 |

The included amounts cover 868 busy hours and 20 million messages (44 call
hours) a month across the whole service, so the first users cost the US$5
floor and nothing else.

Two things follow. The limit that protects the service is busy hours, not
GB. And the Android app's permanent background connection (design.md, Android
client) must not run over the relay: push replaces it there (section 4), and
it stays as it is on the direct path.

If duration ever dominates the bill, several hubs can share one object: the
charge is per running object, however many sockets it holds. That trades away
isolation and placement near the hub, so not now.

**A personal relay on the free plan.** 100,000 object requests and 13,000 GB-s
a day ([DO pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)):
28 hours of object time a day, which one hub cannot use up, and 2 million
messages, which is 4.4 hours of calls a day. A self-deployed relay costs
nothing, provided the Worker's part of an upgrade fits the free plan's 10 ms
of CPU ([Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/));
it only routes, and milestone 2 confirms it.

**Decision.** Workers with one hibernating Durable Object per hub, created at
the hub's registration, stateless apart from socket attachments, deployed with
a one-hour deferral. Tunnel, Spectrum, Containers and the SFU are rejected;
TURN is kept in mind for audio only.

## 3. Protocol

All relay endpoints are under `wss://<relay>/v1/`. JSON objects may carry
fields the reader does not know and must ignore; unknown message and frame
types are ignored. A relay that changes incompatibly serves `/v2/`.

### Hub registration

```
hub   GET /v1/hub/<hub id>            Upgrade: websocket
                                      Authorization: Bearer <hub token>   hosted only
relay {"t":"challenge","nonce":"<32 bytes, base64>","v":1}
hub   {"t":"register","v":1,"cert":"<DER, base64>","sig":"<r||s, base64>",
       "admit":["<verifier, base64>", …]}
relay {"t":"registered","limits":{"pipes":8,"frame":65536,"rate":256000,"period_ms":10000}}
```

A pipe that carries more than `rate` bytes a second one way, averaged over
`period_ms` (10 s when absent), is closed with 4429. The hub paces each
relayed pipe to stay under: it writes no faster, and grants the device credit
no faster, so a large archive goes at the relay's rate instead.

On failure the relay closes with 4401. A newer registration for the same hub
closes the older socket with 4409: a hub that lost its network comes back
before the old socket has been noticed dead. While registered:

| From | Message | Meaning |
| --- | --- | --- |
| hub | `{"t":"admit","set":[…]}` | The devices that may connect now. Replaces the list; pipes of devices no longer in it are closed with 4403. |
| relay | `{"t":"open","c":n}` | A device was admitted as connection `n` (a random non-zero u32). |
| either | `{"t":"close","c":n}` | Connection `n` is over. |

`registered` carries `"mcp": true` from a relay that may serve the hub's
remote MCP; the messages for it are under Remote MCP.

### Remote MCP

Off unless both sides opt in. The relay must be marked as deployed by its
hubs' owner (`SELF_DEPLOYED=true`; `relay/deploy.sh` sets it) and list the
hub in `HUBS`; it then says `"mcp": true` in `registered`, and serves:

```
client  POST https://<relay>/mcp/<hub id>
        Authorization: Bearer mphmcp_<64 hex> | Bearer mphat_<64 hex>
relay   the hub's answer; or 404 not served or not self-deployed,
        403 MCP off for this hub, 503 hub offline,
        401 not a token, 429 over a limit, 413 too large
```

Beside it, for a hub that serves OAuth, the relay passes on the two
metadata documents (`/.well-known/oauth-protected-resource/mcp/<hub id>`
and `/.well-known/oauth-authorization-server/mcp/<hub id>`), the sign-in
pages (`/mcp/<hub id>/authorize` and `/authorize/wait`) and the token and
revocation endpoints (`/mcp/<hub id>/token` and `/revoke`). A request to
`/mcp/<hub id>` with no `Authorization` at all goes on to such a hub too,
without its body, so that the hub's `401` can name its metadata. The
routes, the methods, headers and bodies each takes, and what the relay
refuses before the hub are in
[remote-mcp.md](remote-mcp.md#oauth-through-the-relay).

The hub, while `mphd relay mcp on` holds for this relay's host and the
relay offered, sends `{"t":"mcp","on":true,"oauth":true}`, and
`{"t":"mcp","on":false}` when turned off. `oauth` says the hub tells the
OAuth routes apart by `path`; the relay passes them on to no other hub
(`404`), so a hub older than that never answers one as `/mcp`. Every
registration starts off. While on:

| From | Message | Meaning |
| --- | --- | --- |
| relay | `{"t":"mcp_request","r":n,"method":…,"headers":{…},"body":"…"}` | One request, as request `n` (a random non-zero u32). Only `authorization`, `accept`, `content-type`, `mcp-protocol-version` and `origin` are passed on. On an OAuth route it also has `path` (`/authorize`, `/token`, `/.well-known/oauth-protected-resource`, …) and, on the two sign-in pages, `query`, the raw query string. |
| relay | `{"t":"mcp_cancel","r":n}` | The client went away; the hub drops the call. |
| hub | `{"t":"mcp_head","r":n,"status":200,"headers":{…}}` | The answer's status and headers. |
| hub | `{"t":"mcp_data","r":n,"data":"…"}` | The next piece of the body, at most 8 KiB, so the message stays under the frame limit. |
| hub | `{"t":"mcp_end","r":n}` | The answer is complete; without a head first, the client gets 502. |

The hub answers as its loopback MCP server does (token, allow-list,
approvals on the user's devices, OAuth for the relay's public URL, a
resource of its own whose tokens are good there only), refuses every
`mcp_request` while it has not said on, and never offers MCP to a relay
that did not say `mcp`, so an older relay never sees these messages.
Requests travel as text on the hub's socket and never touch a device pipe.
A hub's socket going away fails the requests still waiting with 502.

### Device connect

```
device  GET /v1/hub/<hub id>/connect   Upgrade: websocket
                                       Authorization: Bearer <admit, base64url>
relay   101, or 403 not admitted, 503 hub offline, 429 over a limit
```

After 101 the device sends the TLS ClientHello. The hub, on `open`, runs its
ordinary `handshake` and `serve` on the pipe, with the ordinary 10 s
handshake timeout.

### Frames

Text messages are control, binary messages are pipe data.

```
device ⇄ relay    type:u8 | payload
hub ⇄ relay       c:u32 big-endian | type:u8 | payload

type 0  DATA      payload is the next bytes of the TLS stream, at most 64 KiB
type 1  CREDIT    payload is a u32 big-endian: bytes the sender may send on top
```

The relay adds or strips `c` and reads nothing else. One socket per hub rather
than one per device connection: half the sockets, and a device connects
without waiting for the hub to dial.

**Flow control** is between hub and device, because a Worker has no way to
push back: `send()` queues in memory. Each direction of a pipe starts with a
window of 256 KiB; the receiver grants more with CREDIT after it has consumed
64 KiB. A sender out of window stops reading from its TLS layer, which gives
the hub the same back-pressure a slow TCP connection gives it today: audio is
dropped rather than played late (`CALL_BACKLOG`) and a device that falls
behind is closed (`EVENT_BACKLOG`). The relay never buffers more than 512 KiB
for a pipe and does not have to be trusted to behave.

Writes are not delayed to merge them: one TLS write is one frame. That keeps
audio at the delay it has today and gives the message counts of section 2.

### Keep-alive and reconnection

- Hub and device send a WebSocket protocol ping to the relay every 30 s and
  treat 70 s without a pong as a dead link. These cost nothing and do not
  wake the object.
- The hub reconnects after 1 s, doubling to 30 s, with ±20% jitter so that a
  Cloudflare restart does not bring every hub back in the same second. It
  sends the admission list again on each registration.
- A device uses its existing loop (`FIRST_RETRY` 1 s to `SLOWEST_RETRY` 30 s)
  and chooses a route on every attempt.
- When the hub's socket ends, the relay closes that hub's pipes with 1001.
  When a device's socket ends, the relay sends `close` to the hub.
- There is no end-to-end ping in the first version: a hub that vanishes
  without closing is noticed when Cloudflare gives up on its socket. How long
  that takes is not documented and is measured in milestone 2; an inner ping
  every 30 s would cost US$0.001 a month per pipe if it is needed.

### The pairing link

```
mphant://100.64.0.7:4747/mph1.<fingerprint>.<secret>                  today, unchanged
mphant://192.168.1.20:4747/mph1.<fp>.<secret>?relay=relay.example     direct, then relay
mphant:///mph1.<fp>.<secret>?relay=relay.example                      relay only
```

`relay` is a host with optional port; the relay always speaks `wss` under
`/v1`, except a relay on the device's own machine (`localhost`, `127.x`,
`[::1]`), spoken to with plain `ws` so that one can be tried locally; the
session inside is pinned TLS either way. A link needs an address, a relay,
or both. Other query parameters are ignored. The hub id is not in the link:
it is the fingerprint.

- Every link valid today parses as before and connects as before.
- A client from before this change rejects the new forms with "not a
  Miniphant pairing code" rather than misreading them: its parser finds text
  after the secret, or an empty address.
- `mphd pair` adds `?relay=` when the hub has a relay configured, and leaves
  the address out when the hub listens on loopback only. `--addr` still names
  a direct address. A relay host adds about 30 characters to a QR code of
  about 160.

### The relay's host

The relay's host is in every link, so it would be fixed for good if the hub
could not change it. From protocol 8 a device asks, right after it is
welcomed on either route, with `Command::FollowRelay`; the hub answers with
`ServerMessage::Relay { host }` and sends it again whenever `relay.toml`
changes. Only devices that ask hear it, so a client from before never
receives a message it cannot read. The device uses the host from its next
attempt on and the app stores the link with it in place of the old one.

- A hub that moves announces the new host first and keeps its link to the
  old relay up for three seconds more, so a device connected through that
  relay hears where to go before the relay drops it.
- A device that was away during the move still has the old host. The user
  can give each machine a relay in the app's settings, which is used over
  the one in the link and the one the hub names.
- The announcement comes from the hub inside the pinned session, and the
  host, announced or typed, gets what every relay gets: the pinned session
  as ciphertext. A wrong host can make the hub unreachable through it;
  `Untrusted` stays final on the direct route only.
- A host that is not a relay host is ignored, and so is "no relay" for a
  link without an address, which would leave the device no way to the hub.

### Choosing a route

Per connection attempt, in `mphant-client`:

1. With a direct address, start the direct attempt.
2. With a relay, start the relay attempt 1.5 s later, or at once if there is
   no direct address or the direct attempt has already failed.
3. The first attempt to receive the hub's `Welcome` wins; the other is
   dropped. On a network where the hub is reachable, direct finishes well
   inside 1.5 s and the relay is never contacted.
4. The route stays until the connection ends. `reconnect()`, which the apps
   call when the network changes, also probes the direct address while on the
   relay and moves over if it answers and no call is running.

Errors: `Rejected` (the hub refused the secret, inside the pinned session) is
final on either route. `Untrusted` is final on the direct route only. Every
refusal by the relay itself is `Unreachable` with the reason, and is retried.

### Hub and client changes, by name

As built in milestone 1:

- `mphant-protocol`: `PairingLink` has `relay: Option<String>` and accepts an
  empty `addr`; module `relay` with `admission`, `verifier`, `bearer`,
  `registration`, `url`, the frame types (`DATA`, `CREDIT`), the window
  (`WINDOW`, `GRANT`, `MAX_DATA`), the control messages (`Control`) and the
  close codes. `Welcome` has `features: Vec<String>` with a serde default;
  a hub with a relay set names `FEATURE_RELAY` there. No command was added,
  so `PROTOCOL_VERSION` is unchanged; a client sends a new command only when the
  feature is listed, because a hub from before closes the connection on a
  command it cannot parse.
- `mphant-client`: `Connection::open(&PairingLink)` chooses the route,
  `Connection::connect` is the direct path as before, `connect_relay` the
  relayed one; both run the same pinned TLS and upgrade over any byte
  stream. `Connection::route()` and `Client::route()` say which (`Route`);
  `Client::start` and `Client::start_with` take the link. Module `pipe` is the framed stream with
  credit, shared with the hub; module `relay` opens the outer WebSocket with
  root certificates compiled in.
- `mphantd`: `handshake` and `serve` are generic over the byte stream;
  module `relay` is the link task; `<home>/relay.toml` holds the relay,
  `<home>/relay-state` what the running hub last reported;
  `mphd relay <host>`, `relay off`, `relay status`, `relay id`. The hub
  follows `relay.toml` within a second, so none of these needs a restart.
- `mphant-ffi`, additions only: `pairing_link_relay(link) -> Option<String>`,
  `Hub::route() -> Route` (`None`, `Direct`, `Relay`).
  `pairing_link_address` returns the relay's host when a link has no
  address. No callback was added, so app code keeps compiling. For section
  4, `Hub::set_push(target)` comes later.
- Moving the relay (protocol 8): `Command::FollowRelay`,
  `ServerMessage::Relay`, `relay::host` for hosts as people paste them;
  `Client::set_relay` and `Observer::relay_changed`; in the FFI
  `relay_host`, `Hub::set_relay` and `HubObserver::relay_changed`, which the
  apps implement. The hub's `relay` is a `watch` that every connection that
  follows it subscribes to.
- Remote MCP (#72): `Control::Registered` has `mcp`; `Control::Mcp` (with
  `oauth`), `McpRequest` (with `path` and `query` for OAuth's routes),
  `McpCancel`, `McpHead`, `McpData`, `McpEnd`, `MCP_CHUNK` and
  `relay::mcp_url`. No device command changed, so `PROTOCOL_VERSION` is
  unchanged. In `mphantd`, `relay.toml` has `mcp = true` while on,
  `relay-state` notes whether the relay offered it, `mphd relay mcp
  on|off|status`, and `mcp::exchange` answers loopback and relayed requests
  alike: `mcp::Request::relayed` puts an OAuth route's path where the
  loopback listener has it, and the relay link keeps an
  `oauth_server::Site` for the relay's public URL across reconnections.

## 4. Push notifications

### Why the relay is involved at all

A hub can reach the internet, so it could call FCM itself. It cannot, because
sending needs the service-account key of the Firebase project the app was
built for ([HTTP v1](https://firebase.google.com/docs/cloud-messaging/send/v1-api)),
and that key cannot ship in open-source software. The same holds for the APNs
signing key. The push gateway is the part of the relay that holds those keys.
It is independent of the pipe: a hub reached over Tailscale can use it too.

### What FCM asks for

- Maximum payload 4,096 bytes
  ([message types](https://firebase.google.com/docs/cloud-messaging/customize-messages/set-message-type)).
- Encrypt sensitive content end to end yourself; FCM does not
  ([encryption](https://firebase.google.com/docs/cloud-messaging/encryption)).
- Show the notification from the payload at once and do not call a server
  first; high-priority messages that do not lead to a visible notification
  get demoted, judged over 7 days
  ([priority](https://firebase.google.com/docs/cloud-messaging/android-message-priority)).

So "wake the app, let it connect and fetch" is the wrong shape. The content
travels in the push, encrypted to the device.

### Design

**Subscribing.** The device makes a P-256 key pair and a 16-byte auth secret,
as in Web Push ([RFC 8291](https://www.rfc-editor.org/rfc/rfc8291)), and
keeps the private key in the platform key store. Over its paired session it
sends a new command, only to hubs that list the `push` feature:

```
Command::SetPush { push: Option<PushTarget> }
PushTarget { service: "fcm" | "apns" | "webpush",
             target: <FCM token | APNs token | endpoint URL>,
             p256dh, auth, kinds: [..] }
```

The hub stores it with the device in `devices.json`; revoking the device
removes it. Bots never subscribe. `kinds` is the Settings switch of issue #2,
applied at the hub so that a kind turned off does not wake the phone.

**What the hub sends.** For a device that subscribed and has no live
connection, when an approval appears, a session becomes blocked or finishes, a
bot's reply is complete, a notice is sent or a routine reports, the hub builds
at most 2,048 bytes of JSON:

```
{"v":1,"id":"approval:17","kind":"approval","at":1765432100,
 "title":"…","body":"…","more":false,"ref":{…}}
```

and encrypts it with RFC 8291 (`aes128gcm`), which adds 103 bytes. Base64
makes 2,868 characters, inside FCM's and APNs' 4 KB. When the thing is
answered elsewhere the hub sends `{"kind":"clear","id":…}` at normal urgency.

**What the relay forwards.**

```
POST https://<relay>/v1/push
Mphant-Signature: <ECDSA by the hub's certificate key over
                   "mphant-relay-push-v1\0" || relay host || "\0" || SHA-256(body)>
{"hub":"<hub id>","cert":"<DER>","at":…,"service":"fcm","target":"<token>",
 "urgency":"high","ttl":900,"topic":"<opaque, ≤32 chars>","body":"<ciphertext>"}
```

The relay verifies the signature as at registration, checks `at` is within
two minutes, applies the hub's limits, and calls FCM with a data message,
`android.priority` high for everything but `clear`. It stores nothing. It
sees the hub id, the token, the time, the size and the urgency.

**What the notification shows.** The app decrypts in `onMessageReceived`,
with no network, and posts the real title and body at once. If decryption
fails it posts nothing. There is no placeholder to replace: by the time
anything is on screen it is the content. A fixed sentence, "Something is
waiting for you", exists for two cases where the platform demands text from
the server: FCM's `AndroidConfigV2`, a preview API whose `remote_notification`
with `mutable_content` gives the app 20 s to substitute the decrypted text and
shows the server's fallback otherwise
([v2](https://firebase.google.com/docs/cloud-messaging/send/v2-api)), and
APNs, where a notification service extension does the same. The sentence is
the same for every push, so it tells nobody anything.

**Allow and Deny.** The notification offers them only when the device has
control and `more` is false, meaning the whole detail is on screen: nobody
approves arguments they could not read. Tapping connects (direct, then
relay), checks the approval is still pending, and sends `Decide`. Otherwise
the notification opens the app.

**Without Google.** With `service: "webpush"` the hub posts the same
ciphertext to the endpoint itself: this is
[UnifiedPush](https://unifiedpush.org/developers/intro/), which uses Web
Push between server and distributor, and needs no relay. It is the documented
alternative issue #2 asks for, and it is built first because it needs no
credentials to test. The hub accepts `https` endpoints only, and only from
control devices, since it will make requests to a URL a device chose.

**APNs, later.** Same payload, `apns-push-type: alert`, priority 10, 4 KB
limit, `apns-collapse-id` of at most 64 bytes, over HTTP/2
([APNs](https://developer.apple.com/documentation/usernotifications/sending-notification-requests-to-apns)).
Whether a Worker's `fetch` reaches APNs must be tried before promising it.

**On iOS.** The iOS app (`ios/`) notifies only while it runs: its hub
connections feed the same `NotificationPlanner` as the Mac's, posted as local
notifications. Once iOS suspends it, nothing arrives until it is opened.
Push closes that gap with the payload above:

- The app calls `registerForRemoteNotifications`, and sends
  `SetPush { service: "apns", target: <device token> }` with its P-256 key and
  auth secret. The target also names the environment (`sandbox` for a build
  from Xcode, `production` for TestFlight and the App Store), because the
  token is valid on one APNs host only; `apns-topic` is the bundle id,
  `dev.miniphant.ios`.
- The relay sends `{"aps":{"alert":{"title":"Miniphant","body":"Something is
  waiting for you"},"mutable-content":1,"thread-id":<machine>},"m":<ciphertext>}`.
- A notification service extension decrypts `m` and replaces the title and
  body within its 30 s; if it cannot, the fixed sentence stays. Its private
  key is in a Keychain access group the app and the extension share, under
  a service of its own beside the pairing links' (`dev.miniphant.ios.pairing-link`).
- Allow and Deny keep `.authenticationRequired`, as the local notifications
  already do: approving from a locked phone needs it unlocked.
- `clear` goes as a background push (`content-available`, priority 5) on
  which the app withdraws the delivered notification by its `id`.

None of it works unsigned. The owner's steps: a paid Apple Developer Program
membership (a free personal team cannot use the Push Notifications
capability), the `aps-environment` entitlement and an App Group for the app
and the extension, an APNs auth key (`.p8`) stored as a relay secret, never
in the repository.

**Cost.** One Worker request and a signature check per push. FCM is listed
at no cost ([Firebase pricing](https://firebase.google.com/pricing)).

**Decision.** End-to-end encrypted payloads with RFC 8291, subscription
handed to the hub over the paired session, a stateless gateway that only adds
the sender credential, UnifiedPush served by the hub directly. The relay and
Google see that something happened and when, never what.

## 5. Service

### Self-deployed

The repository has a `relay/` directory: one Worker, one Durable Object
class, a `wrangler` configuration, and a deploy guide
([relay/README.md](../relay/README.md)). `relay/deploy.sh <hub id> …`
deploys it as `miniphant-relay.<subdomain>.workers.dev` and prints the host
for `mphd relay`. No accounts and no database. It is closed by default: a
`HUBS` variable lists the hub ids it serves (`mphd relay id` prints one),
because an open relay on the internet will be found; `deploy.sh` passes the
list with every deploy and keeps it out of the repository. It also marks
the deployment `SELF_DEPLOYED`, the one kind of relay a hub may turn remote
MCP on for (section 3, Remote MCP). Limits are variables. Push through it
needs the deployer's own Firebase project and an app built for it;
otherwise UnifiedPush. It fits Cloudflare's free plan (section 2).
Self-hosting stays free and complete.

**Until the hosted service exists** the relay Miniphant runs is a
self-deployed one on `workers.dev`, closed by the same list: the open relay
with limits per account needs the accounts of section 5, Hosted, which are
not built. Moving it to a domain later costs no pairing (section 3, The
relay's host).

### Hosted

**Accounts.** An e-mail address and a sign-in link; no passwords. One D1
database:

| Table | Holds |
| --- | --- |
| accounts | id, e-mail, created, plan, state, the billing provider's customer id |
| hubs | hub id, account, enrolled, last day seen |
| usage | hub, month, bytes, busy seconds, pushes |

**Enrolling a hub.** `mphd relay login` shows a short code and a URL. The
user opens it in any browser, signs in, and confirms the code; the hub
receives a hub token and keeps it in the vault. The apps start the same thing
through the hub (a command that returns the URL and code) and open the
browser, so sign-up from an app is two taps and an e-mail. The token is never
shown, logged or put in error text.

**Plans.** Assumptions until the owner decides:

| | Free account | Relay |
| --- | --- | --- |
| Price | 0 | US$4 a month |
| Push | 500 a day | 1,000 a day per hub |
| Pipe | – | 3 hubs, 8 pipes, 300 busy hours, 20 GB a month |

Push for free because it costs a tenth of a cent a month and is what makes
pairing a phone worthwhile on any path; the pipe is what is sold. Past a
limit the relay refuses new pipes with 429 and a reason the app shows; it
does not bill overage.

**Billing.** Options: Stripe, 3.6% for cards in Japan plus 0.7% for
subscriptions, with tax handling left to us, or its merchant-of-record
product listed at 3.5% ([Stripe](https://stripe.com/en-jp/pricing); whether
that is on top of the card fee needs checking); or a merchant of record such
as Paddle at 5% + US$0.50, which sells in its own name and remits tax
everywhere ([Paddle](https://www.paddle.com/pricing)). On US$4 that is
US$0.17 or US$0.70. The relay needs one webhook: plan state changed.

The app stores set the rules for buying inside an app. Google Play requires
its own billing for subscriptions to cloud services bought in a Play app and
forbids leading users to another payment method, outside enrolled regional
programmes ([payments](https://support.google.com/googleplay/android-developer/answer/9858738));
it allows a "consumption-only" app in which an account paid for elsewhere
simply works ([FAQ](https://support.google.com/googleplay/android-developer/answer/10281818));
its fee is 15% or less for nearly all developers
([fee](https://support.google.com/googleplay/android-developer/answer/11131145)).
Neither app is published yet, so nothing binds today. The enrolment above
happens in a browser, which is the consumption-only shape if the Android app
goes to Play.

Margin at US$4: typical user, cost US$0.23; heavy user, US$1.70; after fees
US$1.6 to US$3.6 remains. The US$5 platform floor is covered by two
subscribers.

**Data retention.** The pipe stores nothing: verifiers live in memory with
the hub's socket, and the relay writes no per-connection log. Kept: the three
tables above. Usage rows are monthly totals, kept 13 months; an account and
its rows are deleted within 30 days of asking. Worker logs are off in
production or sampled without addresses. Cloudflare keeps its own network
logs as processor under its
[terms](https://www.cloudflare.com/terms/) (section 6.1).

**Abuse and legal surface.**

- *Cloudflare's terms.* The self-serve agreement forbids using the services
  "to provide a virtual private network or other similar proxy services"
  ([terms](https://www.cloudflare.com/terms/), 2.2.1(j)). A relay that pipes
  opaque bytes can be read that way. The case for it not being one: it
  reaches only the customer's own hub, carries only Miniphant's protocol, and
  is capped at 256 kB/s and 20 GB. That argument needs Cloudflare's answer in
  writing before money is taken. The wire protocol is plain WebSocket and
  JSON, so a second relay as a small Rust binary on any server is possible if
  the answer is no.
- *Telecommunications law.* A relay mediates other people's communications.
  If the service is run from Japan (an inference; the repository does not
  say), mediating others' communications as a business needs a registration
  or notification under the Telecommunications Business Act
  ([MIC](https://www.soumu.go.jp/menu_seisaku/ictseisaku/denkitsushin_suishin/tetsuzuki)).
  Needs professional advice.
- *Personal data.* E-mail and IP addresses are personal data. A privacy
  notice, a deletion path and Cloudflare's data processing addendum are
  needed; Durable Objects can be confined to the EU if that is wanted
  ([data location](https://developers.cloudflare.com/durable-objects/reference/data-location/)).
- *Requests for data.* The honest answer to any request is the list in
  section 1. There is no content to hand over and no key that decrypts it.
- *Misuse.* Someone can write their own two ends and tunnel other traffic
  between their own machines. The caps make that pointless; an account is
  closed for it.
- *Runaway cost.* Cloudflare spending limits for Workers and for Durable
  Objects are set from day one
  ([spend management](https://developers.cloudflare.com/durable-objects/platform/spend-management/)).

**Before charging money**, all of these are true:

1. Milestones 1 and 2 are done and a relay has run on Cloudflare for 30 days
   with real hubs.
2. The measured bill matches section 2 within a factor of two, and the
   frequency of cuts and the idle timeout are known.
3. Cloudflare has answered on 2.2.1(j).
4. The legal entity, tax handling and any telecom notification are settled.
5. Terms, privacy notice, a contact for abuse and a status page exist.
6. Limits are enforced, spending limits are set, and lapse is defined:
   7 days of grace, then pipes are refused while push keeps working.
7. An account and everything about it can be deleted by its owner.

**Decision.** Self-deployed: closed by a list of hub ids, no database.
Hosted: e-mail accounts, enrolment by code in a browser, a free account for
push and one paid plan for the pipe, no overage billing, no connection logs.
Billing provider and price are the owner's (below).

## 6. Plan

Each milestone is one issue and ships on its own.

1. **A pinned session through a relay, in the hub and the client.** Built
   (issue #20). The link format, admission value and frames in
   `mphant-protocol`; `handshake` and `connect` over any byte stream; the
   hub's relay link with registration proof, admission list, flow control
   and the 32-connection cap; the client's route choice and error mapping;
   `mphd relay`, and `mphd pair` printing relay links. The Worker from
   milestone 2 was built with it, so the hostile cases run against the real
   runtime as well as a scripted relay (section 1, Checked in this
   repository).
2. **The relay on Cloudflare.** Deploy it, and measure: added round trip,
   idle timeout, cuts per week, and the bill for a scripted hour of call.
   Updates the numbers in this document. Needs the account; the host is
   `workers.dev` for now.
3. **Apps on the relay.** `Hub::route()` shown in both apps; pairing accepts
   the new links; the Android app does not hold a background connection on
   the relay route.
4. **Push from the hub, UnifiedPush.** `SetPush`, the `push` feature, payload
   building and RFC 8291 in the hub, `clear`, the per-kind switch; Android
   receives through a distributor. No relay involved.
5. **Push gateway and FCM.** `/v1/push` in the Worker, the Firebase project,
   Android receiving through FCM with Allow and Deny.
6. **Accounts.** D1, e-mail sign-in, `mphd relay login`, hub tokens, limits
   per plan, usage counters, account deletion.
7. **Billing.** Checkout, the plan webhook, grace and lapse.
8. **Readiness to charge.** The seven conditions of section 5.
9. **APNs** for the Mac and iOS apps.
10. **A second relay**, a Rust binary speaking the same protocol, if
    Cloudflare's answer or its cost makes one necessary.

Compressing call audio (design.md, Open) is separate. It would cut bytes by
ten and help weak links; it would not cut the relay's cost much, which is
time.

### Open questions for the owner

- **Cloudflare account.** Whose, and when to move it to the US$5 plan. Needed
  for milestone 2.
- **Domain.** Decided for now: the relay runs on `workers.dev`, and moves
  to a dedicated domain later without pairing again (section 3, The relay's
  host). Which domain, and when, stays open.
- **Cloudflare's terms.** Who asks about 2.2.1(j), and is the service
  conditional on the answer?
- **Price and shape.** US$4 a month is an assumption. One plan or two? A
  trial? Is push free for everyone with an account?
- **Billing provider.** Stripe with tax handled by us, or a merchant of
  record at a higher fee. Depends on the next question.
- **Entity and tax.** Individual or company; consumption tax and invoices;
  the legally required seller disclosures; the telecom notification.
- **Firebase and the stores.** Who owns the Firebase project; whether and
  when the Android app goes to Google Play (that decides between Play billing
  and a consumption-only app); an Apple developer account for APNs.
- **Where data lives.** Global, or Durable Objects confined to one
  jurisdiction.
- **Support.** What is promised when the relay is down: a status page only,
  or more.
- **A second language in the repository.** Decided: the Worker is
  TypeScript (issue #20), about 500 lines.
