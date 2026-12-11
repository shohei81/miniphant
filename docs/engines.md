# Engines (#16)

An engine is what answers for a bot. A new harness or model should be one
entry in a table or one `bot.toml`, never a change in the apps. This is the
contract as the code stands, the capability declaration that replaces
guessing by kind or name, and the plan for a conformance suite.

## Two kinds

Engines are listed in `crates/mphantd/src/bots.rs`: `HARNESSES` (name,
title, ACP command) and `PROVIDERS` (name, title, OpenAI-compatible base
address, whether a key is needed). A `bot.toml` may name one of them or
give its own `command` (a harness) or `base_url` + `key` (a provider). Both
resolve to `bots::Engine`.

- **Harness** (`acp.rs`): a program speaking the Agent Client Protocol on
  its standard streams, started in the bot's directory.
- **Provider** (`provider.rs`): a model behind OpenAI's chat completions;
  the hub runs the tool loop itself.

`chat.rs` `Hub::turn` (around line 855) is the one place that dispatches on
the kind; everything else asks for capabilities.

## What an engine is given

- **Harness**: `initialize` with protocol version 1 and *no* client
  capabilities — no file system, no terminal (`acp.rs` ~line 101: the
  hub's files are not the bot's). Then `session/resume`, else
  `session/load`, with the id kept in `<bot>/session`, else `session/new`
  (`acp.rs` ~line 220), with `cwd` = the bot's working directory and no MCP
  servers. The first prompt of a fresh session carries the bot's
  instructions (`BOT.md`, memory, user notes, how to call `mph`) and, after
  a change of engine or a fresh session, the conversation so far
  (`handover::compose`). Later prompts carry only the user's message.
  Environment: `MPHANT_HOME` and `MPHANT_BOT`, so the harness reaches the
  hub through `mph` as device `bot:<name>`.
- **Provider**: the instructions as a system message, at most
  `MAX_CONTEXT` (60) earlier messages, and the tools from
  `Hub::tools_for_models` (`provider.rs` ~line 416): the hub's own tools
  and each connected app's tools. No shell, no files.

## What an engine may emit

Everything becomes `ChatMessage`s through `chat::Reply`:

- text → one `Bot` message, streamed (`Reply::text`), closed by
  `close_text`;
- a tool call / ACP `tool_call` + `tool_call_update` → one `Action`
  message, `done` on `completed`, `failed` on `failed`
  (`Reply::action`);
- an ACP `session/request_permission` (`chat.rs` ~line 1045) or a provider
  tool that needs approval → an `Approval` the user decides; the answer
  picks the agent's allow-once/reject option (`acp::option`). A harness
  asks only what its own permission mode makes it ask, and the hub does
  not choose that mode yet (#27): checked on real engines, Codex's adapter
  starts in "Auto review" and its own reviewer decides, Claude Code follows
  the user's `permissions.defaultMode` (and keeps a resumed session's
  mode), opencode asks for what its rules say, omp never asks;
- an error → one `Problem` message with a `ProblemKind`, classified in
  `problem.rs`, with the raw error kept in `problems.jsonl`.

## What the hub guarantees

- One turn at a time per bot, in order; messages from any device queue.
- A turn that is stopped or dropped leaves no half-written message
  (`impl Drop for Reply`), and a provider's context as it was before.
- Bounds: a provider turn ends after `MAX_STEPS` (24) tool rounds or
  `SILENCE` (180 s) without output; at most `MAX_PARALLEL_CALLS` (32) tool
  calls per round; a harness must start within 180 s and open a session
  within 60 s.
- The conversation (`chat.jsonl`) belongs to the hub, not the engine;
  changing engine or model keeps it (`engine.json` notices the change and
  the next engine is handed the transcript).
- A harness runs in its own process group and is killed with it
  (`family.rs`).

## Capabilities

`mphant_protocol::Capabilities`, sent with each `EngineChoice` in
`ServerMessage::Engines` and exposed in the FFI as
`EngineChoice.capabilities`:

| Field | Harness | Provider | Meaning |
| --- | --- | --- | --- |
| `shell` | yes | no | runs commands on the hub's machine |
| `files` | yes | no | reads and writes its working directory, takes settings from it |
| `own_tools` | yes | no | brings tools beyond the hub's |
| `resumes` | yes | no | keeps its own session, which the hub resumes |
| `images` | no | no | takes images in a message (not sent by the hub yet) |
| `computer_use` | no | no | uses a screen, pointer and keyboard |

They are derived from the kind in `bots::capabilities`, because today every
harness is run the same way and every provider the same way. Fields are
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
| `voice.rs` ~261 | what a call tells the voice model the bot can do at its desk, by kind | `capabilities().shell` |
| `archive.rs` 534 | ask before importing files into a harness's directory, by kind (`Foreign::harness`) | `capabilities().files`; `Foreign::harness` removed |
| `chat.rs` 883/920 | start an ACP agent or load a model | stays: this is the transport, not a capability |
| `chat.rs` 88 | `engine.json` records a model only for a provider | stays: a harness keeps its model in its own settings |
| `bots.rs` 572 | readiness: harness installed / provider key stored | stays; sent as `ready` |
| `mphant-ffi` `EngineChoice.provider` | the apps ask for a model name for a provider | stays: a provider needs a model |
| `voice.rs` 124 | `openai` / `xai` known by name for voice | voice providers, a separate table; not an engine |

No engine is special-cased by its name in the hub. The apps should show
capabilities instead of describing engines by kind.

## Conformance suite (plan)

`crates/mphantd/tests/hub.rs` already runs a real hub against a scripted
ACP harness (`create_fake_bot`, the agent log) and a scripted provider.
The suite turns those into one table of cases run against every engine
kind:

1. answers in text, streamed, ends `done`;
2. a tool step shows as one `Action`, failed steps marked `failed`;
3. a permission request waits for the user and the answer reaches the
   engine; a refusal does too;
4. stop mid-turn leaves no half message and the next turn works;
5. errors classify into the right `ProblemKind` (sign-in, key, network,
   cut short);
6. a second turn resumes (harness `session/load`/`resume` called with the
   saved id; provider sent the prior context);
7. changing engine hands over the transcript;
8. the declared capabilities hold: an engine without `shell` is offered no
   shell, a harness is offered no client file system or terminal.

Each case is written once against a small trait the two scripts implement,
so a new engine kind adds one script, and a real harness can be run through
the same cases by hand (`MPH_CONFORMANCE=opencode`) on a machine where it
is signed in.
