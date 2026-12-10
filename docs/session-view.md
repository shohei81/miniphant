# A chat view of a session (#14)

A session is a coding agent running in a herdr pane. Today the hub sees it
as herdr does: a status (`idle`, `working`, `blocked`, `done`) and terminal
text (`crates/mphantd/src/herdr.rs`). A chat view — messages, tool steps,
questions with buttons, a composer — needs the same conversation as a
structured stream. This document records what was found on a real machine
(herdr 0.9.5, omp 19.4.10, opencode 1.19.6, codex-cli 0.174.0, macOS) and
what follows from it.

Evidence was gathered in a herdr of its own (`XDG_CONFIG_HOME` pointed at a
scratch directory, its own `herdr server`), with throwaway agent sessions in
scratch directories. No input was sent to the user's own sessions. Where a
user file was read, only its structure is quoted.

## Evidence

### herdr already knows each pane's transcript

herdr keeps an `agent_session` per pane, reported by its integration hooks
through `pane.report_agent_session` (herdr source:
`src/api/schema/panes.rs`, `src/app/api/panes.rs`
`handle_pane_report_agent_session`, `src/agent_resume.rs`). It is returned
by `herdr api snapshot`, `agent start` and `agent prompt` as:

```json
{"agent": "omp", "kind": "path", "source": "herdr:omp", "value": "<transcript path>"}
{"agent": "opencode", "kind": "id", "source": "herdr:opencode", "value": "ses_…"}
```

Observed: an omp pane reported `kind: path` pointing at
`~/.omp/agent/sessions/<cwd-slug>/<timestamp>_<session-id>.jsonl` as soon
as the agent started. An opencode pane reported nothing until its first
turn ended, then `kind: id` with its session id. Per harness, from the hook
scripts in herdr's `src/integration/assets/`:

| Harness | What herdr's hook reports | From |
| --- | --- | --- |
| Claude Code | `transcript_path` → path, `session_id` → id | `claude/herdr-agent-state.sh` |
| Codex | `transcript_path` → path, `session_id` → id | `codex/herdr-agent-state.sh` |
| omp, pi | the session file path | `omp/herdr-agent-state.ts` |
| opencode | the session id (no file) | `opencode/` plugin |

So **the hub does not have to guess** which transcript belongs to a pane:
it reads `agent_session` from herdr, which it already talks to. Pane cwd and
`herdr pane process-info` (foreground pid, argv, cwd) are a fallback only.

### Transcript formats

- **omp / pi**: JSONL, append-only, one entry per line with `type`
  (`session`, `model_change`, `message`, `custom`, `model_usage`, …);
  `message` entries carry `role` (`user`, `assistant`, `toolResult`) and
  `content` parts (`text`, `thinking`, `toolCall` with a name). Observed
  live: each entry is written within ~5 ms of its timestamp and reaches a
  file follower within one poll. An assistant message is written **whole,
  when it ends**, not streamed token by token. A pending question is
  visible: the `ask` tool call is written while herdr reports `blocked`,
  and its `toolResult` arrives once answered.
- **Claude Code**: JSONL under `~/.claude/projects/<cwd-slug>/<session>.jsonl`
  (path pattern from Paseo, `packages/server/src/server/agent/providers/claude/transcript-history.ts`,
  and Claude Code's hook docs, <https://code.claude.com/docs/en/hooks>),
  entries linked by `uuid`/`parentUuid`, with `isSidechain` for subagents.
  The docs say the transcript "is written asynchronously and may lag the
  in-memory conversation". Permission prompts are hook events
  (`PermissionRequest`), not transcript lines. Not observed live here: Claude
  Code is not signed in on this machine and `~/.claude/projects` does not
  exist.
- **Codex**: JSONL rollouts at `~/.codex/sessions/YYYY/MM/DD/rollout-<timestamp>-<id>.jsonl`,
  one `RolloutItem` per line (`SessionMeta`, `ResponseItem`, `TurnContext`,
  `Compacted`, `EventMsg`, …), defined in `codex-rs/history/src/lib.rs` and
  `codex-rs/rollout/src/recorder.rs` of <https://github.com/openai/codex>.
  `thread/revert` starts a new file (`…_<rollout_id>.jsonl`). Not observed
  live: no rollouts exist on this machine.
- **opencode**: no files; a SQLite database at
  `~/.local/share/opencode/opencode.db` (WAL) with `session`, `message` and
  `part` tables (`text`, `reasoning`, `step-start`, `step-finish`, tool
  parts). Observed live: parts are rows with start/end times, and
  `opencode` also has an event bus (`message.part.updated`,
  `message.updated`, `session.updated`). Read with
  `sqlite3 "file:opencode.db?mode=ro"`.

### ACP cannot attach to a terminal session

ACP is one client per agent process over stdio
(<https://agentclientprotocol.com/protocol/session-setup>). A pane's agent
already has its terminal; nothing else can speak to it. What ACP allows is
a **second process** that opens the same session:

- `omp acp` advertises `loadSession`; `session/load` with the session id of
  a live terminal session replayed its history (user, tool and agent
  message chunks) in about a second. While the terminal then took another
  turn, the ACP process received no updates of it — only
  `available_commands_update`. A loaded session is a snapshot, not a
  follower.
- `opencode acp`, `codex-acp`, `claude-agent-acp` and `hermes acp` all
  advertise `loadSession` and/or `sessionCapabilities.resume`
  (`initialize` replies recorded on this machine).

So ACP gives "resume this conversation in a process the hub owns" — that
is a bot, and two processes writing one session file is undefined
behaviour for every harness. It is right for handing a session over to a
bot (detach the terminal, then resume), not for a live view beside it.

### Terminal parsing

herdr's own detection (`src/detect/`, one TOML manifest per harness in
`src/detect/manifests/`) matches screen text for status only — e.g.
`contains = ["showing detailed transcript"]` — and prefers hook reports
where a harness has them. It extracts no messages. Rebuilding a
conversation from a TUI's screen would break on every redraw, theme or
version; it is not an option for a chat view.

### How others do it

- **herdr** gets structured state only through hooks/plugins it installs
  into each harness (`src/integration/assets/`), and stores the reported
  session for `agent resume`.
- **Paseo** (`/tmp/mph-ref/paseo`) owns each agent through the harness's
  SDK or ACP, and for history **reads the transcript files**
  (`providers/claude/transcript-history.ts`, `providers/codex/thread-history.ts`),
  computing the same paths as above.

## Decision

**Follow the transcript herdr reports for the pane**, per harness, and send
input through herdr as today. ACP is not used for sessions. Terminal
parsing is not used. A harness whose transcript the hub cannot read keeps
today's view: terminal text plus answer keys.

| Harness | Source | Status |
| --- | --- | --- |
| omp, pi | JSONL at `agent_session.value` | observed; first to build |
| Claude Code | JSONL at `agent_session.value` | format from docs and Paseo |
| Codex | rollout JSONL at `agent_session.value` | format from Codex source |
| opencode | `opencode.db`, session `agent_session.value`, read-only | observed; later |
| others | none | text view |

## Message model

A session's chat uses the bot chat's types unchanged, so both apps reuse
their chat component:

- `ChatMessage { seq, at, role, text, done, failed }` from
  `mphant-protocol`. `seq` is the hub's position in its own reading of the
  transcript; `at` the entry's timestamp.
- Roles map as: harness user message → `User`; assistant text → `Bot`;
  tool call → `Action` (title = tool name and a short argument summary,
  `done` once its result is read, `failed` on an error result); a turn that
  ended in an error → `Problem` with `ProblemKind::Engine`. Thinking is not
  shown. Subagent/sidechain entries are folded into their parent's action.
- A pending question (an unanswered `ask`-style tool call while herdr says
  `blocked`) is shown as an `Action` that is not `done`, with the answer
  keys the text view already offers. Claude's permission prompts are not in
  its transcript; there the buttons come from herdr's `blocked` status and
  the screen, as today.

## Input and consistency

The composer sends text with herdr's `agent.prompt`/`send` exactly as the
text view does; answer buttons send keys. Nothing is written to the
transcript by the hub. Both views read the same agent, so they cannot
disagree: the chat shows the user's message when the harness writes it,
not when it is sent, and a message typed in the terminal shows up in the
chat the same way. Because omp and Claude write a reply whole, the chat
shows "working" (from herdr's status) until it appears; it does not stream.

## Privacy and bounds

Transcripts stay on the hub's machine. The hub sends a device only the
derived `ChatMessage`s, never paths or raw entries; tool results are cut to
a short summary. It reads only the file herdr names for a pane it
already serves, refuses paths outside the harness's own directory
(`~/.omp/agent/sessions`, `~/.claude/projects`, `~/.codex/sessions`), opens
them read-only, reads at most the last 1 MiB on first open and at most
`MAX_MESSAGE_BYTES` of history per request, and follows only panes some
device is viewing. Read-only devices may view; only control devices may
send.

## Failure modes

- No `agent_session` yet (opencode before its first turn, a harness
  without hooks): text view.
- File replaced (Codex revert, omp branch): herdr reports the new path; the
  hub restarts the reading and resends history.
- Unknown entry types: skipped; a format the hub cannot parse at all puts
  the session back on the text view.
- Transcript lags (Claude): the status from herdr is shown meanwhile.
- File truncated or rotated: reread from the start.

## Protocol (when built)

Gated by a protocol version (`Command::since`): `SessionChat { session,
limit }` answers with history as `ChatMessage`s and subscribes the
connection; `SessionChatMessage { session, message }` carries updates;
`Session` gains `chat: bool`, true while the hub can read its transcript.

## Milestones

1. Hub: read `agent_session` from herdr; follow omp/pi JSONL; the commands
   above; scripted-transcript tests in `tests/hub.rs`.
2. Claude Code and Codex readers, each tested on a recorded fixture.
3. Apps: Terminal/Chat switch, Chat default on Android, terminal on the Mac,
   using the bot chat component.
4. opencode through its database.

## What is not built, and why

Milestone 1 is not built in this change. The approach is clear, but only
omp's format and timing were observed live; Claude Code and Codex could
not be run here (not signed in, no local transcripts), and their formats
are taken from docs and source. The open point for the user is whether a
first version that covers omp/pi only — the one harness verified end to
end — is worth shipping before Claude and Codex fixtures are recorded on a
machine where they are signed in.
