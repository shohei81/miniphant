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
| Transport | TLS 1.3 WebSocket. The hub holds a self-signed certificate; clients pin its SHA-256, learned from the pairing code. No certificate authority, no plaintext mode. |
| Auth | Each device pairs once and gets a pairing code: certificate fingerprint plus a bearer secret, sent in the WebSocket upgrade. The hub stores only the secret's SHA-256. Devices are control or read-only. Revoking closes open connections. |
| Runtime | herdr owns agent terminals. Miniphant depends on it through the socket API and never forks it. |
| Hub | `mphantd`, one per machine, written in Rust, single binary, SQLite and plain files. Runs next to herdr because the herdr socket is local. |
| Machines | Local, remote (HTTPS and WebSocket, Tailscale as the documented path), SSH, cloud. A cloud host is just another machine. |
| Client core | Rust library shared by all native clients, exposed to Swift and Kotlin through UniFFI. Shares protocol types with the hub. |
| macOS client | Swift. Embeds libghostty; each terminal view runs `herdr agent attach <target>`. |
| Android client | Kotlin, Jetpack Compose. Chat view instead of a terminal. Keeps its own connection to the hub for notifications. |
| CLI | `mphant`. |
| License | Apache-2.0. |
| Voice | Calls are a first-class feature. The provider sits behind an interface; the model is not chosen yet. |

## Model

- **Machine**: a host running `mphantd` and herdr.
- **Bot**: a named, harness-independent definition. Instructions, memory,
  skills, routines, allowed apps, default harness and model. The assistant and
  a coding bot differ only in this definition.
- **Session**: one run of a harness on a machine in a working directory,
  optionally bound to a bot. Sessions started by hand in a terminal are
  discovered from herdr and listed without a bot.

Each bot has one session. One-off work becomes separate sessions.

### Bot definition on disk

```
<home>/USER.md      facts about the user, shared by every bot
<home>/bots/<name>/
  bot.toml          title, harness, working directory
  BOT.md            role and instructions, written by the user
  MEMORY.md         what this bot learned, written by the bot
  routines.toml     what, when, act or report, until
  AGENTS.md         generated on every start from the files above
```

Starting a bot opens a herdr workspace, launches the harness with
`agent.start`, waits until it accepts input, and prompts it to read
`AGENTS.md`. This needs nothing harness-specific, so every harness herdr can
start works. Harnesses that load `AGENTS.md` from the working directory by
themselves simply see it twice.

### How bots reach the hub

Bots use the `mphant` command line, the same way agents drive herdr through
its CLI. Every harness can run a shell command, so nothing needs configuring
per harness. Each bot is paired as its own device (`bot:<name>`) and finds its
link through `MPHANT_HOME` in its workspace, so the hub knows which bot is
calling. A bot can notify the user's devices, look at and prompt other
sessions, and manage its own routines.

- **Memory**: a plain file the bot reads and appends to. Facts in `USER.md`
  reach every bot; facts in `MEMORY.md` stay with one.
- **Routines**: the hub scheduler fires them. Each has four parts: what, when
  (time of day with optional weekdays, or an interval), does (act or report
  only), until.
- **Apps**: third-party services reached through MCP servers that the hub
  runs. The bot calls `mphant app call`; the hub looks up the tool, applies
  the approval rule, and makes the call. Going through the CLI keeps this the
  same for every harness and lets the hub name the bot that asked.
- **Vault**: app secrets, in the macOS Keychain or an owner-only file. They
  enter only the environment of the app's server process.
- **Approvals**: paying is always refused; sending, sharing, posting,
  publishing and deleting (by tool name or the tool's `destructiveHint`) wait
  for the user; per-app `allow`, `ask` and `refuse` lists adjust the rest.
  Pending approvals are pushed to every device with the exact arguments. A
  bot cannot answer one, and a request disappears when its caller does.
  Harness permission prompts reach the inbox separately, as the blocked state.

### Not built yet

- **Skills**: named procedures in `SKILL.md` format, shared across bots.
- **OAuth for apps**: an app that needs a browser sign-in has to be signed in
  by its own server; the hub only passes stored secrets.

## Client layout

A sidebar with two tabs, the same on macOS and Android.

- **Sessions**: every session on every machine, grouped by machine, with
  status, last activity, pinning, search, and the inbox.
- **Bots**: the roster of bots, grouped by machine. Selecting a bot opens its
  permanent conversation; its routines sit beside it.

The main pane shows the real terminal on macOS and a chat rendering on Android.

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
- A bot on opencode read its instructions and memory, then ran
  `mphant notify`; the notice arrived on a connected client. A routine with a
  one-minute interval started that bot by itself and got the same result.

## Risks

- libghostty's embedding API is internal to Ghostty and may change. Pin the
  version. The build needs Zig and is Apple silicon only.
- Structured session logs may not exist for every harness; those fall back to a
  terminal view on Android.
- The inbox depends on herdr reporting `blocked`. An opencode permission
  dialog was reported as `working`, so that prompt did not reach the inbox.
  herdr's per-harness integrations (`herdr integration install`) may be needed.
- A conversation cannot move between harnesses losslessly; switching hands over
  a summary.
- Whether subscription plans allow scheduled, unattended runs is unchecked.

## Open

- Voice model and transport.
- Wake word on Android.
- Bot-to-bot messaging and group conversations beyond what herdr provides.

## Order of work

1. Hub: herdr integration, session list, events. Done.
2. Hub API and client core. Done.
3. Android client: sessions, inbox, approvals, chat.
4. macOS client with embedded terminal.
5. Bots, routines, memory, apps, vault, approvals. Done. Skills: open.
6. Voice calls.
