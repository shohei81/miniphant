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

Grok Build was added in a third round (herdr 0.9.5, Grok Build 2.0.21
"unified", macOS, 2026-12-18), in a herdr of its own as above. Its account
had no usage left, so Grok ran with a `GROK_HOME` of its own in the scratch
directory, signed in with an API key for a scripted OpenAI-compatible
endpoint on `127.0.0.1` (a custom `[model.*]` in that `config.toml`). The
store, the hook and the TUI were Grok's own; only the model's words were
scripted. herdr's Grok hook was installed into that `GROK_HOME` with
`herdr integration install grok`. Same prompts, plus a failing command, a
question (`AskQuestion`), Ask mode refusing a command and a model error.
Its fixture, `grok.json`, holds the store's blobs at two moments (waiting
for permission, and the end); its protobuf blobs keep only the fields the
hub reads.

Rewinds and compactions were recorded in a fourth round (Claude Code
2.1.345 and codex-cli 0.174.0, macOS, 2026-12-18), driven through a
terminal of their own rather than herdr. Each harness ran with a home and
config directory of its own in a scratch directory (`HOME`,
`CLAUDE_CONFIG_DIR`, `CODEX_HOME`), a placeholder API key and a scripted
local endpoint in place of the model (`ANTHROPIC_BASE_URL`; a custom
`[model_providers.*]` for Codex), under a `sandbox-exec` profile that
refused the user's Keychain and their own `~/.claude` and `~/.codex`. No
account was signed in. Sanitised copies are the fixtures
`claude-rewind*.jsonl` and `codex-rewind/`.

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
(herdr's own `agent_resume.rs` `session_ref_from_report`). So the hub finds Claude
Code's and Codex's files from the id.

| Harness | Reported | When (observed) |
| --- | --- | --- |
| Claude Code | id | at start (`SessionStart` hook), before the file exists |
| Codex | id | with the first prompt (its `SessionStart` hook runs then) |
| opencode | id (`ses_…`) | with the first prompt |
| omp | path | at start |
| Grok Build | id (a UUID, `GROK_SESSION_ID`) | at start and on `/new` (`SessionStart` hook), only with herdr's Grok hook installed |

herdr's Grok hook lives in Grok's config directory (`$GROK_HOME/hooks/`,
`herdr.json` and `herdr-agent-state.sh`) and is not installed by default:
without it herdr detects Grok in the pane but keeps no `agent_session`,
which is what was seen on 2026-12-17. Grok runs it once folder trust allows
the user's hooks (a trusted folder, or `GROK_FOLDER_TRUST=0`).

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
- **Compaction** (`/compact`, or automatic when the context fills): a
  `system` entry with `subtype` `compact_boundary` and
  `compactMetadata.trigger` (`manual` or `auto`), then the summary as a
  `user` entry marked `isCompactSummary`, then (for `/compact`) the command
  as the user's entry. The boundary has no `parentUuid`; its
  `logicalParentUuid` names the entry it follows. The hub shows the
  boundary as a finished step, `compact: manual` or `compact: auto`, keeps
  what came before it, and leaves the summary out: the user did not write
  it. `/rewind`'s "Summarize from here" and "Summarize up to here" write
  the same boundary and summary (`summarizeMetadata.direction` `from` or
  `up_to`, `compactMetadata.preservedSegment` for the part kept as it
  was); the hub treats them like `/compact`.
- **Rewind** (`/rewind`, or esc twice, then "Restore conversation"):
  entries form a tree (`uuid`, `parentUuid`), and the conversation is the
  path to the latest entry. The rewind itself writes nothing. The next
  prompt names the entry before the message rewound to as its parent;
  everything after that entry stays in the file. An interrupted first
  prompt that got no reply is taken back the same way: the next prompt
  has no parent. Results of tool calls made at once branch off the path
  too, but no prompt is left behind there. The hub takes a message out when
  a new entry leaves behind a part of the path that holds one of the
  user's prompts. That part's messages and every later one are removed,
  so the chat changes only when the next prompt is written.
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
- **Compaction** (`/compact`): a `compacted` line with the summary the
  model goes on from, then an `item_completed` `ContextCompaction` item,
  in the same rollout. The item shows as a finished `compact` step; the
  summary is not part of the chat.
- **Rewind** (esc twice, ←/→ to a prompt, enter): Codex goes on in a
  **new rollout** of the same session,
  `rollout-<time>-<id>_<part id>.jsonl`. Its `session_meta` names what it
  goes on from: `history_base` `{thread_id, end_ordinal_exclusive,
  end_byte_offset}`. That is the first `end_byte_offset` bytes of the
  rollout of `thread_id` (the session's first rollout, or an earlier
  part), which end before the turn rewound to. The hub finds the newest
  rollout of the id and reads that chain of parts as one. While following,
  it looks for a newer rollout every 2 s. When one appears it sends
  `SessionCleared` and reads the new chain from the start. Codex also knows
  an `event_msg` `thread_rolled_back` with `num_turns` (seen in its binary,
  not in a rollout); the hub takes the last `num_turns` of the user's
  turns out, with everything after them.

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

### Grok Build

- **Where**: `$GROK_HOME/agent-host/sessions/<id>/session.sqlite`
  (`GROK_HOME` defaults to `~/.grok`), SQLite in WAL mode, made when the
  session starts (before its first prompt), beside `meta.json`. Grok's own
  guide describes `~/.grok/sessions/<cwd>/<id>/updates.jsonl`; 2.0.21 on
  its default ("daemon") route wrote only `prompt_history.jsonl` there.
- **Format**: Cursor's agent store. `ItemTable` row
  `agentHost:sessionManifest` is JSON naming the current root,
  `latestRootBlobIdHex`; `cursorDiskKV` rows `agentKv:blob:<sha256>` hold
  content-addressed blobs. The root blob is protobuf: field 1 lists, in
  order, the hashes of the conversation as the model sees it, each a JSON
  message `{"role", "content": [parts]}`: `system`; `user` (Grok's context,
  `<user_info>…`, `<system_reminder>…` and what the user typed as
  `<user_query>…</user_query>`, with `providerOptions.cursor.requestId`);
  `assistant` (parts `text`, `tool-call` with `toolCallId`, `toolName`,
  `args`); `tool` (parts `tool-result`, and
  `providerOptions.cursor.highLevelToolCallResult` with `isError` and an
  `output`/`outputDigest` of `success`, `failure` (with `exitCode`) or
  `rejected`). Field 8 lists one blob per turn (protobuf): its request id
  (1.3), start time (1.17.3, ms) and outcome (1.1000.5: 1 finished,
  2 cancelled with "cancelled from grok TUI", 3 error with its message,
  end time at 9). A new session's root is the empty blob.
- **Timing**: Grok writes a new root as a step completes: the user's
  message when the turn starts, a tool call together with its result, a
  reply whole when it ends (a slow reply streamed for 5 s was not in the
  store until it was cancelled; the part shown so far was then stored).
- **Permission**: in Auto-review mode a shell write asked "Allow `printf`?"
  and herdr reported `blocked`; `AskQuestion` showed its options and herdr
  reported `blocked` too. Unlike the others, **neither pending step is in
  the store** until it was answered: only the user's message is. In Ask
  mode the same command was refused without asking (`rejected`).
- **Interruption**: Ctrl+C ("Turn cancelled by user") kept the partial
  reply as an assistant message and set the turn's outcome to cancelled.
- **Rewind**: Grok Build has a `/rewind` that waits for the next prompt.
  It was not recorded. The hub reads a root that lists the start of the
  last one and then a new prompt (one with a request id) where one of the
  user's prompts was, as a rewind, when nothing listed from that prompt on
  is still listed. A root that drops messages any other way (a summary in
  their place) takes nothing out. Tested on the fixture's store with
  hand-made roots only.
- **Errors**: an HTTP 400 from the model ended the turn with outcome 3 and
  the message "API error (status 400 Bad Request): …"; a 503 was retried
  without end until cancelled.

### Latency through the hub

Measured live: the hub polls a followed transcript every 300 ms. A prompt
appeared in the chat 0.3–1.1 s after it was sent, a pending step together
with (within one poll of) herdr's `blocked`, and the end of a step 0.3 s
after the key that answered it, for all four harnesses. Grok's reader was
checked against the live store of the scratch session while Grok had it
open; it was not measured through the hub.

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
| Grok Build | `agent-host/sessions/<id>/session.sqlite`, found by id, read-only | built, recorded fixture; needs herdr's Grok hook |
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
- Grok Build: the user's words are what is inside `<user_query>`; its
  context and reminders are left out. A step is `failed` when its result
  is an error, a failure (non-zero exit) or rejected. A cancelled turn ends
  in `Stopped` and a failed one in its error, where the next prompt starts.
  Messages carry their turn's start time.

A pending question or permission prompt is the `Action` that is not `done`
while the session's status is `blocked`. Its options are only on the
screen, so the app offers the terminal's answer keys there, as today.
Grok Build stores no pending step, so for it `blocked` shows only the
screen text and the answer keys; the step appears, done, once answered.

## Protocol (built, protocol 2)

- `Session.chat: bool` — the hub can follow this session's transcript (a
  harness above with a valid reference). Absent from older hubs = false.
- `Command::SessionChat { session, limit }` → `ServerMessage::SessionHistory
  { id, session, messages }`, at most `limit` (≤ 1000) of the latest, fewer
  if they would not fit one message, and the connection follows the session
  from then on: `ServerMessage::SessionChat { session, message }` (a known
  `seq` replaces the old message), and `ServerMessage::SessionCleared {
  session }` (another conversation in the same pane, the transcript was
  cut, or messages were taken out by a rewind: forget the messages; the
  ones still there follow). Message numbers are the hub's own and start
  over with each `SessionChat`; the history replaces what the client held.
- `Command::LeaveSessionChat { session }` stops following. A connection
  follows at most 8 sessions; following ends with the connection, so a
  client asks again after reconnecting.
- Both are reads: read-only devices may follow. Sending stays `Prompt` and
  `Keys`.

The FFI exposes `Session.chat`, `Hub::follow_session(session, limit,
listener)` returning the history, a `SessionChatListener` (`message`,
`cleared`) per followed session, and `Hub::leave_session`.

### What the apps do (milestone 3)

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
- Transcript cut short, or another file put in its place: `SessionCleared`,
  read again from the start.
- A rewind (Claude Code, Codex, Grok Build) or an omp branch switch:
  `SessionCleared`, then the latest 200 messages that are still the
  conversation, with their old numbers (Codex: the new chain of rollouts,
  read from the start).
- A line that is not JSON, or one the hub does not know, is skipped; a line
  still being written waits for its end.
- File not there yet (Claude before its first prompt): empty history; the
  hub looks again every 2 s.
- Unknown entries are skipped; an unreadable file is reported once in the
  hub's log and tried again.
- Codex's older rollout layout (`event_msg` `user_message` /
  `agent_message` instead of items) was not seen and is not read: such
  sessions show tool steps only.
- Grok Build: messages its root drops other than by a rewind (as above)
  stay in the chat until it is followed again. Its older `updates.jsonl`
  sessions are not read.
- omp: its entries form a tree too (`id`, `parentId`); the chat is the path
  from the root to the active leaf: the last entry, or the one its
  `activeLeafId` names (`null`: no leaf; unknown: the last entry without
  one). Going on from an entry off that path (`/tree`) is a branch switch,
  as above. An entry whose parent was not read follows the leaf; a repeated
  id is skipped. A `compaction` entry shows as a finished `compact` step
  and a `branch_summary` (the summary `/tree` writes of the branch left) as
  a `branch summary` step, in place of the summary text. A `/clear`
  (`reset_boundary`) ends the conversation before it on its branch:
  `SessionCleared`, then what follows it, even messages whose entries the
  hub no longer holds. Back on a branch without that `/clear`, what came
  before it is the conversation again. Read from omp's published format and
  synthetic fixtures; a branch switch was not recorded live.

## Milestones

1. Hub, protocol and FFI for all four harnesses — built, tested on the
   recorded fixtures (`transcript.rs` unit tests, `tests/hub.rs`
   `a_session_reads_as_a_chat_that_follows_its_transcript`) and against
   live sessions.
2. (Merged into 1.)
3. Apps, as listed above.
4. pi once its transcript is observed; Codex's older layout if it matters.
5. Grok Build — built, tested on the recorded store (`transcript.rs`
   `grok_session_reads_as_a_chat_and_follows_its_store`) and read once
   from a live store; not yet through the hub and the apps.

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
