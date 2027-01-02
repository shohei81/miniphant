# A session as a conversation

A session is a terminal the hub keeps ([terminals.md](terminals.md)). When a
coding agent runs in it, the hub can also show what was said as messages:
your words, the agent's, and its steps, those that are done folded into one
line. This document records where each agent writes its conversation down and
what the hub makes of it.

The hub follows the agent's own **transcript**, read-only: rebuilding messages
from what a terminal shows breaks with every redraw, theme and version. Only
the answer that is being written comes from elsewhere, until the transcript has
it ([below](#while-an-answer-is-written)). What you type still goes to the
agent's terminal.

The formats below were recorded from real agents (Claude Code 2.1.345,
codex-cli 0.174.0, opencode 1.19.6, omp 19.4.11, pi 1.11.0, Grok Build 2.0.21,
Antigravity 1.6.4, macOS, December 2026) with throwaway homes and, for rewinds,
Grok Build and Antigravity, a scripted endpoint in place of the model. Sanitised copies are the test
fixtures in `crates/mphantd/tests/fixtures/sessions/`.

## Which transcript

Several agents may work in one folder, so the folder alone does not tell. In
this order the hub takes

1. what the agent's own hook reported. Claude Code is started with a
   `SessionStart` hook, given for that start only, that runs `mph hook
   claude`; it tells the terminal's host the conversation's id, at the start
   and again after `/clear` and `/resume`. pi tells it in the same way, through
   the extension that also tells [what it writes](#while-an-answer-is-written):
   at the start and after `/new`, `/resume`, `/fork` and `/clone`. Then what an
   agent notes itself of its process or terminal: Claude Code in
   `~/.claude/sessions/<pid>.json`, omp in
   `~/.omp/agent/terminal-sessions/<tty>`, Grok Build in
   `~/.grok/active_sessions.json`. Antigravity holds a lock on
   `presence/<id>.lock` for the conversation it shows, Codex one on
   `~/.codex/thread-writer-locks/<id>.lock` for each that it has open, the one it
   went to last with the latest time: the hub looks which of these files the
   process has open;
2. the id the agent was started with (`claude --session-id`, `omp
   --session-id`, `pi --session-id`, or the one it goes on with);
3. the conversation that a pi started by hand shows when it says `Resumed
   session`: the one whose last lines stand above that, of those pi kept
   (`crates/mphantd/src/transcript/resumed.rs`). When two end the same as far as
   the screen goes, neither is taken;
4. the conversation in that working folder that the terminal is named after:
   opencode and Codex put its name into their title. Grok Build does, too, which
   tells apart those it has open, but only with the next prompt: which of them
   `/resume` went back to stands in `~/.grok/logs/unified.jsonl` before
   (`session.resume.ended`, with the `sid`), about a second later. Of its dashboard
   nothing is written there, but once that was open the top row names the session,
   and the number it has: `Fix the build │ main ~/proj … ‹ 2/3 › │ [Dashboard]`. What
   it names there counts before everything else. A narrow terminal has no room for
   the name, and the dashboard shows none: the one named last stays until something
   newer is known;
5. the newest transcript in the agent's own directory for that working
   folder, written since the program started and not taken by another session.

The last rule is not for Antigravity. One that you started by hand with
a shared server (`sharedServer`, off by default) holds no lock itself, so the hub
shows its terminal only. Codex started by hand shares one, and holds none either:
there its title tells.

So an agent you started by hand in a shell has a conversation too. The user's own
configuration is not touched. What `/resume` chose shows at once. It does so only
with the next prompt in a pi started by hand where two conversations end the same,
and in Grok Build when it goes back through its dashboard to one of two with the
same name, or in a terminal too narrow for the name.

## The formats

### Claude Code

- **Where**: `~/.claude/projects/<start directory, every non-alphanumeric
  character as '-'>/<id>.jsonl` (`CLAUDE_CONFIG_DIR` moves `~/.claude`).
  The file appears with the first prompt.
- **Format**: JSON lines. `type` `user` and `assistant` hold the
  conversation, each with `uuid`/`parentUuid`, `timestamp`, `isSidechain`
  (subagents) and `message` as in Anthropic's API; an assistant message is
  written as **one entry per content block** (thinking, text, tool use),
  sharing `message.id`. What a newer Claude model tells the user between two
  steps is a `thinking` block too: the head of its `signature`, a protobuf
  message, has `narration` in field 8 where a thought has `thinking`, whose text
  is mostly empty. Tool results are `user` entries with `tool_result`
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
  together with `idle`. An interrupted answer is written down as far as it
  went.
- **Permission**: Claude Code asked "Do you want to create out.txt?" with
  numbered options. The `tool_use` entry was written as the question appeared;
  its `tool_result` came when `1` was pressed. The question itself is not in
  the transcript.

### Codex

- **Where**: `~/.codex/sessions/YYYY/MM/DD/rollout-<local time>-<id>.jsonl`
  (`CODEX_HOME` moves `~/.codex`). One that was not used for a while Codex
  packs into `….jsonl.zst`; `codex resume` unpacks it as it starts, before
  anything is said.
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
  as the question appeared; the output and `CommandExecution` item came
  after `y`. The question itself is not in the rollout.
- **Interruption**: esc wrote `turn_aborted`, and nothing of the answer it cut
  short.
- **Errors**: `error` with its `message` in the `task_complete` that ends the turn
  (0.155 to 0.178); no `error` event was seen from these.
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
  it looks for a newer rollout every 2 s, or 2.5 s when nothing happens. When
  one appears it sends `SessionCleared` and reads the new chain from the
  start. Codex also knows
  an `event_msg` `thread_rolled_back` with `num_turns` (seen in its binary,
  not in a rollout); the hub takes the last `num_turns` of the user's
  turns out, with everything after them.

### opencode

- **Where**: no files; `~/.local/share/opencode/opencode.db` (SQLite, WAL;
  `XDG_DATA_HOME` moves it), tables `message` (`data.role`, `data.error`)
  and `part` (`data.type`: `text`, `reasoning`, `tool`, `step-start`,
  `step-finish`), each row with `time_created`/`time_updated` in ms.
- **Timing**: rows are **updated in place**: a text part is there, empty,
  when the text begins, and has all of it when it ends (`time.end` set); a tool
  part goes `pending`/`running` → `completed`/`error`.
- **Permission**: reading a file outside the project asked "Access external
  directory" (Allow once / Allow always / Reject). The tool part stayed
  `running` while it asked, and completed after enter.

### omp

- **Where**: under `~/.omp/agent/sessions`.
- **Format**: JSON lines with `type` (`session`, `model_change`, `message`,
  `custom`, `model_usage`, `credential_pin`, …); `message` entries carry
  `role` `user`, `assistant` (`content` parts `text`, `thinking`, `toolCall`
  with `id`, `name`, `arguments`; `stopReason`) or `toolResult`
  (`toolCallId`, `isError`). A `thinking` part with `narration: true` is what a
  Claude model told the user between two steps.
- **Timing**: each entry within a few ms of its event; an assistant message
  whole when it ends. The file appears with the first answer: until then the
  prompt is not in it either.
- **Permission**: omp asks nothing by itself; asked to, it used its `ask`
  tool. The `toolCall` was written as the question appeared, the
  `toolResult` ("User answers: …") when enter was pressed. Set to ask before each
  tool, it writes a `custom` entry `tool_approval_requested` with the `toolCallId`
  behind the call, and `tool_approval_resolved` with the answer.

### pi

- **Where**: `~/.pi/agent/sessions/--<folder, / as ->--/<time>_<id>.jsonl`.
  `PI_CODING_AGENT_DIR` moves `~/.pi/agent`; `PI_CODING_AGENT_SESSION_DIR` and
  `sessionDir` in `settings.json` name another place, where all files lie side by
  side. The hub knows the variables only if it was started with them, and the
  setting only when it is a whole path or begins with `~/`; a project's own
  setting it does not see. The file appears with the first prompt.
- **Format**: the one omp's comes from, read by the same code. What differs:
  `model_change` has `provider` and `modelId`; `session_info` the name given with
  `/name`; a `thinking` part has the signature of the model's API
  (`thinkingSignature`), which tells what a Claude model said between two steps
  as in Claude Code's; a result has `durationMs`, and an edit's `details` a
  numbered `diff`. A message with the role `system` holds the prompt and the
  tools, one with `bashExecution` a command of the user's own (`!ls`), which
  shows as a step.
- **The user's words** hold what pi put in their place: a skill's whole text
  shows as `/skill:name words` again, the files of `pi @file` beside the message.
  A prompt template shows as the text it stands for: nothing says that it was
  one. What an extension adds (`custom_message`) is left out.
- **Timing**: each entry within a few ms of its event; the prompt at once, an
  assistant message whole when it ends.
- **Branches**: `/tree` writes nothing until the next prompt, which names what it
  follows; from then on the conversation is that branch. `/fork`, `/clone` and
  `/new` begin another file.
- **Interruption**: `stopReason` `aborted`, with what was written so far.
- **Errors**: `stopReason` `error` with `errorMessage`. pi tries again up to three
  times, and each failure shows.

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
- **Permission**: in Auto-review mode a shell write asked "Allow `printf`?",
  and `AskQuestion` showed its options. Unlike the others, **neither pending step is
  among the messages** until it was answered. Since 2.0.25 the root itself has it, as
  JSON in field 4; 2.0.21 wrote nothing of it. In Ask mode the same command was
  refused without asking (`rejected`).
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

### Antigravity

- **Where**: `~/.gemini/antigravity-cli/conversations/<id>.db`, SQLite in WAL
  mode, there with the first prompt.
- **Format**: the table `steps`, a row for each step with `idx`, `step_type`,
  `status` and `step_payload`, a protobuf message. Types: 14 what the user said,
  15 an answer, 17 an error, 23 a compaction, 101 a message of the system, 132 a
  tool. The payload has the time in field 5, with a tool call's name and JSON
  arguments and the id of the turn (`execution`); the user's words in 19, the
  answer in 20, the error in 24, a tool's result in 140, with its exit code or
  the lines of an edit. The message is `gemini_coder.Step`,
  whose descriptors the program itself holds. The table `gen_metadata` names the model of each
  answer, `executor_metadata` how a turn ended.
- **Timing**: rows are **updated in place**. An answer is written about every
  0.3 s while it grows, in its own Markdown. A tool is there from its call on,
  also while it asks. A command that goes on in the background keeps its step
  open until it ends.
- **Permission**: the step stayed open while it asked, with the `status` 9. "No" to a
  command ends the turn, and so reads as `Stopped`.
- **Interruption**: the partial answer stays, and the turn's end says that the user
  cancelled it.
- **Compaction** (`/compact`): a step of type 23. It shows as a `compact` step; the
  summary is not part of the chat.
- **Rewind** (`/rewind`, or esc twice): the rows from that prompt on are gone at
  once, and so are the messages. `/new`, `/clear` and `/fork` begin another
  database.
- **Errors**: the message shown to the user, or else the short one; never the
  stack trace beside it.

### How full the context is

`Session.context` ([terminals.md](terminals.md#what-the-hub-makes-out)) is read from
the transcript as well, also when nobody follows the conversation
(`crates/mphantd/src/transcript/uses.rs`):

| | Tokens of the last answer | How many there is room for | After a compaction |
| --- | --- | --- | --- |
| Claude Code | `message.usage`: `input_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens` and `output_tokens`, the same in each line of one answer | `[1m]` in `requestedModel`; else `runtime.max_input_tokens` in `~/.claude/cache/model-catalog/*.json`, there with a subscription | absent: `compactMetadata.postTokens` leaves out the system's prompt and the tools |
| Codex | `token_count`: `last_token_usage.total_tokens` (`total_token_usage` is the sum of all answers) | `model_context_window` there and in `task_started`; else `context_window`, of which it fills `effective_context_window_percent`, in its list of models | a `token_count` right behind it |
| omp | `usage` of an assistant's `message` (`model_usage` is a call beside the conversation) | `contextWindow` in its list | `tokensAfter` |
| pi | the same | the same | absent |
| opencode | `data.tokens` of the last answer; one with `summary` is a compaction's own | `limit.context` in its list | absent |
| Grok Build | field 5.1 of the root blob | field 5.2; `context_window` of your own models in `config.toml` | another root has it |
| Antigravity | `gen_metadata`: the numbers 2 to 5 in 1.4 | 1.9.10.4 | absent while a step of type 23 stands behind the steps of the answer, which field 2 lists |

- **Claude Code's older models** (`overflow` in the catalog) may take the size that
  stands there only when `[1m]` is asked for, so without that none is told of them.
  Signed in with a key there is no catalog, and the tokens stand alone.
- **A rewind** counts once the transcript shows it: for Claude Code, omp, pi and Grok
  Build with the next prompt. An entry that follows another one than the latest takes
  the number away until the next answer; the results of tools that Claude Code called
  at once are the exception.
- An answer that failed or was cut short says 0 or too little, and does not count.

### Limits and money

`Command::Usage` reads how much of each account's limits is used
(`crates/mphantd/src/usage.rs`):

| | The numbers | Whose they are |
| --- | --- | --- |
| Claude Code | `cachedUsageUtilization` in `~/.claude.json`: the windows by name, those of a single model in `limits`, money in `spend`, before that `extra_usage` | `accountUuid` there; the organization, the address and the plan in `oauthAccount`, if that is the same account |
| Codex | the last `rate_limits` in a rollout, with `credits`, `individual_limit` and `plan_type` | `creator_user_id` and `creator_account_id`, the workspace, in the rollout's first line |
| omp | `~/.omp/agent/agent.db`, for every provider it is signed in to: `cache` has the last report of each account for a day, `usage_history` its limits by the hour | in the report's `metadata`; `account_key`, `account_id` and `email`. For ChatGPT its account is the workspace |

- **omp's database** has the logins in it, too. Only the columns with the numbers and
  the kinds of the logins are read, in one go, and never written. While omp has the
  file to itself there is no reading.
- Codex does not change who began a conversation when somebody else goes on with it.

What is paid by use is what they wrote down with this month's conversations, and only
where a login is a key (`crates/mphantd/src/usage/spent.rs`):

| | Used | A key when |
| --- | --- | --- |
| omp | `usage` of `message` and `model_usage`, with `cost.total` | `credential_type` of the message's `credentialId` in `agent.db` is `api_key`; without one, all logins of the provider are |
| pi | the same | `type` in its `auth.json` is `api_key` |
| opencode | `cost` and `tokens` of an assistant's `message` | `type` in its `auth.json` is `api` |
| Claude Code | `message.usage`; the cost of a whole conversation so far in `cost-state`, written when it stops | `~/.claude.json` has a `primaryApiKey`, or a key was approved and nobody is signed in |
| Codex | `last_token_usage` in `token_count`; no cost | `auth.json` has a key and no `tokens`; a conversation with a plan or a creator does not count |

- A key that only stands in the environment is not seen, but for Claude Code.
- **Read once**: the hub remembers how far it read each file, and what was used in each
  quarter of an hour, from which today and this month are cut where the device is. The
  first time this can be more than a gigabyte. The answer waits three seconds for it;
  if that is too short, a later one has it. Without a key nothing is read.

### Earlier conversations

`Command::Conversations` lists the conversations that can be gone on with
(looked at with Claude Code 2.1.358, Codex 0.178, omp 19.8.14, pi 1.11.0,
opencode 1.19.0, Grok Build 2.0.25 and Antigravity 1.6.4):

| | Read from | Title | Left out, beside those in which the user said nothing |
| --- | --- | --- | --- |
| Claude Code | the start and the last 64 KiB of `projects/*/*.jsonl` | `custom-title`, `ai-title`, `summary` entries, the latest of each; Claude Code writes them again near the end as the file grows | those in which every `entrypoint` begins with `sdk-` (`claude -p`), sidechains |
| Codex | the table `threads` in the newest `~/.codex/state_<n>.sqlite`; the rollouts may be packed | `name` | `source` other than `cli` and `vscode` (`codex exec`, reviews, subagents), archived ones, those whose rollout is gone |
| omp | the start and the end of `sessions/*/*.jsonl` | the first line, `title`, which omp writes again in its place | subagents': their transcripts lie a folder deeper |
| pi | the start of `sessions/*/*.jsonl`, the names in the rest of it, and the end | the latest `session_info` | none: those of subagents that an extension starts are listed, unless it starts them with `--no-session` |
| opencode | the tables `session`, `message`, `part` | `title`, unless it is `New session - <time>` | those with a `parent_id`, archived ones, those whose `permission` denies `question` (`opencode run`) |
| Grok Build | `meta.json` in the conversation's folder | `title`: the first prompt, later one Grok makes | those without a title (subagents'), archived ones, those with a file `grok-headless` beside it (`grok -p`) |
| Antigravity | `conversation_summaries.db` | `title`, once it made one | subagents' and those of `agy -p` (`non_top_level`), archived ones, those of other Antigravity programs, which have no database here |

- **Without a title** it is the user's first words, on one line: without files
  sent along, `<system-reminder>` and the like, and the part Codex's app and
  extension put before `## My request`. A command such as `/review` counts when
  the agent answered it; `/model` and `/clear` alone are nothing said.
- **`omp -p`** and `pi -p` write the same as with a user, so those are listed.
- **The folder** is the one the agent was started in, as the transcript says it.
  Claude Code files a conversation under it and looks for it from there, also
  when it worked elsewhere later.
- **The time** is that of the last message, for Codex of the user's last one
  (`recency_at`): opening a conversation again changes the files' times, too.
- What was read of a file is remembered until its size or time changes, and
  files older than all that are asked for are not opened.
- SQLite can open a database in WAL mode only to read it while another program
  has it open. After that the hub opens it as one that does not change
  (`immutable`), so that nothing is written beside it.

`Command::FindConversations` finds those of them in which something was said
(`crates/mphantd/src/transcript/search.rs`):

- **What counts** is what the user or the agent said, as the conversation shows it:
  no tool's input or output, no thoughts, nothing a harness wrote itself, no summary
  of a compaction, and nothing that a rewind took out.
- **Bytes first.** Up to four threads read the files piece by piece and look for the
  words as JSON has them: quotes, backslashes and line breaks escaped, other than
  ASCII letters as they are or as `\uXXXX`. Only a line that has them is parsed, and
  one of a tool's result not even then. Once somebody said them, the conversation is
  gone through from its start, for its rewinds.
- **Codex**: a packed rollout is not unpacked. What was said in it is read from
  `~/.codex/thread_history_<n>.sqlite` (`thread_items`), from which Codex shows a
  thread itself. A Codex from before that file finds only what is not packed.
- **opencode, Grok Build and Antigravity** are searched row by row, the last two
  only where something is said: in the messages that Grok's latest root lists, and
  in Antigravity's steps of kind 14 and 15.
- **Two seconds** at most, the conversations used last first. What was found by then
  is the answer, `truncated`. After a restart of the machine, when nothing of the
  files is in memory, that may leave out old ones; asking again goes further.
- A command is found by its name or by what follows it, not by both together:
  Claude Code and pi write `/model haiku` in pieces.

### Subagents

An agent can start others to work for it, and those others again. Each has a
conversation of its own, in the format of its harness. Recorded from Claude Code
2.1.358, Codex 0.178.0, omp 19.8.14, opencode 1.19.0, Grok Build 2.0.25 and
Antigravity 1.6.4, each in a throwaway home with a scripted model; pi has none:

| | Its conversation | Whose it is, what it is to do, its kind |
| --- | --- | --- |
| Claude Code | `<id>/subagents/agent-<id>.jsonl` beside the conversation's file, those of subagents too; every entry has `isSidechain` | `agent-<id>.meta.json` beside it: `parentAgentId`, `description`, `agentType` |
| Codex | a rollout as any other, at `threads.rollout_path` | `thread_spawn_edges` in `~/.codex/state_<n>.sqlite`; `agent_path` (`/root/fix_the_tests`), or `preview`, what it was told first; `agent_role` |
| omp | `<Name>.jsonl` in the folder named like the conversation's file; one that it starts, in `<Name>/<Name>.<Child>.jsonl` | the names themselves; `session_init.agent` |
| opencode | a session with `parent_id`, in the same database | that, and its title: `Look at the parser (@explore subagent)` |
| Grok Build | a folder of its own among the conversations | in `~/.grok/data.sqlite`, `agentHostDaemon:subagentChild:<parent>:<call>` names it and `agentHostDaemon:execConfig:<id>` its `subagentType`; the call's `description` in the parent's messages |
| Antigravity | a database of its own among the conversations | `conversation_summaries.db`: `parent_conversation_id`, `agent_name`; the `Role` it was given in the call that its step 0 points to (field 40 of the metadata) |

| | How it ended |
| --- | --- |
| Claude Code | `finished` or `stoppedByUser` in its `meta.json`, gone again when it is told to go on; else an answer with another `stop_reason` than `tool_use`. An API error has failed |
| Codex | `task_complete`, with an `error` if it failed, or `turn_aborted`. The `status` of the edge stays `open` |
| omp | an answer that calls no tool, by its `stopReason`: `error` has failed, but may be tried again until its answer stands in `<Name>.md` |
| opencode | the last message has `time.completed` and does not end in `tool-calls`; `MessageAbortedError` was stopped, any other `error` has failed |
| Grok Build | the end of its latest turn; that it failed only its parent is told, in the result of the call or a `<system_notification>` |
| Antigravity | `status` and `not_fully_idle` in the list; its last step an error has failed |

An agent that is killed writes nothing of it down, nor does a machine that goes
down. So one counts as at work only while its conversation has no end **and**
something was written there since the agent's process started, half an hour ago at
most, or two hours while a tool runs; one that waits for a subagent of its own at
work is at work, too. What has no end and is not at work is `unknown`.

- **Claude Code** runs them beside its own turn, and Esc does not stop them.
  `/clear` does not either: those at work go on in the new conversation, where
  their transcript follows with their next entry.
- **Not written down**: Codex keeps the task it gives encrypted, so the
  conversation begins with the answer. Grok Build writes a step down once it is
  done. omp's `/clear` ends them.

## What the hub makes of them

A transcript somebody looks at is read at once when something happens in its
session: its terminal prints, or the agent's hook tells something. Then it is read
every 300 ms until nothing has happened for 6 s, as an agent may write down a
little later what it shows. After that it is read every 2.5 s, for what is
written without a sign: by another program that has the conversation open, say.
opencode's and Antigravity's databases are searched only when SQLite says that
they changed. For each entry the hub makes at most one message (`ChatMessage`):

- what the user typed → `User`; text the agent wrote → `Agent` (Codex
  commentary and Claude's narration between steps included, thinking never);
- a tool call → `Action` with a [step](#steps), not `done` until its result is
  read, `failed` on an error result or a non-zero exit code;
- an interruption → `Stopped`; an error the agent wrote (Claude's API error
  messages, omp `stopReason: error`, Codex `error` and `task_complete.error`,
  opencode `data.error`) →
  `Problem`, in its own words;
- Claude Code's own injections (`<system-reminder>`, `<local-command-…>`,
  `isMeta`, sidechains) are left out; a slash command shows as `/name args`. In a
  subagent's own conversation the sidechain is what is shown, and what the agent
  told it later (`origin.kind: coordinator`) stands there as the user's words.
- Grok Build: the user's words are what is inside `<user_query>`; its
  context and reminders are left out. A step is `failed` when its result
  is an error, a failure (non-zero exit) or rejected. A cancelled turn ends
  in `Stopped` and a failed one in its error, where the next prompt starts.
  Messages carry their turn's start time.
- Antigravity: what its other commands (`/model`, `/effort`) said is not in its
  database, so neither is it here.

### While an answer is written

Transcripts get an answer when it is complete. Until then the hub shows it as
the last message, an `Agent` message that is not `done`, at most ten times a
second. It has the number the next message will have, so what the transcript
says next takes its place: the answer itself, or `Stopped`. When a turn ends and
nothing came, it is taken away. A prompt sent meanwhile moves above it.

| Agent | Where the text comes from |
| --- | --- |
| Claude Code, started by the hub | its `MessageDisplay` hook, given for that start only, which runs `mph hook claude` beside it. Whole lines, in its own Markdown |
| omp, started by the hub | an extension given for that start only (`-e`), which passes on its `message_update` events through one `mph hook omp`, except those of subagents. Every word, in its own Markdown. The prompt comes this way too: omp writes nothing of a conversation's first turn down before it has an answer |
| pi, started by the hub | the same extension with `mph hook pi`, which also tells which conversation pi shows |
| Antigravity | its database, which has the answer as it grows, also when you started it by hand. In steps of about 0.3 s, in its own Markdown |
| Codex, opencode, Grok Build, and any other agent you started by hand | its screen |

From the screen the hub takes the last text written since your last prompt: not
tool calls, their output or thoughts. It puts lines together that were wrapped,
Japanese ones too, takes off the agent's marks and margins, and gives bold,
italics, inline code, headings, lists and quotes their Markdown back. Tables and
code come between fences. What scrolls away is remembered; what scrolled away
before anyone followed the conversation is missing until the answer is
complete. A harness that should tell it itself and does not, for a second, is
read from its screen as well.

The transcript's message differs from the text of the screen in little: the
language of a code block, a table's columns, a link's address in brackets.

A question the agent asks is the `Action` that is not `done` while the
session's status is `blocked`. Its choices are only on the screen; the hub
reads them from there ([terminals.md](terminals.md#what-the-hub-makes-out)).

### The step it asks about

On a low screen a long command is not whole. Recorded at 80 by 24, with a command of
200 lines and one of 2000 characters in a line:

| Agent | What its screen shows | All of it |
| --- | --- | --- |
| Claude Code 2.1.358 | the last rows, and `↑ 189 more lines` below the answers | with more rows |
| Codex 0.178 | the first rows, and `[… 206 lines] ⌃a view all`. Of a change only the file | with more rows; not of a change |
| omp 19.8 | the first row, `Command: rm -rf one …` | ctrl+o: eight rows, more only a page at a time |
| opencode 1.19 | seven rows, and not that there are more | ctrl+f and more rows |
| Grok Build 2.0.25 | three rows and `…` | ctrl+f and more rows |
| Antigravity 1.6.4 | four rows and `⋯ (196 lines hidden)`, or `...` at the end of a long line | ctrl+g and more rows; escape leads back |
| pi 1.11 | what its extension says, from the start, down to the last row: neither the answers nor the keys | with more rows |

So the hub takes the command, or the change as a patch, from the step in the
transcript (`crates/mphantd/src/transcript/pending.rs`), but only if it is
certainly the one that is asked about, as the wrong command on a card is worse
than a short one:

- It goes on: it has no result, since the user's last words, in the conversation of
  the session or of a subagent at work.
- It is of the same kind, and everything the screen shows stands in it, in this order,
  from its start or up to its end where that shows. Between two rows any white space
  counts, or none; in a row, only what is there. Of a change the file and the lines
  have to fit.
- No other step that goes on fits as well, unless it says the same. omp
  (`tool_approval_requested`, `tool_approval_resolved`) and Antigravity write down
  which one they ask about, and then only that counts.
- It was not asked about before. A question that comes up right after an answer and
  looks the same may be about a step that is not written down yet.
- A part of a command counts only once the question has stood for 0.3 s, as a step may
  be written down a little later than it is asked about.

A step that is not there is looked for again for a second. After that the agent itself
is made to show all of it, if a device with control asks
(`crates/mphantd/src/terminals/unfold.rs`). The hub gives its terminal 200 by 500 cells,
presses the key of the table if it takes one, reads the question and puts everything
back; the mark stays where it was. Devices that show the terminal are sent nothing
meanwhile, and it drawn anew at the end. A key that is typed, or another size, ends it at
once, and the key goes to the question as it was. Recorded with 200 lines, this took
0.2 to 0.4 s in Claude Code, Codex and pi, about 1 s in Grok Build and Antigravity, and
1.5 s in opencode. It is done once for a question, or twice if the first time brought
nothing.

What is left is `cut`: more than eight rows in omp, a change in Codex, and more than
some 480 rows, each only if the transcript does not tell. A device without control has
what the transcript tells.

Devices ask again and again while an agent waits. The first question of a session reads
at most the last 8 MiB of its transcript, as following it does. After that only what was
added is read: when nothing was, that is a file opened and its size looked at, or
SQLite's count of changes, and then the line or the row of each step that goes on. So
that no transcript is read twice, what was read of it stays in memory (1000 messages
at most) as long as the session has this conversation.

### Steps

A `Step` says in a line what an agent did:

| | |
| --- | --- |
| `kind` | `Run`, `Read`, `Edit`, `Search`, `Web`, `Agent`, `Plan`, `Ask`, `Compact`, or `Tool` for the rest. The agents name their tools differently; one reading serves them all. |
| `title` | the agent's own words: what it says the call is for, where its harness asks it to (`Run the tests`), else the tool's name: `Bash`, `apply_patch` |
| `target` | the command, the path relative to the working folder, the query; for Codex's `exec` the command inside the script |
| `added`, `removed` | lines, for an edit that succeeded, when the transcript tells |
| `took_ms` | how long it took: as the agent noted it, else from the call to its result, the wait for your answer included |
| `subagents` | those it started, by their ids: once its result is there, in opencode at once |

`Command::StepDetail` reads the rest when somebody opens a step: what went in
(the command, the arguments a line each, for an edit a patch) and what came
out, without escape sequences. The hub remembers only where the step stands in
the transcript and reads it again. Each is at most 64 KiB: of the input the
start, of the output the end, and `cut` says that output is missing. A patch
counts its lines from the piece replaced when the transcript does not say
where that stood.

## The protocol

- `Session.chat`: the hub can follow this session's transcript.
- `Command::SessionChat { session, limit }` answers with
  `ServerMessage::SessionHistory`, at most `limit` (≤ 1000) of the latest
  messages, fewer if they would not fit one message, and the connection
  follows the session from then on: `ServerMessage::SessionChat` (a known
  `seq` replaces the old message), and `ServerMessage::SessionCleared` when
  another conversation began, the transcript was cut, or messages were taken
  out, by a rewind or because an answer was begun and never written down:
  forget the messages; the ones still there follow. Message
  numbers are the hub's own and start over with each `SessionChat`.
- `Command::StepDetail { session, seq }` is answered only while some device
  follows the conversation, because the number belongs to that reading.
- `Session.subagents` counts those at work, and `Command::Subagents { session }`
  lists all of the conversation, the latest first, at most 200: each with its
  title, kind, status, times, the subagent that started it, and the step it is at
  or did last. The conversation of one is followed as `<session>/<id>` in the
  three commands about a conversation, and counts as one that the connection
  follows. The hub looks the id up among those it found itself.
- `Command::LeaveSessionChat` stops following. Following ends with the
  connection, so a client asks again after reconnecting.

All are reads: read-only devices may follow, and open steps.

## In the apps

An agent whose conversation the hub can read opens as one; `<leader>ac`
changes to its terminal and back, and `view = "terminal"` in the
configuration file opens agents that way ([keys.md](keys.md)).

Below the messages every app has **a text field of its own**, the same for all
agents. The agent goes on in its real terminal meanwhile, and what the app
shows of it comes from there, as the hub reads it
([terminals.md](terminals.md#what-the-hub-makes-out)):

| On show | From |
| --- | --- |
| The agent's model, mode and context, under the text | `TerminalState.agent.about` |
| What it did: what is done folded into a line of words, or on a phone the number of steps when the words need more than one line; what runs now below it; open a line for each step, with input and output on demand | `ChatMessage.step`, `Command::StepDetail` |
| What it does, while it works | `TerminalState.agent.activity` |
| What it is writing | the last `ChatMessage`, not `done` |
| Its commands, after `/` | `Command::AgentCommands`, read from its own menu |
| Its question, with its answers and what it says of each | `Command::Question`; an answer is `Command::Answer` |
| A picker, settings, a question the hub cannot read | the terminal itself: over the conversation on the desktop, a sheet on the phone |

What you send is a `Command::Prompt`, which takes the place of whatever stood
in the agent's own field; `Command::Stop` ends its turn. The Mac app shows the
message at once, before the agent has written it down. A draft already in the
agent's field when the desktop opens the conversation is taken over. So the
apps keep no list of any agent's commands or models, and what they do not know
is shown as the agent draws it. An agent that does not work and shows no place
to write for a second is said to show a screen of its own, which `Tab` opens;
`<leader>ap` opens it at any time. It never opens by itself, except right after
a command the user sent: keys meant for the app would go to the agent.

On the desktop nobody sees the terminal behind a conversation, so its size has
nothing to do with the window. It is made larger where the hub could not read the
agent in it (at 20 columns the hub does not find the picker of Claude Code's
`/model`), and has the size of the panel only while that is open.

On Android nobody sees the terminal behind a conversation. It is made larger where
the hub could not read the agent in it, and has the phone's size only while a sheet
shows it for something the user asked for or touched.

On Android an address of the machine's loopback in a text, or an HTML file of the session's
folder, opens as a page in a web view, whose way to the machine is a proxy with a
password on this phone ([design.md](design.md#pages)). There is one page at a time, with one
web view. It outlives a phone that is turned or unfolded. Out of sight it waits
for ten minutes as it was left, with the way still open, then both end, and it loads again at the same
address when it is seen again. When it is closed they end at once. Each machine
has a store of its own for cookies, storage and service workers, which goes when the
machine is removed; a web view too old for that keeps them for one machine at a time,
and no service workers. A page of files loads again when the session's changes are told
anew and when the agent ends its turn.

On an iPhone and an iPad it is the same, but for the way: the core listens on the page's own
port there. A page that is left for something else, or to write about it, waits for ten
minutes with its port open, and one that is closed ends at once. When iOS puts the app to
sleep, the connections of the page end. Back in front, the port is opened again as soon as
the machine is there, and the page goes on as it was; one that iOS ended meanwhile, or that
was left for longer, loads again where the user was in it. Cookies, storage and service
workers are kept for each machine apart, and only until the app ends.

**Execution** is the same conversation with the steps alone, under the message
each turn began with: `<leader>ax` on the desktop, the newest last; on the
phone in the session's menu, the newest first, with a filter by kind. It goes
back as far as the 1000 messages the hub keeps.

**A page** is what a program of the session's machine serves on its loopback, or an
HTML file of the session. An address of the machine is a link wherever the apps show
one: in a message, in code, in a step's output, in a terminal. Under the conversation
stands what programs of the session serve now (`Command::Pages`). The page opens beside
the conversation, or in its place where there is little room, in a web view of the
system (WebKit, on Linux WebKitGTK) that the client core leads to the machine
([design.md](design.md#pages)), so that it finds itself at the
address it has there. The desktop apps decide the same way about it
(`mphant-desk`): the web view lives as long as its window has the page, also behind
another tab; a file loads anew when the session changed something; where nothing
answers the app looks again until something does, and offers to ask the agent to start
it. Links to other addresses of the machine stay in the window, those to the web open
in the browser. *Tell the agent about it* puts the address, what is selected and a
picture of the page into the message, and nothing is sent before you send it. A page
gets no permission and no way into the app, and each machine has cookies of its own, which
on Linux go when the app ends.

Markdown is drawn by the apps; formulas and SVG by `mphant-render`, the same
in all of them: `$…$`, `$$…$$`, `\(…\)`, `\[…\]` and `math` blocks, never
inside code, and SVG without scripts or anything from outside. What cannot be
set shows as its source. Pictures a message names are fetched from the hub
(`Command::Download`). One from the network is loaded only when asked for; on
Linux it is a link, which opens in the browser.

## Privacy and bounds

Transcripts stay on the hub's machine; devices get only the derived
messages, never paths of transcripts or raw entries. Of conversations no
session has open, a device with control gets the title, the folder, the time
and the id. Of those pi kept it compares the last 64 KiB with the screen when a pi
goes on with one. Else the hub reads only the transcript of a session it keeps, only
inside the harness's own
directory (resolved, so `..` and symlinks out are refused), ids only of
letters, digits, `-` and `_`, files and the database read-only. Of the subagents of
a session it reads where they are and how they end, at most once a second and only
while the agent shows something or one of them is at work: of each transcript the
start and the last 64 KiB once, then what was added. Of one that is followed it
reads at most the last 8 MiB of a file when following starts (Claude Code's
bookkeeping makes a 1 MiB tail a handful of turns), at most 4 MiB per poll,
skips lines over 8 MiB, keeps 1000 messages per session, cuts a message at
32 K characters and a title at 160, and follows only sessions a connection
asked for, stopping when none does. The same goes for a session whose agent asks
something, and its subagents at work, when a device wants to know what.

## Failure modes

- No transcript yet (opencode, Codex and Antigravity before their first prompt), or an
  agent the hub has no reader for: `chat` false, terminal only.
- Another conversation in the terminal: `SessionCleared`, then the new
  transcript.
- Transcript cut short, or another file put in its place: `SessionCleared`,
  read again from the start.
- A rewind (Claude Code, Codex, Grok Build, Antigravity) or a branch switch (omp, pi):
  `SessionCleared`, then the latest 200 messages that are still the
  conversation, with their old numbers (Codex: the new chain of rollouts,
  read from the start).
- A line that is not JSON, or one the hub does not know, is skipped; a line
  still being written waits for its end.
- File not there yet (Claude before its first prompt): empty history; the
  hub looks again every 2 s, or 2.5 s when nothing happens.
- Unknown entries are skipped; an unreadable file is reported once in the
  hub's log and tried again.
- Codex's older rollout layout (`event_msg` `user_message` /
  `agent_message` instead of items) was not seen and is not read: such
  sessions show tool steps only.
- Grok Build: messages its root drops other than by a rewind (as above)
  stay in the chat until it is followed again. Its older `updates.jsonl`
  sessions are not read.
- omp and pi: their entries form a tree too (`id`, `parentId`); the chat is the path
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
  before it is the conversation again. Read from omp's published format,
  synthetic fixtures and a recorded branch switch of pi's; one of omp's was not
  recorded live.
