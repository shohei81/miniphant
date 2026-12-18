# Miniphant design

## Problem

Moving between models, harnesses, and apps is the main cost of working with
agents today. Personal assistants and coding agents live in separate tools, and
each device shows a different slice of the work.

## Goal

One place where every bot and every session on every machine is visible and
controllable, from a Mac, an Android phone, or a terminal. Roughly: herdr plus
Grok Bot.

## Decisions

| Area | Decision |
| --- | --- |
| Transport | TLS 1.3 WebSocket. The hub holds a self-signed certificate; clients pin its SHA-256, learned from the pairing code. No certificate authority, no plaintext mode. A device that cannot reach the hub's address goes through a relay, which carries the same pinned session as opaque bytes ([relay.md](relay.md)). |
| Auth | Each device pairs once and gets a pairing code: certificate fingerprint plus a bearer secret, sent in the WebSocket upgrade. The hub stores only the secret's SHA-256. Devices are control or read-only. Revoking closes open connections. |
| Runtime | herdr owns agent terminals. Miniphant depends on it through the socket API and never forks it. |
| Bots | The hub owns the conversation, memory, routines, apps and approvals. What answers is pluggable per bot: a harness over the Agent Client Protocol, or a model provider's API with the hub running the tool loop. Bots do not run in herdr. |
| Hub | `mphd`, one per machine, written in Rust, single binary, SQLite and plain files. Runs next to herdr because the herdr socket is local. |
| Machines | Local, remote (HTTPS and WebSocket, Tailscale as the documented path), SSH, cloud. A cloud host is just another machine. |
| Client core | Rust library shared by all native clients, exposed to Swift and Kotlin through UniFFI. Shares protocol types with the hub. |
| macOS client | Swift. Embeds libghostty; each terminal view runs `herdr agent attach <target>`. |
| Android client | Kotlin, Jetpack Compose. Chat view instead of a terminal. Keeps its own connection to the hub for notifications. |
| CLI | `mph`. |
| License | Apache-2.0. |
| Voice | A call connects the device's microphone and speaker to a speech-to-speech model, through the hub: device ⇄ hub over the existing TLS connection as raw audio, hub ⇄ provider over the provider's realtime WebSocket. The key stays in the hub's vault. For the length of the call that model is the bot: same instructions and memory, same tools and approval rules, plus a tool that hands work to the bot's engine and returns its answer. Transcripts of both sides go into the bot's chat, and the engine is told what was said before its next turn. The provider is pluggable: anything that speaks the Realtime protocol. |
| Archives | A bot leaves and enters a hub as one zip file of plain files, over the connection a device already has, in pieces the device asks for or sends one at a time. Zip because every desktop and phone opens it, and because its directory lets the hub judge every entry before unpacking any. The hub reads and writes zip itself, the plain subset only, so what it accepts is exactly what is written down here. |

## Model

- **Machine**: a host running `mphd` and herdr.
- **Bot**: a named assistant with a conversation. Instructions, memory,
  routines, apps, and the engine that answers. The engine can change; the
  rest stays.
- **Session**: a coding agent in a herdr terminal on a machine. Started by
  hand or by herdr, discovered from herdr, shown as a live terminal.

Bots are for talking to; sessions are for watching and steering agents at
work. A bot can look at sessions and instruct them.

### Conversations and engines

The hub owns each bot's conversation. A device says something
(`Command::Say`); the hub appends it to the transcript, hands it to the bot's
engine, and relays what the engine does as chat messages to every device.
Messages are numbered; one that is still being written is sent again with
the same number as it grows, so clients replace rather than append and a
reconnect only needs the history. One message is answered at a time;
routines enter the same queue.

An engine is one of:

- **Harness over ACP.** The hub starts the harness's ACP server as a child
  process (`opencode acp`, `npx @agentclientprotocol/codex-acp`, ...), opens a
  session in the bot's working directory, and sends prompts. Text chunks
  become the bot's message, tool calls become action lines, and
  `session/request_permission` becomes an approval on the user's devices. The
  first prompt of a session carries the bot's instructions, since ACP has no
  system prompt. The session id is kept so the conversation survives the
  harness being stopped when idle. The hub offers the harness neither its
  file system nor a terminal. One protocol covers every harness, and the
  harness keeps its own sign-in, so subscriptions work.
- **Provider.** The hub calls an OpenAI-compatible chat completions API and
  runs the tool loop itself. The model gets the bot's instructions as the
  system prompt and a fixed set of tools: remember, notify, routines, read
  and (with approval) instruct coding sessions, and the tools of the
  configured apps under the usual approval rules. It has no shell and no
  files, so those rules cannot be bypassed. What a model thinks before it
  answers, where the provider sends that apart (`reasoning_content`: DeepSeek,
  GLM, Kimi), is never shown; it is kept with the model's message and
  returned to the same provider, which DeepSeek requires once tools are
  offered.

The engine can change under a conversation. The hub keeps what answered
last (`engine.json`: engine name, and model for a provider) and compares it
before every turn, after an edit from a device and on every routine tick, so
an edit by hand is seen too. On a change the old engine's own memory, the
harness session id and the provider context, is dropped: the new engine
could not read it. The chat gets one line, "Now answered by …", an `action`
message marked `engine_changed` so that clients can show it quietly.

An engine that starts without a memory of the conversation is handed it from
the transcript, in front of the message it is to answer: a harness in a new
session, a model with no context. That covers every change of engine or
model, and also a harness that cannot load its earlier session. The newest
messages go word for word (8,000 characters, at most 2,000 of one message),
older ones as the opening of each thing said (2,000 characters), still older
ones are counted as left out. Turns that failed and their problems are not
part of it. The size is fixed and small because the hub has no tokenizer for
the engine it hands to: about 2,500 tokens of English, under 10,000 of the
densest scripts. No model is called to summarise, so handing over cannot
fail or cost a turn. A harness that loads its own session for the same
engine name still does, and is told nothing twice.

A turn that fails ends in a `problem` message. Its text is one of a closed
set of plain sentences, chosen by kind; the message carries the kind, whether
sending the same message again can help, and the one other thing that does
(install, sign in, add a key, change the engine). The kind is read from what
actually happened: the harness could not be started, ACP's "authentication
required", the provider's HTTP status and error body (402 and 429 are told
apart by the provider's error code, since some use 429 for an empty account),
a broken or silent connection, the finish or stop reason, a stop request.
The error itself goes to `problems.jsonl`, with keys and tokens removed, and
is read with `Command::ProblemDetail`. A long error keeps at most its last
4,000 characters, where errors say why, starting at a line, else a word,
within 200 characters after the cut, led by a count of what was dropped:
`[…1,234 earlier characters cut] `. Keys are removed before the cut, so
none survives as a fragment.
`Command::Retry` gives the engine the failed turn's input again; the record
keeps that input, so a routine or a
task handed over from a call is retried as it was given. Voice calls report
through the same message, without a retry.

```
<home>/USER.md      facts about the user, shared by every bot
<home>/transfers/   archives on their way to or from a device
<home>/bots/<name>/
  bot.toml          title, role, engine, model, working directory, connectors
  BOT.md            role and instructions, written by the user
  MEMORY.md         what this bot learned, written by the bot
  routines.toml     what, when, act or report, until
  chat.jsonl        the conversation; older ones in chats/
  problems.jsonl    the details behind this conversation's problems
  session           the harness's id for the conversation
  context.json      what a provider's model is shown again
  engine.json       what answered last, to notice a change
  engine.log        what the harness wrote to its error stream
  .mphant/          the bot's own login to the hub
  (anything else)   what the bot gathered
```

### Taking a bot out and bringing one in

An archive is the bot's directory minus what belongs to the hub, plus a
label and readable copies of the conversations:

```
README.md           what the files are
miniphant.toml      format = 1, name, exported (time), machine, left_out
bot.toml  BOT.md  MEMORY.md  routines.toml
chat.jsonl          the conversation as stored
chat.md             the same, as Markdown
chats/<time>.jsonl  earlier conversations, and each as .md
files/…             everything else in the directory
```

Left behind on export: `session`, `context.json`, `engine.json`,
`engine.log`, `problems.jsonl`, `routines.state.json`, `.mphant/`, links
(never followed; counted in `left_out`), `USER.md`, the vault, and a working
directory outside the bot's own. A conversation therefore moves as a
transcript, not as engine context: the engine that answers on the new hub
starts without a memory of its own and is handed the conversation so far,
as after a change of engine. Problems in the transcript keep their sentence;
their details and the ability to try them again stay behind.

On the wire (protocol version 1, announced in `Welcome`; a client does not
send these commands to a hub that announced less):

- **Out.** `ExportBot` has the hub pack the archive into
  `<home>/transfers/` beside the connection and answers `Transfer` with a
  handle and the size. The device then asks for one piece at a time with
  `Pull { transfer, offset }`; the answer is `Chunk` followed immediately by
  one binary message with at most 256 KiB. `EndTransfer` deletes the hub's
  copy; so does the end of the connection or a newer transfer on it.
- **In.** `Upload { bytes }` opens a transfer, each `Push` is followed
  immediately by one binary message, and `ImportBot { transfer, name,
  replace, trust }` checks the archive, unpacks it next to the upload and
  moves it into place in one rename. The answer is `Imported` with notes for
  the user, or `Untrusted` with what the archive asks for. When the name is
  taken and `replace` was not asked, it is `Failed` with
  `refusal: NameTaken { name }` beside the sentence (protocol 6; older hubs
  send only the sentence), so an app offers another name or replacing.

Binary messages are call audio unless the text message right before them
said otherwise, which keeps a call and a transfer apart on one connection.
One piece per round trip is the flow control: nothing queues on either
side, and every other message fits in between. Limits: 256 KiB a piece, 256
MiB an archive, 10,000 files and 1 GiB unpacked, 256 KiB for `BOT.md`,
`MEMORY.md` and `USER.md`, 32 MiB a conversation on import. The hub's cost
is one piece of memory and one temporary file per connection.

Import treats the archive as hostile. The zip directory is read first and
every entry judged (path inside the bot, ordinary file, no duplicates,
sizes within the limits) before one is unpacked; an entry is cut off at the
size the directory announced, which bounds what a zip bomb can write.
`bot.toml`, routines and conversations are parsed and written anew, files
are created owner-only and never executable, and names of the hub's own
files are refused among the gathered ones. What makes the hub run or
contact something of the archive's choosing needs the user's word
(`trust`): a `command`, a `base_url`, and files placed where a harness
works, since harnesses read permissions, hooks and tool servers from their
working directory. A bot's connection cannot give that word.

Memory is also reachable without an export: `Memory`/`SetMemory` read and
replace a bot's `MEMORY.md`, `UserNotes`/`SetUserNotes` the hub's `USER.md`.
Reading, like exporting, is open to read-only devices, as conversations and
instructions are; replacing and importing need control.

### How a harness bot reaches the hub

It runs the `mph` command line, the same way agents drive herdr through
its CLI. Every harness can run a shell command, so nothing needs configuring
per harness. Each bot is paired as its own device (`bot:<name>`) and finds its
link through `MPHANT_HOME` in its environment, so the hub knows which bot is
calling. A bot can notify the user's devices, look at and prompt coding
sessions, and manage its own routines. A provider bot gets the same as tools.

- **Memory**: a plain file the bot reads and appends to. Facts in `USER.md`
  reach every bot; facts in `MEMORY.md` stay with one.
- **Routines**: the hub scheduler fires them. Each has four parts: what, when
  (time of day with optional weekdays, or an interval), does (act or report
  only), until.
- **Connectors**: third-party services reached through MCP servers, which
  the hub starts (stdio) or reaches over HTTP (Streamable HTTP, the
  stateless 2026-07-28 revision where a server speaks it, the `initialize`
  handshake otherwise). They come from a catalogue compiled into the hub
  (`crates/mphantd/connectors.toml`), extended or overridden by
  `<home>/connectors.toml`, and are added per hub; `connectors.json` keeps
  which are added and why one last failed. Hand-written `apps.toml` entries
  are connectors too, listed as custom. A harness bot calls them as MCP
  tools of `mph mcp`, which the hub hands its harness in ACP `session/new`
  and which runs as the bot's own login, or with `mph app call`; the hub
  looks up the tool, applies the approval rule, and makes the call.
  Going through the bot's own login keeps this the same for every harness
  and lets the hub name the bot that asked.
- **Skills**: named procedures in `SKILL.md` format under
  `<home>/skills/<name>/`, shared across bots. A bot is told each skill's
  name and description and reads one with the hub tool `skill_read` (a
  harness without the hub's MCP server reads the file); `skills = [...]` in
  `bot.toml` limits a bot to some. See [skills.md](skills.md).
- **Per-bot connectors**: `connectors = [...]` in `bot.toml`, absent meaning
  all (so existing bots are unchanged). The hub enforces it at the one place
  every app call passes, for `mph` run as the bot and for the tools a
  provider bot or a voice call is offered.
- **Vault**: keys as `<connector>.<key>`, sign-ins as `<connector>.oauth`,
  in the macOS Keychain, the Secret Service on Linux (by choice: a server
  has none), or an owner-only file. They enter only the environment of a
  connector's process or the headers of requests to its server, and are
  taken out of anything a server answers.
- **Sign-in (OAuth 2.1)**: the hub is the client. It finds the service's
  authorization server from the MCP server (RFC 9728, RFC 8414) or the
  connector names it; uses a client the user registered and typed in, or
  registers itself (RFC 7591) where the service allows; requires PKCE
  (S256); checks `state` and, where promised, `iss` (RFC 9207); takes each
  answer once; asks for the token for the server's resource (RFC 8707);
  renews it before it runs out; forgets it when the service refuses to
  renew. The browser comes back to `http://127.0.0.1:<port>/callback` on
  the hub's machine. A device elsewhere gets that address with the sign-in
  and hands back the address the browser ended on (`FinishSignIn`): `mph`
  and the apps listen on the same port on their own machine while the
  browser is open, or the user pastes it. Where a connector asks for it and
  the service has it, the device-code grant (RFC 8628) needs no hand-back.
  Of the catalogue, Google's sign-in by code does not cover the Gmail,
  Calendar and Drive scopes and GitHub is used with a token, so every
  browser sign-in from a phone goes through the hand-back.
- **Approvals**: paying is always refused; sending, sharing, posting,
  publishing and deleting (by tool name or the tool's `destructiveHint`) wait
  for the user; per-connector `allow`, `ask` and `refuse` lists adjust the
  rest. A service that asks the user itself before acting (MCP form
  elicitation, as Google's servers do) gets the connector's one-call choice
  (`ALLOW_ONCE`) only after the user allowed that very call. Pending
  approvals are pushed to every device with the exact arguments. A bot
  cannot answer one, and a request disappears when its caller does.
  Harness permission prompts reach the inbox separately, as the blocked state.

### Not built yet

- **Relay, beyond the self-deployed pipe**: the relay that lets a device
  reach a hub without a reachable address is built and self-deployable
  (`relay/`, `mphd relay`); the hosted service, its push gateway and the
  apps' display of the route are not. See [relay.md](relay.md).
- **Computer use, beyond the bot's browser**: the hub, `mph` and the Mac,
  Linux and Android apps have a browser of the bot's own through Playwright
  MCP, approvals by element, watching and taking over; driving desktop
  apps is later. See [computer-use.md](computer-use.md).
- **Hosted sign-in broker** (with the relay, issue #5): Google signs in only
  registered clients, and an open-source project cannot keep a client
  secret, so today each user registers their own Google client. A broker
  run by the project would hold one verified client, run the redirect on a
  public address (so a phone needs no hand-back), and pass the tokens to
  the hub end to end encrypted. It would also see who signs in to what and
  becomes a service to operate. Open decision.

## Client layout

A sidebar with two tabs, the same on macOS and Android.

- **Sessions**: every session on every machine, grouped by machine, with
  status, last activity, pinning, search, and the inbox.
- **Bots**: the roster of bots, grouped by machine. Selecting a bot opens its
  conversation as a chat, with what it did inline and its routines beside it.
- **Inbox**: sessions waiting for an answer and approvals waiting for a
  decision, from every machine.

A bot's main pane is the same chat everywhere. A session's main pane is its
chat; on macOS and Linux a right-hand pane beside it holds the session's
Terminal, Files and Diff as tabs, and on Android the same tabs are a screen
pushed from the session. How all of it looks, with tokens, sizes and every
piece, is in [visual-design.md](visual-design.md).

## Notifications on Android

The phone is told about six kinds of things, each in a notification channel of
its own so that Android's settings can switch it off (Settings › Notifications
lists them): an approval, with Allow and Deny; a session that starts waiting,
with the end of its terminal (usually the question) and the keys 1, 2 and 3; a
session that finishes; a bot's reply while its chat is not open; a routine's
result; a notice (`mph notify`). Each opens what it is about. An approval and
a waiting or finished session are withdrawn as soon as the hub reports them
answered or looked at, from this phone or any other device; a reply, a routine
result and a notice go away when their chat is opened here. A hub of
protocol 4 also says when they were seen on another device ([Seen on another
device](#seen-on-another-device)), which the app does not use yet.

There is no push service. Everything arrives over the one TLS connection per
hub that `HubService`, a foreground service of type `connectedDevice`, keeps
open in the background. A process in that state is exempt from Doze's network
block, so as long as the service runs and the connection is alive, a
notification is as fast asleep as awake. If Android stops the service and does
not let it come back, a periodic job (`CatchUpJob`, every 15 minutes, with
network) reconnects, which makes each hub report what waits, and puts the
service back in the foreground where Android allows that. Jobs only run in
Doze's maintenance windows, which come one, two, four and then up to six
hours apart in deep sleep.

Measured on the Android 17 emulator (API 37) against a test hub on the same
Mac: the app in the background, screen off, on battery, deep Doze forced with
`dumpsys deviceidle force-idle`; after the idle time an approval is raised with
`mph app call` and the notification shade is polled every 0.3 s.

| Situation | Idle | Delay |
| --- | --- | --- |
| Service running | 1, 10 and 30 min | 0.4 s each |
| Service running, standby bucket `restricted` | 10 min | 0.4 s |
| Hub down for 60 s during the idle time | 10 min | 0.4 s (reconnected within the 30 s backoff) |
| Process killed 30 s or 10 min into the idle time | 3, 12, 16 min | 0.4 s (Android restarted the service in the foreground) |
| The same with the battery-optimisation exemption | 3 min | 0.4 s |
| Service stopped 30 s into the idle time | 17 min | nothing while deep idle lasted; 3.9 s after the next maintenance window opened, through the catch-up job. Without the job (the build before it): nothing then either |
| Battery use set to Restricted by the user, process killed | 18 min | never: not within 120 s, nor in the next maintenance window |

So the exemption from battery optimisation changes nothing measurable and the
app does not ask for it. What the emulator cannot show is the network: a real
phone sleeps its radio, and Wi-Fi access points, carrier NAT and firewalls drop
a TCP connection that has been quiet for minutes to hours. The connection has
no keep-alive, so such a drop goes unnoticed until the hub next writes, the
network changes or the app is opened; whatever happened meanwhile is reported
on the next connection, late. The client core's keep-alive ([Seen on another
device](#seen-on-another-device)) now notices such a drop within 30 s of
quiet, while the service runs; it does not wake a phone in Doze. Phone makers' own battery managers, and a user
who restricts the app's battery use, stop the service with no way back until
the app is opened. A foreground notification for the connection is also the
price of this way of delivering at all.

The real fix is push: the relay's push gateway ([relay.md](relay.md) §4)
sends an encrypted high-priority message through FCM when the device has no
live connection, which Android delivers from Doze and from a stopped app, with
the content in the message so nothing has to connect first. UnifiedPush through a self-hosted ntfy is the documented alternative for
phones without Google services; neither is built.

## Seen on another device

A notification is for something the user has not seen. Once they have seen
it on any device, every device withdraws it (#33).

- **A conversation is seen** down to a message when a device has it on
  screen, scrolled to its end, with the app in front. The device says so
  with `Command::Seen { bot, seq }` when that becomes true and again when a
  message arrives while it stays true. Read-only devices may; bots may not.
  The hub keeps the highest `seq` per bot (`<bot>/.mphant/seen`, never
  beyond the conversation's last message, forgotten when it starts over)
  and tells every device `ServerMessage::Seen { bot, seq }` when it grows,
  and on connect. Devices withdraw the notifications of that bot's replies
  and routine results up to `seq`.
- **A notice is seen** when a device opened its notification, or showed it
  while in front: `Command::SeenNotice { notice }`, with the `id` every
  `ServerMessage::Notice` now carries (unique across restarts: it starts
  from the clock). A bot's notices also count as seen when its conversation
  is seen after they came. The hub tells every device
  `ServerMessage::NoticesSeen { notices }`, and on connect the last 64.

Both commands are protocol 4; a device does not send them to an older hub,
whose notices carry `id` 0. In the FFI: `Hub.seen(bot, seq)`,
`Hub.seen_notice(notice)`, `Notice.id`, and `HubObserver.chat_seen` and
`HubObserver.notices_seen`, which every app implements.

**Lists before answers.** When a command changes the bot list or the
approvals (`Command::Decide` empties one), the device that sent it hears
the new `ServerMessage::Bots` or `ServerMessage::Approvals` before the
command's answer, so the list that follows an answer already holds the
change; the hub sends a list first whenever it changed since that
connection last heard it. Older hubs may send it after the answer.

**Which notice is mine.** `Command::Notify` shows the notice on every
device, the sender included, and its `ServerMessage::Done` carries
`notice`, the id of the notice it showed, so a device tells its own from
another device's with the same words. The field is optional: older hubs
leave it out and older clients ignore it. In the FFI `Hub.notify` goes
through `mphant_client::Client::notify` and returns that id, none from an
older hub; a refusal is `HubError::Refused`, and any other answer a
`Protocol` error (the Linux app sends no notices); `mph notify --json`
prints the notice with it.

**Commands with an answer.** The FFI reads no reply itself: every command
goes through a typed method of `mphant_client::Client` (`replies.rs`) that
reads the hub's answer, from opening a session, files, diffs and skills to
history, retries, usage, engines, voice, connectors, sign-ins, roles and
bots made from them, and the instructions, memory and notes. A command the
hub answers with no more than a sentence goes through `Client::run`: `None`
when it is done, or the text it said (a warning about the bot it made or
changed). A refusal is `HubError::Refused` in the hub's words; an answer
of the wrong kind is always a `Protocol` error, where some commands used
to take it for an empty list or a refusal. The FFI only turns the readings
into its UniFFI records (`From` impls, each tested). `create_bot` and
`edit_bot` return that warning (`bots::unasked`: the engine does not ask
before it acts; the bot is made or changed all the same), which the Mac,
Android and Linux apps show above the bot's conversation until dismissed;
iOS has no bot editor. The apps keep the warning under the bot's name as
the hub lists it (`madeBotName` in `apple/Sources/ImportRules` and
`android/.../BotNames.kt`): the name sent when the hub's bot list has it,
else the one bot new to the list, else the name sent. The hub sends the
changed bot list before its answer on the asking connection, so the list
already holds the new bot; it keeps names as sent today, so this only
guards against a hub that one day changes a name. An edit is keyed by the
listed name it was sent with. A warning lasts only while its bot is in the
hub's list: each bot list drops the warnings of bots it no longer holds
(`botWarningStands` in `apple/Sources/BotRules`, `standingWarnings` in
`android/.../BotNames.kt`; the Linux app keeps it in the bot's chat), and
all three apps also drop it as soon as the hub confirms the removal (Linux:
`Machine::bot_removed`), so a bot made again under the same name never
shows the old one. The Mac app keeps one warning per bot, keyed by machine
and name (`BotWarnings` in `apple/Sources/BotRules`), so a warning about
one bot never replaces another's.

The readings are public (`mphant_client::replies`), each a function over
the hub's answer, for a caller that sends through a `Connection`. Every
`mph` command reads its answer through them, with one helper in
`main.rs`, `reply`: a refusal is an error in the hub's words and an
answer of another kind an error naming it ("the skills answered with
Done"), so `mph` exits 1 for either, whatever the command. Commands
answered with no more than a sentence go through `call`, which reads with
`replies::ran` and `reply`. Commands whose answer is text (`read`, `bot
details`, `bot memory`, `user`, `apps`, `app tools`, `app call`, and the
instructions `bot engine` keeps) go through `ask`, which reads with
`replies::said`: any other answer, `Done` included, is an error ("a reading
answered with Done"), never an empty text. `crates/mphant/tests/stray.rs`
runs `mph` against a fake hub that speaks the real handshake and answers
with the wrong kind, and checks that `mph` exits 1 naming it;
`crates/mphant/tests/broken.rs` does the same with broken traffic (a
welcome cut short or misshapen, a reply with another id, a frame that is
not JSON or of an unknown type, a connection closed or dropped while a
request waits). A reply
to a request id the connection never sent (0, or one not yet used) is a
protocol error ("a reply to request N, which was never sent"), so `mph`
exits 1 rather than waiting for ever. `inbox`
reads each session's screen (`screen`): a refusal says why that screen
cannot be read and the others are still shown; an answer of another kind
fails the command.

**Keep-alive.** `mphant_client::Client` pings the hub after 20 s without a
word from it, and counts the connection as lost when 10 s more pass without
an answer (`KeepAlive`): the observer hears `Retrying` with "the hub
stopped answering" and the client connects again. A connection that a NAT
or a Wi-Fi network dropped without a word is so noticed within 30 s of
quiet, and the pings keep a NAT's mapping from expiring meanwhile. Every
hub answers pings, so this needs nothing of the protocol. Checked in
`tests/hub.rs` by cutting a connection in a stand-in network that keeps it
open and passes nothing.

## Verified against herdr 0.9.5

- `herdr api snapshot` returns workspaces, tabs, panes, and agents with label,
  agent kind, status, cwd, and terminal title. Protocol version 22.
- The agent record carries the path of the harness session log (JSONL), which
  can drive a chat view without parsing terminal text. Seen for one harness only.
- Machine names are not in the snapshot; herdr tracks SSH machines separately.
- `herdr agent attach <target>` attaches to a single agent terminal.
- `agent.start` returns while the harness is still launching; the agent record
  then has no `agent` field and refuses prompts until `interactive_ready`.
- `agent.read` with `source: recent` is refused for a busy full-screen agent
  (`agent_not_idle`); `source: visible` always works.
- A bot on opencode, driven over ACP (`opencode acp`, 1.19.6): it was told its
  instructions in the first prompt, appended to its memory file, ran
  `mph notify` (the notice arrived on a connected client), was interrupted
  with `session/cancel`, and continued its session after the hub restarted
  (`session/load`). A bot on `hermes acp` answered a prompt. The codex
  adapter (`@agentclientprotocol/codex-acp` 2.13.0) completed the handshake
  and refused a session because codex was not signed in on the machine; the
  chat showed that. With opencode set to ask before shell commands, its
  permission request arrived as an approval: allowed, the command ran;
  denied, it did not. `omp acp`, claude and gemini are untested.

## Risks

- libghostty's embedding API is internal to Ghostty and may change. Pin the
  version. The build needs Zig and is Apple silicon only.
- Structured session logs may not exist for every harness; those fall back to a
  terminal view on Android.
- The inbox depends on herdr reporting `blocked`. An opencode permission
  dialog was reported as `working`, so that prompt did not reach the inbox.
  herdr's per-harness integrations (`herdr integration install`) may be needed.
- A conversation does not move between engines losslessly: the new engine
  gets the transcript, shortened where it is long, not the old engine's
  context. Tool results and a harness's own notes are not in it.
- A harness bot runs with the user's rights on the hub's machine. Approvals
  cover what the harness asks about and what goes through apps; the harness's
  own permission settings decide the rest. A provider bot has no such gap.
- Whether subscription plans allow scheduled, unattended runs is unchecked.

## Open

- Providers whose voice API is not the Realtime protocol (Gemini Live,
  OpenAI's newer Live API). Each needs its own dialect in the hub.
- Sending call audio compressed. It travels as raw PCM, about 48 kB/s each
  way, which is fine on Wi-Fi and a tailnet and heavy on a weak mobile link.
- Wake word on Android.
- Bot-to-bot messaging and group conversations.
- Carrying on an interrupted transfer. A connection that drops takes its
  transfer with it and the device starts over.
- Exporting `USER.md` and the hub's settings, for moving a whole hub.
- Giving a harness the apps as native tools (ACP lets a client hand MCP
  servers to a session) instead of through the `mph` command line.
- Images and files in a conversation.

## Order of work

1. Hub: herdr integration, session list, events. Done.
2. Hub API and client core. Done.
3. Android client: sessions, inbox, approvals, chat.
4. macOS client with embedded terminal.
5. Bots, routines, memory, apps, vault, approvals, skills. Done.
6. Voice calls.
