# A chat view of a session (#14, #22)

A session is a coding agent running in a herdr pane. The hub sees it as
herdr does: a status (`idle`, `working`, `blocked`, `done`) and terminal
text (`crates/mphantd/src/herdr.rs`). A chat view — messages, tool steps,
questions, a composer — needs the same conversation as a structured stream.
This document records what was found on a real machine and what the hub
does with it.

Evidence was gathered twice, each time in a herdr of its own
(`XDG_CONFIG_HOME` and `HERDR_SOCKET_PATH` pointed at a scratch directory,
its own `herdr server`) with throwaway agent sessions in scratch
directories under `/tmp`; nothing was sent to the user's own sessions and
none of their transcripts were read. The second round (herdr 0.9.5, Claude
Code 2.1.345, codex-cli 0.174.0, opencode 1.19.6, omp 19.4.11, macOS) drove
each harness through the same prompts: a plain answer, a file read, a step
that needs the user's permission, the answer to it, a long reply, and an
interruption. Sanitised copies of what was recorded are the test fixtures
in `crates/mphantd/tests/fixtures/sessions/`.

## What herdr reports

herdr keeps an `agent_session` per pane, reported by the integration hooks
it installs into each harness (`pane.report_agent_session`), and returns it
in `session.snapshot`:

```json
{"agent": "omp", "kind": "path", "source": "herdr:omp", "value": "<transcript path>"}
{"agent": "claude", "kind": "id", "source": "herdr:claude", "value": "d8282b37-…"}
```

herdr keeps a **path** only for omp and pi; for every other harness it keeps
the **session id** even when the hook sent a path too
(`agent_resume.rs` `session_ref_from_report`). So the hub finds Claude
Code's and Codex's files from the id.

| Harness | Reported | When (observed) |
| --- | --- | --- |
| Claude Code | id | at start (`SessionStart` hook), before the file exists |
| Codex | id | with the first prompt (its `SessionStart` hook runs then) |
| opencode | id (`ses_…`) | with the first prompt |
| omp | path | at start |

## Evidence per harness

### Claude Code

- **Where**: `~/.claude/projects/<start directory, every non-alphanumeric
  character as '-'>/<id>.jsonl` (`CLAUDE_CONFIG_DIR` moves `~/.claude`).
  The file appears with the first prompt.
- **Format**: JSON lines. `type` `user` and `assistant` hold the
  conversation, each with `uuid`/`parentUuid`, `timestamp`, `isSidechain`
  (subagents) and `message` as in Anthropic's API; an assistant message is
  written as **one entry per content block** (thinking, text, tool use),
  sharing `message.id`. Tool results are `user` entries with `tool_result`
  parts (`tool_use_id`, `is_error`) and a `permissionDecision`. Everything
  else is Claude Code's bookkeeping and is skipped: `attachment` entries
  (tens of kilobytes each: the user's instructions, skills, hook output),
  `api-request`, `api-request-blob`, `api-request-shape`, `mode`,
  `permission-mode`, `session-owner` (account ids), `file-history-*`,
  `ai-title`, `last-prompt`, `system` (`turn_duration`,
  `stop_hook_summary`). A few small prompts made a 400 KB file.
- **Timing**: the user's entry is written when the prompt is submitted; an
  assistant block when it is complete — a 60-line answer appeared at once,
  together with `idle`. No token streaming.
- **Permission**: in its default mode ("manual"; the user's default here was
  "auto", which asks nothing) Claude Code asked "Do you want to create
  out.txt?" with numbered options. The `tool_use` entry was written ~0 ms
  before herdr reported `blocked`; its `tool_result` came when `1` was
  pressed. The prompt itself is not in the transcript.

### Codex

- **Where**: `~/.codex/sessions/YYYY/MM/DD/rollout-<local time>-<id>.jsonl`
  (`CODEX_HOME` moves `~/.codex`).
- **Format**: JSON lines `{timestamp, type, payload}`. In 0.174
  `event_msg`/`item_completed` carries the conversation as items:
  `UserMessage` (what the user typed, nothing else), `AgentMessage` (with
  `phase` `commentary` or `final_answer`), `CommandExecution`.
  `response_item` carries the model's view: `message` with roles
  `developer` (system prompt, skills list) and `user` (including Codex's
  `<environment_context>`, which is not the user's), `custom_tool_call`
  (`exec` with a JavaScript `input` such as
  `tools.exec_command({cmd:"head -n 1 notes.txt"})`) and its `_output`
  (with `exit_code`), `reasoning` (encrypted). Also `session_meta` (with the
  whole system prompt and account ids), `turn_context`, `world_state`,
  `token_count`, `task_started`/`task_complete`, `turn_aborted`.
- **Timing**: items are written as they complete, a long reply whole at the
  end.
- **Permission**: with `-s read-only` Codex asked "Would you like to run the
  following command?" (`y`/`p`/esc). The `custom_tool_call` (with
  `sandbox_permissions: require_escalated` and a justification) was written
  when herdr reported `blocked`; the output and `CommandExecution` item came
  after `y`. The prompt itself is not in the rollout.
- **Interruption**: esc wrote `turn_aborted`.

### opencode

- **Where**: no files; `~/.local/share/opencode/opencode.db` (SQLite, WAL;
  `XDG_DATA_HOME` moves it), tables `message` (`data.role`, `data.error`)
  and `part` (`data.type`: `text`, `reasoning`, `tool`, `step-start`,
  `step-finish`), each row with `time_created`/`time_updated` in ms.
- **Timing**: rows are **updated in place**: a text part was seen with part
  of its text and again finished (`time.end` set); a tool part goes
  `pending`/`running` → `completed`/`error`. opencode is the only one of the
  four whose replies can be followed while they are written.
- **Permission**: reading a file outside the project asked "Access external
  directory" (Allow once / Allow always / Reject). The tool part stayed
  `running` while herdr reported `blocked`, and completed after enter.

### omp

- **Where**: the path herdr reports, under `~/.omp/agent/sessions`.
- **Format**: JSON lines with `type` (`session`, `model_change`, `message`,
  `custom`, `model_usage`, `credential_pin`, …); `message` entries carry
  `role` `user`, `assistant` (`content` parts `text`, `thinking`, `toolCall`
  with `id`, `name`, `arguments`; `stopReason`) or `toolResult`
  (`toolCallId`, `isError`).
- **Timing**: each entry within a few ms of its event; an assistant message
  whole when it ends.
- **Permission**: omp asks nothing by itself; asked to, it used its `ask`
  tool. The `toolCall` was written as herdr reported `blocked`, the
  `toolResult` ("User answers: …") when enter was pressed.

### Latency through the hub

Measured live: the hub polls a followed transcript every 300 ms. A prompt
appeared in the chat 0.3–1.1 s after it was sent, a pending step together
with (within one poll of) herdr's `blocked`, and the end of a step 0.3 s
after the key that answered it, for all four harnesses.

### What does not work

- **ACP cannot attach to a terminal session.** ACP is one client per agent
  process over stdio. `omp acp` `session/load` of a live terminal session
  replayed its history but received none of the terminal's later turns; two
  processes writing one session is undefined for every harness. ACP is for
  bots, and for handing a session over to one, not for a view beside it.
- **Terminal parsing.** herdr's own detection matches screen text for status
  only. Rebuilding messages from a TUI's screen breaks on every redraw,
  theme and version.

## Decision

The hub **follows the transcript herdr names for the pane**, read-only, per
harness, and sends input through herdr exactly as the terminal view does.

| Harness | Source | Status |
| --- | --- | --- |
| Claude Code | JSONL, found by id | built, recorded fixture |
| Codex | rollout JSONL, found by id | built, recorded fixture |
| opencode | `opencode.db`, rows of the session id, read-only | built, recorded fixture |
| omp | JSONL at the reported path | built, recorded fixture |
| pi | same format as omp, not observed | not offered |
| Grok Build | none yet: herdr 0.9.5 starts and detects it (`agent.start` kind `grok`) but reported no `agent_session` at start (2026-12-17) | terminal view |
| others | none | terminal view |

### Mapping

Messages use the bot chat's `ChatMessage` unchanged:

- what the user typed → `User`; text the agent wrote → `Bot` (Codex
  commentary included, thinking never);
- a tool call → `Action`, titled `tool: subject` (the command, path,
  pattern, query…; for Codex's `exec` the command inside the script), not
  `done` until its result is read, `failed` on an error result (Codex: a
  non-zero exit code);
- an interruption → `Problem` `Stopped`; an error the harness wrote
  (Claude's API error messages, omp `stopReason: error`, Codex `error`,
  opencode `data.error`) → `Problem` in the harness's own words, its kind
  guessed like an ACP error;
- Claude Code's own injections (`<system-reminder>`, `<local-command-…>`,
  `isMeta`, sidechains) are left out; a slash command shows as `/name args`.

A pending question or permission prompt is the `Action` that is not `done`
while the session's status is `blocked`. Its options are only on the
screen, so the app offers the terminal's answer keys there, as today.

## Protocol (built, protocol 2)

- `Session.chat: bool` — the hub can follow this session's transcript (a
  harness above with a valid reference). Absent from older hubs = false.
- `Command::SessionChat { session, limit }` → `ServerMessage::SessionHistory
  { id, session, messages }`, at most `limit` (≤ 1000) of the latest, fewer
  if they would not fit one message, and the connection follows the session
  from then on: `ServerMessage::SessionChat { session, message }` (a known
  `seq` replaces the old message) and `ServerMessage::SessionCleared {
  session }` (another conversation in the same pane, or the transcript was
  cut: forget the messages). Message numbers are the hub's own and start
  over with each `SessionChat`; the history replaces what the client held.
- `Command::LeaveSessionChat { session }` stops following. A connection
  follows at most 8 sessions; following ends with the connection, so a
  client asks again after reconnecting.
- Both are reads: read-only devices may follow. Sending stays `Prompt` and
  `Keys`.

The FFI exposes `Session.chat`, `Hub::follow_session(session, limit,
listener)` returning the history, a `SessionChatListener` (`message`,
`cleared`) per followed session, and `Hub::leave_session`.

### What the apps must do (milestone 3, not built here)

1. Show the conversation of a session whose `chat` is true; its terminal
   moves to the session's right pane (Android: the pane screen), beside
   the session's files and changes (protocol 14).
2. On opening Chat, call `follow_session(id, 200, listener)`, show the
   result with the bot chat component, apply `message` by `seq`, clear on
   `cleared`; call `leave_session` when the view closes.
3. Call `follow_session` again after every `status_changed(connected)`.
4. Show "working" from the session's status until the reply arrives
   (Claude, Codex and omp write replies whole).
5. When the status is `blocked`, show the screen text (`read`) and the
   answer keys beside the open step; the composer sends `prompt`.
6. Before protocol 2 (`follow_session` refused as too old) and when `chat`
   is false, keep the terminal view.

## Privacy and bounds

Transcripts stay on the hub's machine; devices get only the derived
messages, never paths of transcripts or raw entries. The hub reads only
what herdr names for a pane it serves, only inside the harness's own
directory (resolved, so `..` and symlinks out are refused), ids only of
letters, digits, `-` and `_`, files and the database read-only. It reads at
most the last 8 MiB of a file when following starts (Claude Code's
bookkeeping makes a 1 MiB tail a handful of turns), at most 4 MiB per poll,
skips lines over 8 MiB, keeps 1000 messages per session, cuts a message at
32 K characters and a title at 160, and follows only sessions a connection
asked for, stopping when none does.

## Failure modes

- No `agent_session` yet (opencode and Codex before their first prompt, a
  harness without hooks): `chat` false, terminal view.
- Reference changes (a new conversation in the pane): `SessionCleared`,
  then the new transcript.
- Transcript cut short: `SessionCleared`, read again from the start.
- File not there yet (Claude before its first prompt): empty history; the
  hub looks again every 2 s.
- Unknown entries are skipped; an unreadable file is reported once in the
  hub's log and tried again.
- Codex's older rollout layout (`event_msg` `user_message` /
  `agent_message` instead of items) was not seen and is not read: such
  sessions show tool steps only.

## Milestones

1. Hub, protocol and FFI for all four harnesses — built, tested on the
   recorded fixtures (`transcript.rs` unit tests, `tests/hub.rs`
   `a_session_reads_as_a_chat_that_follows_its_transcript`) and against
   live sessions.
2. (Merged into 1.)
3. Apps, as listed above.
4. pi once its transcript is observed; Codex's older layout if it matters.

## Model and effort of the next turn (#69)

A session's chat sends what the user types to the harness as a prompt
(`agent.prompt` through herdr), so a slash command typed in the composer is
the harness's own. The composer's Model and Effort menus send exactly such a
command, for the harnesses whose command takes the choice as an argument.
The table is `crates/mphant-ffi/src/turn.rs`; it was read from the
harnesses' own command definitions (Claude Code 2.1.345, omp 19.5.0, codex-cli
0.174.0, opencode 1.19.6), not from a live session.

| Harness | Model | Effort |
| --- | --- | --- |
| Claude Code | `/model <alias>`: default, opus, sonnet, haiku | `/effort <level>`: low, medium, high, xhigh, max |
| omp | `/model <name>` takes any model omp knows; no list to offer, so the menu says so and the user types it | `/effort <level>`: off, minimal, low, medium, high, xhigh, max, auto (omp refuses a level its model lacks) |
| Codex | `/model` opens a picker for model and reasoning effort in its terminal and takes no name: not offered | (in the same picker) |
| opencode | `/models` opens a picker in its terminal: not offered | none |
| others | nothing known: not offered | none |

The provider and the harness are fixed for a running session. The Model menu
says so and leads to New session.

The session's header names the repository and branch it works on: the hub
runs `git rev-parse --git-common-dir --abbrev-ref HEAD` in the session's
folder when herdr reports a change, at most every 3 s per folder, and names
a linked worktree after its main repository.
