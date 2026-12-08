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

Each bot has one permanent conversation. One-off work becomes separate sessions.

### Bot definition on disk

```
bots/<name>/
  BOT.md          role and instructions
  MEMORY.md       what this bot learned
  skills/         SKILL.md format
  routines.yaml   what, starts, does, until
shared/USER.md    facts about the user, shared by every bot
```

At launch the hub renders a definition into the harness's native format
(CLAUDE.md, AGENTS.md, skill directories, MCP config).

### Hub capabilities

All bots reach the same capabilities through one MCP server run by the hub:
apps (mail, calendar, and so on), memory, routines, prompting other agents,
notifying the user.

- **Vault**: secrets stay in the hub. Bots never see them.
- **Approvals**: sending, sharing, posting, and deleting always ask. Payment is
  always handed to the user. Harness permission prompts, detected by herdr as
  the blocked state, go to the same inbox.
- **Routines**: the hub scheduler starts sessions. Each routine has four parts:
  what, starts (time or event), does (act or report only), until.
- **Memory scopes**: facts the user adds are shared by all bots; facts a bot
  learns stay with that bot.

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

## Risks

- libghostty's embedding API is internal to Ghostty and may change. Pin the
  version. The build needs Zig and is Apple silicon only.
- Structured session logs may not exist for every harness; those fall back to a
  terminal view on Android.
- A conversation cannot move between harnesses losslessly; switching hands over
  a summary.
- Whether subscription plans allow scheduled, unattended runs is unchecked.

## Open

- Voice model and transport.
- Wake word on Android.
- Bot-to-bot messaging and group conversations beyond what herdr provides.

## Order of work

1. Hub: herdr integration, session list, events.
2. Hub API and client core.
3. Android client: sessions, inbox, approvals, chat.
4. macOS client with embedded terminal.
5. Bots, routines, memory, vault.
6. Voice calls.
