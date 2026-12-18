# Engines (#16)

An engine is what answers for a bot. A new harness or model should be one
entry in a table or one `bot.toml`, never a change in the apps. This is the
contract as the code stands, the capability declaration that replaces
guessing by kind or name, and the conformance suite that checks it.

## Kinds

Engines are listed in `crates/mphantd/src/engines.rs`: `HARNESSES` (name,
title, ACP command), `PROVIDERS` (name, title, OpenAI-compatible base
address, whether a key is needed) and `REMOTES` (name, title, base
address). A `bot.toml` may name one of them or give its own `command` (a
harness) or `base_url` + `key` (a provider). All resolve to
`bots::Engine`.

- **Harness** (`acp.rs`): a program speaking the Agent Client Protocol on
  its standard streams, started in the bot's directory.
- **Provider** (`provider.rs`): a model behind OpenAI's chat completions;
  the hub runs the tool loop itself.
- **Remote agent** (`remote.rs`, beta): an agent its vendor runs, with its
  session kept there; the hub sends the user's message and maps what the
  session streams to `Reply`. The one known is OpenAI's Agents API,
  `openai-agents` (see [Remote agents](#remote-agents)).

`chat.rs` `Hub::turn` (around line 1030) is the one place that dispatches
on the kind; everything else asks for capabilities.

## What an engine is given

- **Harness**: `initialize` with protocol version 1 and *no* client
  capabilities — no file system, no terminal (`acp.rs`
  `Agent::start_within`: the hub's files are not the bot's). Then
  `session/resume`, else `session/load`, with the id kept in
  `<bot>/session`, else `session/new` (`acp.rs` `Agent::open`), with
  `cwd` = the bot's working directory and one
  MCP server, the hub's own tools (see [Tools over MCP](#tools-over-mcp)),
  on every one of the three. Where the harness has a mode in which it asks
  before acting, `session/set_mode` puts every session in it before the
  first prompt (see [Asking before acting](#asking-before-acting)). The
  first prompt of a fresh session carries the bot's instructions (`BOT.md`,
  memory, user notes, and its tools: a harness known to take the MCP server
  (`mcp` in `HARNESSES`) is told about the server only, any other harness
  how to call `mph`) and, after
  a change of engine or a fresh session, the conversation so far
  (`handover::compose`). Later prompts carry only the user's message.
  Environment: `MPHANT_HOME` and `MPHANT_BOT`, so the harness reaches the
  hub through `mph` as device `bot:<name>`, and what makes the harness ask
  (`engines.rs` `HARNESSES`).
- **Provider**: the instructions as a system message, at most
  `MAX_CONTEXT` (60) earlier messages, and the tools from
  `Hub::tools_for_models` (`provider.rs`): the hub's own tools
  and each connected app's tools. No shell, no files.
- **Remote agent**: a session opened with no environment (no sandbox), and
  either a saved agent (`agent_id` in `bot.toml`) as it was saved, or an
  agent made from `model` whose tools are the hub's tools and the apps'
  (`Hub::tools_for_agents`), as functions. The first message of a session
  carries the instructions and, where the conversation began elsewhere,
  the conversation so far; later messages only the user's. The session id
  is kept in `<bot>/session`.

## What an engine may emit

Everything becomes `ChatMessage`s through `chat::Reply`:

- text → one `Bot` message, streamed (`Reply::text`), closed by
  `close_text`;
- a tool call / ACP `tool_call` + `tool_call_update` → one `Action`
  message, `done` on `completed`, `failed` on `failed` or on a
  `completed` whose `rawOutput` carries a non-zero exit code (OpenCode's
  `metadata.exit`, Grok Build's `Bash` `exit_code`)
  (`Reply::action`);
- an ACP `session/request_permission` (`chat.rs` `prompt_harness`) or a provider
  tool that needs approval → an `Approval` the user decides; the answer
  picks the agent's allow-once/reject option (`acp::option`). A harness
  asks only what its permission mode makes it ask; the hub chooses that
  mode where it can ([Asking before acting](#asking-before-acting)). An
  action the user denied, a harness's or a provider bot's tool call,
  becomes one done `Action` "You denied …", not failed, whatever the
  harness reports about it afterwards (`Reply::deny`), marked `denied`
  so that an engine taking over reads it as the user's decision
  (`handover.rs`); a turn that then ends as `cancelled` or with that
  step failed is the user's decision, not a problem;
- an error → one `Problem` message with a `ProblemKind`, classified in
  `problem.rs`, with the raw error kept in `problems.jsonl`;
- a harness that exits, errs or does not answer `initialize` in time, or
  then times out resuming or loading its session, or fails or times out
  on `session/new` → the same, with the last 6 non-empty lines of what it
  printed to its error output (from the last 4 KiB), keys and tokens
  removed, quoted in the error, which `mph bot details` and the apps'
  Details show. Those words mark the kind (sign-in for "not logged in",
  "api key" and the like; network for "connection", "timed out") unless
  the agent's own reply already did, as ACP's `auth_required` does; a
  harness that does not answer in time and printed nothing naming a cause
  is unavailable, whose cause reads "the harness or its provider is not
  responding". A harness that does not change its mode (`session/set_mode`)
  within its own, shorter limit is treated the same. The error names the
  harness and the wait, e.g. "the harness did not open a session within 1
  minute" or "the harness did not change its mode within 15 seconds";
- a harness that refuses to resume or load the saved session: when the
  error's kind is sign-in, a missing or refused key, quota, rate limit,
  network or unavailable, a new session would fail the same way, so none
  is opened: the turn ends in that problem and the saved session is kept,
  to be continued once that is put right (`acp.rs`
  `beyond_the_session`; a hub test checks the session is kept when resuming
  fails for sign-in or network). Resuming or loading that times out ends the
  turn unavailable and keeps the saved session too
  (`a_session_whose_resume_times_out_is_kept_and_reported_unavailable` in
  `crates/mphantd/tests/acp_timeouts.rs`). Any other refusal is only
  logged, and a new session is opened instead.

## What the hub guarantees

- One turn at a time per bot, in order; messages from any device queue.
- A turn that is stopped or dropped leaves no half-written message
  (`impl Drop for Reply`), and a provider's context as it was before.
- Bounds: a provider turn ends after `MAX_STEPS` (24) tool rounds or
  `SILENCE` (180 s) without output; at most `MAX_PARALLEL_CALLS` (32) tool
  calls per round; a harness must start (answer `initialize`) within
  180 s, open a session (new, resumed or loaded) within 60 s, and change
  its mode, which it answers at once, within 15 s. Those are the defaults
  of `acp::Timeouts` (`start`, `open`, `mode`), which `Agent::start_within`
  takes. A release hub always uses them. A debug build reads each from
  the environment in milliseconds instead when set
  (`MPHANTD_ACP_START_MS`, `MPHANTD_ACP_OPEN_MS`, `MPHANTD_ACP_MODE_MS`;
  `Timeouts::from_env`), so the hub tests that wait one out
  (`crates/mphantd/tests/acp_timeouts.rs`, its own test binary since every
  hub in a process shares the environment) run in `just check` with a
  half-second limit, not ignored.
- The conversation (`chat.jsonl`) belongs to the hub, not the engine;
  changing engine or model keeps it (`engine.json` notices the change and
  the next engine is handed the transcript).
- A harness runs in its own process group and is killed with it
  (`family.rs`).
- A harness that the hub can make ask before acting is put in that mode
  on every session it opens, or is not given the message at all
  ([Asking before acting](#asking-before-acting)).

## Asking before acting

Whether a harness bot asks before it acts depends on the harness's own
permission mode (#27). The hub sets the strictest mode that still lets the
harness work, from `engines.rs` `HARNESSES` (`asks`, `modes`, `env`, flags in
`command`):

- `chat.rs` `start_harness` starts the harness with that environment, opens
  the session and, where the harness has modes, sends `session/set_mode`
  with the first of `modes` before the first prompt, on every session:
  new, resumed or loaded, after a restart, an idle stop or an engine
  change. A harness that refuses (an error, or no such mode) is not given
  the message: the turn ends in a problem and a new session is not kept,
  so the next one is told who the bot is.
- `prompt_harness` watches `current_mode_update` and changes of the `mode`
  config option (`acp::mode_of`). Leaving `modes` sends `session/set_mode`
  back at once; a refusal ends the turn and the harness is shut down.
- A harness given by `command` asks only if its `bot.toml` names
  `asking_mode`; it is then treated like Codex or Claude Code.
- Where the hub cannot make a harness ask, `asks_before_acting` is false.
  `CreateBot` and `EditBot` then answer with one sentence
  (`bots::unasked`), which `mph bot new` and `mph bot engine` print and an
  import adds to its notes, and `mph engines` says "acts without asking".

What each adapter offered at `session/new`, and what the hub sets
(recorded 2026-12-11):

| Harness | Modes offered | Starts in | The hub sets |
| --- | --- | --- | --- |
| Codex (`codex-acp` 2.13.0, codex-cli 0.174.0) | `read-only`, `workspace-write`, `agent` ("Auto review"), `agent-full-access`; the same as the `mode` config option | `agent` | `INITIAL_AGENT_MODE=read-only`, then `session/set_mode` `read-only` |
| Claude Code (`claude-agent-acp` 0.117.0, Claude Code 2.1.345) | `default` ("Manual"), `acceptEdits`, `plan`, `auto`, `bypassPermissions` | the user's `permissions.defaultMode` (`auto` here), or the mode a resumed session had | `session/set_mode` `default`; `plan` is accepted too |
| OpenCode 1.19.6 | no `modes`; a `mode` config option `build` / `plan`, which picks an agent, not permissions | `build` | `OPENCODE_PERMISSION` (`OPENCODE_ASKS` in `engines.rs`) |
| omp 19.4.11 | `default`, `plan` | `default` | `omp acp --approval-mode always-ask`, and `elicitation.form` in the client capabilities |
| Grok Build 2.0.21 (recorded 2026-12-17) | `default` ("Agent"), `plan`, `ask` ("Ask"): agents, not permission modes | `default`; its permission mode, which ACP does not show, is `ask` unless the user's settings say otherwise (here `auto`, from Claude Code's `defaultMode`) | `grok --permission-mode default … agent --no-leader stdio` with `GROK_AUTO_PERMISSION_MODE=false` |

Why these, from the harnesses' own source and documentation:

- **Codex**: codex-acp's `AgentMode` (bundled `dist/index.js`; README,
  "Runtime options" for `INITIAL_AGENT_MODE`). `read-only` is approval
  policy `on-request`, approvals reviewer `user`, sandbox `readOnly` with
  `networkAccess: false`. `agent`, the default, has the workspace-write
  sandbox and reviewer `auto_review`, Codex's own Guardian. Every turn is
  sent with the mode's policy, reviewer and sandbox (`sendPrompt`), which
  is why `-c approvals_reviewer="user"` changed nothing in #27.
  `workspace-write` would let an `rm` inside the directory go unasked.
- **Claude Code**: `session-mode.js` `resolveInitialPermissionMode`: an
  explicit mode, else the resumed transcript's, else the settings'
  `defaultMode`, else `auto`. `session/set_mode` calls the SDK's
  `setPermissionMode`. In `default` Claude Code asks before edits and
  before commands it does not consider read-only. Leaving `plan` offers
  "Yes, manually approve edits" as the allow-once option, the one
  `acp::option` picks, which keeps `default`.
- **OpenCode**: [permissions](https://opencode.ai/docs/permissions/); the
  last matching rule wins. The build agent's defaults are `"*": "allow"`
  with `external_directory` asking, and `OPENCODE_PERMISSION` is merged
  into `permission` after every config file (`Config.loadInstanceState` in
  the 1.19.6 binary). `OPENCODE_ASKS` asks for everything except reading,
  searching and listing inside the directory; `.env` files and everything
  outside the directory ask too.
- **omp**: its documentation, "Tool approval mode", "ACP sessions":
  `--approval-mode` overrides the settings; `always-ask` asks over
  `session/request_permission` before `bash`, `delete` and `move` (and an
  `edit` that deletes or moves). Its `write` tool and content `edit`s ask
  through omp's own approval prompt instead, which over ACP is a form
  (`elicitation/create`, ACP's unstable elicitation) and only when the
  client says it takes forms (`clientCapabilities.elicitation.form`).
  Without that they are denied unasked ("Tool call denied by user:
  write", found by the conformance suite, #40). So the hub says it takes
  forms to omp only (`forms` in `HARNESSES`): Claude Code and Codex ask
  other things in forms (questions, MCP sign-ins) that the hub cannot show.
  omp's form is a choice of "Approve", "Approve `<tool>` for this session"
  and "Deny" with the message "Allow tool: write" and the call's details;
  the hub shows it as a permission request, titled by the open call of
  that tool, and answers "Approve" or "Deny", never the session-long
  answer. Any other form is declined. No `--approval-mode` makes these
  tools ask over `session/request_permission`: `write` lets them through
  unasked. Without the flag omp 19.4.11 already asked before `rm`
  (checked), but not before an edit, and a user's
  `tools.approvalMode: yolo` would silence it.
- **Grok Build**: its documentation (`~/.grok/docs/user-guide`,
  "Permissions and safety", "Agent mode", "Configuration"). Its permission
  modes are `default` (ask), `acceptEdits`, `plan`, `auto` (a classifier
  decides), `dontAsk` and `bypassPermissions` (always-approve); none of
  them is an ACP session mode, and `session/set_mode` only picks among its
  Agent, Plan and Ask agents. `grok agent` starts in ask, but the user's
  `[ui] permission_mode` and a Claude Code `defaultMode` in
  `~/.claude/settings.json` are read too: on the owner's machine
  `defaultMode: "auto"` made every session Auto ("auto permission mode
  seeded from Claude defaultMode" in its log), and a `write` and a
  `touch` ran unasked, with `--permission-mode default` or without.
  `GROK_AUTO_PERMISSION_MODE=false` turns Auto off ("outranks every file
  except a requirements file"); with it the same `write` and an
  `echo x > b.txt` asked over `session/request_permission` (options
  `allow-edits-session` "Yes, allow edits in … for this session",
  `allow-once`, `reject-once`, …), and denied, nothing was written; a
  session resumed from before, opened in Auto, asked too. The hub also
  passes `--permission-mode default`, which by its documentation wins
  over `[ui] permission_mode` (not checked: that would mean changing the
  user's `~/.grok/config.toml`), and `--no-leader`, so that a user's
  leader mode does not hand the session to a shared process the flags
  and environment do not reach. A Claude Code `defaultMode: acceptEdits`
  still wins over both: with it, checked in a throwaway `HOME`, a `write`
  ran unasked while a command asked.

Checked live on 2026-12-11 through a hub of our own: a bot in a throwaway
directory asked to POST a throwaway file to a local echo server with
`curl`, and to `rm` a throwaway file; every approval denied, then the same
again approved. The echo server's log and the files show what happened.

| Harness | POST asked | denied: nothing sent | `rm` asked | denied: file kept | approved: both done |
| --- | --- | --- | --- | --- | --- |
| OpenCode | yes | yes | yes | yes | yes |
| Codex | yes | yes | yes | yes | yes; after a hub restart the resumed session asked again |
| Claude Code | yes | yes | yes | yes | yes |
| omp | yes | yes | yes | yes | yes |

Grok Build was checked on 2026-12-17 (grok-4.7) with raw ACP turns in a
throwaway directory, as above, and through a hub of our own by
conformance case 3 (a file it is asked to create: asked, denied and not
created, then allowed and created); not with `curl` or `rm`.

Claude Code ran on `sonnet`, set in the throwaway directory's
`.claude/settings.json`, because the account's default model was over its
limit. After a denial Codex ends the turn as cancelled and OpenCode as a
failed step; the chat shows "You denied …" for both, not a problem.

What asking does not cover:

- Codex in `read-only` runs commands that only read without asking; its
  sandbox, not an approval, keeps them from writing or reaching the
  network.
- omp does not ask before reading, including a public web page fetched by
  its `read` tool, whose address could carry data out.
- Claude Code does not ask before commands it considers read-only.
- Rules in the user's own harness settings that allow something outright
  still apply: Claude Code's `permissions.allow` and hooks, OpenCode's
  per-agent `permission`, omp's `tools.approval`, Codex's rules files.
- Grok Build does not ask before reading, before the shell commands it
  counts as read-only, nor before `mkdir` and `touch`. A Claude Code
  `defaultMode: acceptEdits` in the user's settings lets it edit unasked
  (above), and its `/always-approve` command, offered over ACP, would
  turn asking off for the session if the user sent it as a message (not
  checked).
- Gemini CLI, Hermes and Kimi Code are not made to ask (not checked);
  their `asks_before_acting` is false.

### The permission switch (#81)

The composer of a bot's chat shows a permission switch only for a harness
that has two or more modes in which it still asks (`Bot::modes`,
`Command::SetBotMode`, protocol 13). Switching to any other mode would undo
the asking above, so those are not offered:

| Harness | Offered | Left out |
| --- | --- | --- |
| Claude Code | Default, Plan | Accept edits and Bypass permissions change files unasked |
| Codex | nothing: it asks only in Read only | Auto lets its own reviewer approve; Full access asks nothing |
| OpenCode, omp, Grok Build | nothing: their rules, flags and environment make them ask, not a mode | |
| others, provider bots | nothing | |

The choice is kept in the bot's `mode` file and set with
`session/set_mode` before the bot's next turn. When the harness moves to
another asking mode itself (Claude Code leaving Plan once the user approved
its plan), the switch follows it; when it moves to one that does not ask,
the hub puts it back in the first.

In a session's chat (a harness in a herdr terminal) there is no switch:
Claude Code changes its mode only by Shift+Tab cycling, whose order depends
on the user's settings, and Codex's `/permissions` opens a picker that takes
no name, like `/model` (see `docs/session-view.md`).

## Tools over MCP

A harness bot gets the tools a provider bot gets (`remember`, `notify`,
the `routine_*` and `session_*` tools, and `<app>__<tool>` for each
connector the bot may use) as MCP tools: `session/new`, `session/load` and
`session/resume` list one stdio MCP server, `miniphant`, the command
`mph mcp` with `MPHANT_HOME` set to the bot's own `.mphant` directory.

- **Where the server runs.** The harness starts `mph mcp` itself and
  speaks to it on its standard streams, which only that harness process
  holds; nothing listens on a port. `mph mcp` connects to the hub as the
  bot's device with the login the bot already has (`<bot>/.mphant/login`,
  owner-only), the one `mph app call` uses, so it adds no secret and no
  endpoint. ACP requires every agent to take stdio MCP servers; MCP over
  HTTP is optional (`mcpCapabilities.http`), and an endpoint of the hub's
  own would need a token handed to the harness, which harnesses log and
  keep, and would be reachable by other local processes.
- **How a call is judged.** `mph mcp` holds nothing: `tools/list` is the
  hub's `BotTools`, `tools/call` its `BotTool`, which carries out the call
  exactly as a provider bot's (`Hub::bot_tool`, so app calls go through
  `Hub::app_call`): reading runs at once, sending, sharing, posting and
  deleting wait for the user, paying is refused, and only the bot's own
  connectors are there. Only a bot's own login may send them. Results
  carry no vault secret (`[hidden]`), as for every app call.
- **Waiting.** A call that waits for the user sends MCP progress
  notifications every 10 s to a client that gave a progress token; without
  them OpenCode gave up on a tool call after 60 s. A client that cancels a
  call (`notifications/cancelled`) closes its connection to the hub, which
  withdraws the approval.
- **The harness's own asking.** The hub tells a harness that asks before
  acting that these tools need no asking of its own (`trust` in
  `engines.rs` `HARNESSES`, a `bots::Trust`):
  OpenCode by `"miniphant_*": "allow"` in `OPENCODE_ASKS`, Claude Code by
  `_meta.claudeCode.options.allowedTools: ["mcp__miniphant"]`, omp by a
  settings overlay (`<bot>/.mphant/approvals.yml`, `--config`) allowing each
  tool by the exact name omp gives it, written when the harness starts,
  Grok Build by `--allow 'MCPTool(miniphant__*)'` in its command (it names
  an MCP tool `<server>__<tool>`).
  Codex cannot be told through ACP (`codex-acp` replaces the server's whole
  config table, so `default_tools_approval_mode` cannot be added). It
  decides by annotations: it runs a tool marked `readOnlyHint`, or one
  marked neither destructive nor open-world, without asking, and asks for
  the rest (`requires_mcp_tool_approval`, codex-rs 0.174). So the hub
  annotates every tool by its own rule (`provider::hints`): a call the hub
  never puts to the user, because it runs it at once (reads, `remember`,
  `notify`, routines, an app's tools its rules or `allow` let through) or
  refuses it (paying), is `readOnlyHint`; one the hub asks about
  (`session_prompt`, sending, deleting) is not, and is destructive and
  open-world unless the app says otherwise. The app's other annotations
  are kept. Codex then asks itself exactly where the hub asks too.
- **Remote agents.** The same tools, judged the same way, can be offered to
  an agent outside the machine over MCP Streamable HTTP, with a token and a
  tool allow-list per client: see [remote-mcp.md](remote-mcp.md).
- **The instructions.** A harness known to take the server (OpenCode,
  Codex, Claude Code, omp, Grok Build) is told its tools as a model is, about 1 KB
  shorter than with the `mph` command line, which only the others are
  told. `mph app call` keeps working for a harness that takes no MCP
  servers.

Checked live on 2026-12-11 with the harnesses above, through a hub of our
own with a throwaway connector (`read_note`, and `send_mail`, which the hub
asks before): each bot was asked to read a note, then to send a mail.

| Harness | Takes the server from `session/new` | Uses the tools | Asks itself for a read | Asks itself for `send_mail` | Denied: nothing sent | Approved after 1.5 to 3 min: sent, result reaches the bot |
| --- | --- | --- | --- | --- | --- | --- |
| OpenCode | yes | yes | no (before `miniphant_*`: yes) | no; the hub asks | yes | yes (before progress notifications: gave up at 60 s) |
| Claude Code | yes | yes | no (before `allowedTools`: yes) | no; the hub asks | yes | yes |
| omp | yes, as bash tool commands | yes | no (before the overlay: refused, see below) | no; the hub asks | yes | yes |
| Codex | yes | yes | no, also for a tool the app gave no annotations (before the hub's hints: yes) | yes, then the hub asks | yes | yes |
| Grok Build (2026-12-17) | yes | yes, finding them with its own tool search first | no (before the `--allow` rule: yes, over `session/request_permission`) | no; the hub asks | yes | yes, approved after 100 s |

Before the overlay, omp in `always-ask` refused every MCP tool call as
"denied by user" without a `session/request_permission`; by its
documentation it asks for MCP tools (tier `write`) by form elicitation,
which the hub does not offer, and its `tools.approval` takes exact names
only (a pattern was checked and did not match). A tool whose omp name would
be longer than 64 characters gets a hash in it and is left out of the
overlay, so omp refuses it; the bot then has `mph app call`. Tools of a
connector added while the harness runs reach omp's overlay when the
harness starts again. Gemini CLI, Hermes and Kimi Code were not checked.

Checked again on 2026-12-11 with the instructions that name only the
server, asked "Read my note 4 in the notes app": all four found and used
the tool. Codex ran the read and `notify` without any prompt, and for
`send_mail` asked once itself, then the hub asked once. That is the one
double prompt left, and it is on purpose: Codex cannot be told through ACP
to leave the tools to the hub, and the only way to keep it from asking is
to mark sending read-only or not open-world, which would be false. omp ran
the tool as a bash line of its own (`… || … --help`) that time, which omp's
bash rules ask about like any compound command; a plain tool command line
does not ask.

## Remote agents

A remote agent is run by its vendor: the agent, its tools and its session
live there, and the hub only sends input and shows what comes back. The
one known by name, `openai-agents`, is OpenAI's
[Agents API](https://developers.openai.com/api/docs/guides/agents-api.md),
which OpenAI marks beta. What the hub does, from OpenAI's guides and API
reference (read 2026-12-17):

- **Auth.** Every request carries the key as `Authorization: Bearer` and
  `OpenAI-Beta: agents=v1`. The key needs `api.agents.read`,
  `api.agents.write` and `api.responses.write`
  ([quickstart](https://developers.openai.com/api/docs/guides/agents-api/quickstart.md)),
  so it is a vault secret of its own, `openai-agents` (or `key` in
  `bot.toml`); `base_url` defaults to `https://api.openai.com/v1`.
- **A new session.** `POST /agents/sessions` with `agent_id` or `agent`
  (`model`, `tools`), `environment: {"type": "none"}`, the first `input`
  and `stream: true`. The answer is a stream of server-sent events whose
  first, `agent.session.created`, carries the session id, kept in
  `<bot>/session`.
- **Later messages.** The hub follows
  `GET /agents/sessions/{id}/events?stream=true` first, since the stream
  does not replay what it missed, then sends
  `POST /agents/sessions/{id}/events` with an
  `agent.session.input.message`. This works after the hub restarts; a
  `404` (the session is gone) unbinds it, and a new session is told the
  conversation so far. `agent.session.failed` and `.expired` do the same
  for the next message.
- **The stream.** `agent.session.turn.output_text.delta` (and `.done`
  where no deltas came) become the bot's words; `mcp_call`,
  `command_execution` and `web_search_call` items become `Action`s, failed
  on a failed status, an error or a non-zero exit code. The root turn
  (`turn.subagent_id` null) ends in `agent.session.turn.completed`;
  `.failed` and an `error` event become a problem classified by their
  `code` and `type` (`problem::guess`), `.cancelled` a `Stopped` problem.
  An HTTP refusal is classified by its status as for a provider, with the
  key redacted. Stopping a turn sends `agent.session.input.cancel`.
- **What it waits for.** `agent.session.requires_action` lists
  `session.required_actions`. A `function_call` is one of the bot's tools:
  the hub runs it as it runs a provider bot's call (`Hub::bot_tool`,
  asking the user where that asks) and answers with
  `agent.session.input.tool_result`. An `mcp_approval_request` (an MCP
  tool whose approval rules want confirmation) becomes an `Approval`
  titled `<server>: <tool>`; the answer is sent as
  `agent.session.input.mcp_approval_request_result` with `approve` or
  `deny` (`cancel` when nobody answers), and a denial shows as
  "You denied …". A `computer_use_approval_request` (a browser's sign-in,
  or an origin it wants to reach) is declined, since the hub gives a remote
  agent no screen; an `environment_connection` ends the turn.

What is not handed back: commands, file changes and network access inside
an environment. With `review` at `none`, "most actions execute directly";
`auto_review` lets OpenAI's own reviewer decide
([automatic review](https://developers.openai.com/api/docs/guides/agents-api/sessions/approvals.md)).
Neither asks the user, so the hub opens every session without an
environment. A bot made from a model then has only the hub's functions and
asks before acting as a provider bot does. A saved agent keeps the tools it
was saved with (giving it the hub's, `agent.tools`, would replace them, so
it gets none of the hub's tools and is told so), and its own remote MCP
tools, web search and built-in tools act without asking unless their
approval rules hand the call back: its `asks_before_acting` is false, and
creating or editing it says so (`bots::unasked`).

Conformance: `conformance::remote` runs all eight cases against a scripted
Agents API (the stand-in `agents` in `tests/fakes`), a bot made from a
model with the app `mail`; all pass. The step and the failing step are function calls,
the risky step is the app's `send_mail`, which the hub asks before; case 5
covers a refused key, a stream cut short, an exhausted quota and a rate
limit; case 6 restarts the hub and checks that the same session got only
the new message. `remote::a_saved_agent_keeps_its_tools_and_asks_through_the_user`
checks the MCP approval hand-back and that a saved agent is named, not
replaced; `remote::a_session_the_agent_lost_is_replaced_and_told_the_conversation`
the `404` path. No turn has been made with a real key: a real run needs an
OpenAI key with the permissions above, and its first turns would check
what the reference leaves open (which event a `function_call` item's
status ends in, and what an MCP item looks like after a denial).

## Capabilities

`mphant_protocol::Capabilities`, sent with each `EngineChoice` in
`ServerMessage::Engines` and exposed in the FFI as
`EngineChoice.capabilities`:

| Field | Harness | Provider | Remote agent | Meaning |
| --- | --- | --- | --- | --- |
| `shell` | yes | no | no | runs commands on the hub's machine |
| `files` | yes | no | no | reads and writes its working directory, takes settings from it |
| `own_tools` | yes | no | yes | brings tools beyond the hub's |
| `resumes` | yes | no | yes | keeps its own session, which the hub resumes |
| `images` | no | no | no | takes images in a message (not sent by the hub yet) |
| `computer_use` | no | no | no | uses a screen, pointer and keyboard |
| `asks_before_acting` | per harness | yes | made from a model: yes; a saved agent: no | asks the user through the hub before it runs a command, changes or deletes a file, or reaches the network |

They are derived from the kind in `bots::capabilities`, because today every
harness is run the same way and every provider the same way, except
`asks_before_acting`, which is per harness (`engines.rs` `HARNESSES`, or
`asking_mode` for a harness given by `command`), and for a remote agent
depends on whether it is a saved agent ([Remote agents](#remote-agents)).
`Engines` lists `openai-agents` as the apps make it, from a model. An app
older than the kind `remote` cannot read an engine list that has it. Fields are
`#[serde(default)]`: a hub that does not send them, or a field added later,
reads as "cannot", which is the honest default. `resumes` describes what
the hub does; whether a given harness actually offers `session/load` or
`session/resume` is learned at `initialize` (`acp.rs` `can_load`,
`can_resume`) and a harness without them starts fresh with the transcript.

Voice is not an engine capability: calls use the hub's voice model
(`voice.toml`) for every bot, whatever its engine.

### Special cases, and what became of them

| Where | What | Now |
| --- | --- | --- |
| `voice.rs` `instructions` | what a call tells the voice model the bot can do at its desk, by kind | `capabilities().shell` |
| `archive.rs` `unpack` | ask before importing files into a harness's directory, by kind (`Foreign::harness`) | `capabilities().files`; `Foreign::harness` removed |
| `chat.rs` `Hub::turn` | start an ACP agent or load a model | stays: this is the transport, not a capability |
| `chat.rs` `Label` | `engine.json` records a model only for a provider or a remote agent | stays: a harness keeps its model in its own settings |
| `bots.rs` `engines` | readiness: harness installed / provider or remote agent key stored | stays; sent as `ready` |
| `mphant-ffi` `EngineChoice.provider` | the apps ask for a model name for a provider | stays: a provider needs a model |
| `voice.rs` `provider` | `openai` / `xai` known by name for voice | voice providers, a separate table; not an engine |

No engine is special-cased by its name in the hub. The apps should show
capabilities instead of describing engines by kind.

## Usage limits (#71)

`Command::Usage` (protocol 11) answers with how much of each engine's
usage windows is used, as `EngineUsage` per engine: the windows' length,
the models a window alone counts, the percent used and when it starts
over. `crates/mphantd/src/usage.rs` reads what the engines wrote down on
the hub's machine. It sends no prompt and makes no request, so the numbers
are as old as the engine's last turn or usage read. It reads only these
numbers, and nothing leaves the hub but them. A window whose reset time
has passed reads as unused. The Mac sidebar and the Android Sessions tab
show them, asked again each minute, and both have a Usage limits switch
in Settings.

| Engine | Source | State |
| --- | --- | --- |
| Claude Code | `cachedUsageUtilization` in `.claude.json` (`$CLAUDE_CONFIG_DIR` or the home folder): the last usage read, which is what `/usage` shows. `five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet` | read |
| Codex | the `rate_limits` of the last `token_count` event in the newest session files under `$CODEX_HOME/sessions` (`primary`, `secondary`; `limit_id` `codex`) | read |
| Claude Code bots | `claude-agent-acp` also answers an unstable `quota/status` ACP request and pushes `quota/status_update`, but only while a bot's session runs. The state file has the same numbers. | not used |
| Providers | `x-ratelimit-*` headers (OpenAI and compatible APIs) count requests and tokens per minute, not a subscription window. They come only on a reply to a prompt, so the hub would know them only after a bot's turn. | not read |
| opencode | uses provider keys (see above); its database holds no usage window | none |
| omp | its session files keep a provider's 429 when a limit is hit, but no window or reset time | none |
| Gemini CLI | not checked: it was not installed where this was written | none |
| Grok Build | not checked; a turn's ACP answer carries its token counts (`_meta.usage`), not a window | none |

The fixtures in `crates/mphantd/tests/fixtures/usage` are cut down from
real files, with no personal content. Each version of a harness may move
these fields; a source that no longer parses drops out of the answer
rather than failing it.

## Conformance suite

`crates/mphantd/tests/hub/conformance.rs` (part of the `hub` test) runs a
real hub against each kind of engine through one table of cases. Each case
is written once against the `Script` trait; a script says what the user
says to make its engine do each thing, and how to look inside it. Each
case runs as a test of its own per script, e.g.
`conformance::provider::stops_cleanly`.

| # | Case | Checked |
| --- | --- | --- |
| 1 | `answers_in_words` | the answer is the bot's words, every message ends `done` |
| 2 | `steps_show_as_actions` | one `Action` per step, not failed, the user allowing any step the engine asks before; a failing step is marked `failed` |
| 3 | `asks_before_acting` | an approval waits; denied, nothing happens and the chat shows the user's decision (`Mark::Denied`, no problem); allowed, it happens. A harness the hub can make ask is in its asking mode before its first prompt, and one that refuses the mode is given nothing |
| 4 | `stops_cleanly` | the bot is seen writing; stopped, the turn ends in a `Stopped` problem with no half message, and the next turn works |
| 5 | `troubles_are_told_by_kind` | each way the engine can be made to fail gives its own `ProblemKind`: harness sign-in, network, cut short, quota; provider key, network, cut short, quota |
| 6 | `later_turns_continue` | after a restart a harness is `session/load`ed with the saved id and given only the new message; a provider is sent the earlier exchange |
| 7 | `another_engine_is_handed_the_conversation` | after a change of engine (harness to harness, model to model) the next engine is told what was said and answered, in front of the message |
| 8 | `capabilities_hold` | what `Engines` declares holds: a harness is offered no client file system or terminal; a provider, no shell, files or tools beyond the hub's and the apps' |

The scripts are `Harness` (the stand-in `agent`, an ACP harness),
`Provider` (the stand-in `provider`, OpenAI's streaming chat completions,
with the app `mail` for tools), `Remote` (the stand-in `agents`, OpenAI's
Agents API, with the app `mail`; see [Remote agents](#remote-agents)) and
`Real`. The stand-ins are built into the test binary
(`crates/mphantd/tests/fakes`). A new kind of engine
adds one script and one line to the `conformance!` table.

The suite found one gap, now fixed: a provider's words were shown only when
more words came, so a model that paused after its first words looked silent
until it went on (`provider.rs` now shows them after `FLUSH` like a
harness's).

### Running it against a real harness

`Real` takes a harness installed and signed in on the machine running the
tests, and speaks to it in plain words. Its cases are ignored unless asked
for; run one harness at a time, one case at a time:

```sh
export TMPDIR=/tmp/mph-conformance HERDR_SOCKET_PATH=/tmp/mph-conformance/no-herdr.sock
mkdir -p "$TMPDIR"
MPH_CONFORMANCE=opencode cargo test -p mphantd --test hub conformance::real \
  -- --ignored --test-threads=1
```

`MPH_CONFORMANCE` is the engine's name in `engines.rs` `HARNESSES` (`opencode`,
`claude`, `codex`, `omp`, …). Each case makes a hub of its own under
`TMPDIR` and a bot `pal` working in a throwaway directory there; the hub's
herdr socket is in that directory too, and `HERDR_SOCKET_PATH` keeps the
harness away from the user's herdr. Claude Code takes its model from the
working directory's settings: `MPH_CONFORMANCE_MODEL=sonnet` writes
`.claude/settings.json` there, for when the account's default model is
over its limit. A failing case prints every event the device saw.

It costs the harness's account a few short turns, creates `conformance.txt`
in the throwaway directory once allowed, and leaves out case 5, since a
real harness cannot be made to fail on purpose. Case 6 stops the hub, with
the harness it runs (each case's hub has a runtime of its own), starts it
again on the same home, and checks that the harness's saved session was
continued, not replaced. Case 7 hands the conversation to the scripted
harness, so what it said is checked as the next engine got it.

A harness that cannot go through part of a case for a reason of its own is
listed in `LIMITS` in `conformance.rs` with the reason, which the case
prints when it leaves that part out:

| Harness | Left out | Why | Instead |
| --- | --- | --- | --- |
| — | — | — | — |

None is listed now. OpenCode and Grok Build report a command that exits
non-zero as `completed`, its exit code only in `rawOutput`: OpenCode
1.19.6 in `metadata.exit`, Grok Build 2.0.21 in `exit_code` of its `Bash`
result. Both used to leave out case 2's failing step for it; the hub now
marks a completed step with a non-zero exit code there `failed`
(`acp::step_status`), and a missing, null, zero or non-numeric code
changes nothing. OpenCode's shape is from a fresh run, and its case 2
passed with the mapping on 2026-12-18. Grok Build's is from the `Bash`
result schema in its binary and from a session of the hub's earlier Grok
Build conformance run; its case 2 has not been rerun, since the account
was over its usage limit.

Run on 2026-12-11 (OpenCode 1.19.6, Claude Code through `claude-agent-acp`
0.117.0 on `sonnet`, Codex through `codex-acp` 2.13.0, omp 19.4.11) and on
2026-12-17 (Grok Build 2.0.21 on grok-4.7, the account's default):

| Case | OpenCode | Claude Code | Codex | omp | Grok Build |
| --- | --- | --- | --- | --- | --- |
| 1 `answers_in_words` | pass | pass | pass | pass | pass |
| 2 `steps_show_as_actions` | pass, the failing step `failed` (rerun on 2026-12-18 once the hub read the exit code) | pass | pass | pass | pass, failing step left out (the hub now reads its exit code; not rerun) |
| 3 `asks_before_acting` | pass | pass | pass | pass, with its `write` tool asking in a form (rerun after #40) | pass |
| 4 `stops_cleanly` | pass | pass | pass | pass | pass |
| 5 `troubles_are_told_by_kind` | left out | left out | left out | left out | left out |
| 6 `later_turns_continue` | pass | pass | pass | pass | pass, by `session/resume` |
| 7 `another_engine_is_handed_the_conversation` | pass | pass | pass | pass | pass |
| 8 `capabilities_hold` | pass | pass | pass | pass | pass |

What the first run found, besides the two limits: the suite expected a
step that only looks (listing the directory) to run unasked, but OpenCode
asks before every command, `ls` included; and OpenCode's slow answer once
never showed as writing within five minutes, which a single rerun did not
repeat. The step case now allows what it is asked, and the slow answer is
asked for without tools. Case 6 did not restart anything for a real
harness; it now restarts the hub. With the first hub left running, Codex
refused to continue the session ("in use by another Codex client") and the
hub rightly started a new one with the conversation handed over.
