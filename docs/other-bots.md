# Other companies' bots (#72)

Can Miniphant manage and talk to the assistants other companies run: xAI's
Grok and Grok Bot, OpenAI's dots, Meta's Muse and Meta AI? This memo records
what each vendor offers, from their own documentation, API references and
terms, as read on 2026-12-12. It proposes where each fits in the
[engine contract](engines.md) and the smallest step that can be built now.
Nothing here was tried against a live account.

## In short

Each vendor has two kinds of product. One is a developer surface: an API,
or a CLI that speaks a protocol. The other is a consumer agent: an app with
its own cloud computer, memory, routines and connectors. Developer surfaces
are meant to be automated and fit the hub as engines. None of the consumer
agents has an API that takes a message and returns the answer, and each
vendor's terms forbid driving its app by script. So Miniphant can wrap the
models and the coding agents, but not Grok Bot, dots, Muse or Meta AI.

| Vendor | Product | Reachable through | Sign-in | Automation allowed | Fits as |
| --- | --- | --- | --- | --- | --- |
| xAI | Grok API | HTTP, OpenAI-compatible, `https://api.x.ai` | API key | yes, it is the API | provider; already `xai` in `PROVIDERS` |
| xAI | Grok Build CLI (`grok`) | ACP: `grok agent stdio` | `grok login`, or `XAI_API_KEY` | yes; headless mode is documented "for scripts, bots" | harness; built (#74) |
| xAI | Grok Bot | its apps, X Chat, `@bot` on X, Slack, Teams; routine webhooks and a bot email address start runs | Grok Build account | no conversation API; webhooks are a documented entry for other services | not an engine; a routine's webhook is the connector `grok-bot` (#72) |
| xAI | Grok companions | Grok iOS app only | Grok account | no | nothing |
| OpenAI | OpenAI API (Chat Completions, Responses) | HTTP | API key | yes | provider; already `openai` |
| OpenAI | Codex | ACP via `codex-acp` | ChatGPT sign-in or API key | yes | harness; already `codex` |
| OpenAI | Agents API (beta) | HTTP sessions run by OpenAI | API key with `api.agents.*` | yes | a remote agent, `openai-agents`; built (#72) |
| OpenAI | Assistants API | none: shut down on 2026-08-26 | — | — | nothing |
| OpenAI | dots | ChatGPT apps, Slack, Teams, CarPlay, iMessage/RCS | ChatGPT account | no: "automatically or programmatically extract data or Output" is forbidden | not an engine |
| Meta | Meta Model API (Muse Spark, Wonder, Ember) | HTTP, OpenAI-compatible, `https://api.meta.ai/v1` | API key (`MODEL_API_KEY`) | yes, but the key must not be shared or proxied | provider `meta` (#73) |
| Meta | Muse Code CLI (`muse`) | its own session protocol (MSP, `muse serve`), `muse exec --json`, and an experimental ACP mode, `muse acp` | `muse login` (Muse Code account); `META_API_KEY` for `serve` and `exec` | yes; headless runs and an SDK are documented | harness `muse acp`, not added until checked (#72) |
| Meta | Muse (personal agent) | Muse app, WhatsApp | Meta account | no: automated access needs Meta's prior permission | not an engine |
| Meta | Meta AI | Meta's apps | Meta account | no, as for Muse | not an engine |

## What a Miniphant bot is, for comparison

A Miniphant bot is a conversation the hub owns (`chat.jsonl`), instructions
(`BOT.md`), memory (`remember`), routines (`routine_*`) and the connectors it
may use (`<app>__<tool>`), answered by an engine: a harness over ACP or a
provider over chat completions ([engines.md](engines.md#kinds)). The hub
asks the user before anything that sends, deletes or pays.

Through a **provider**, all of that maps: the hub keeps the conversation,
memory and routines and runs the tool loop, and the model only answers.
Through a **harness**, the conversation is the hub's and the hub's tools
reach it over MCP; the harness also keeps a session of its own and may bring
its own tools. A **consumer agent** keeps its own conversation, memory,
routines and connectors on the vendor's servers. The hub could read none of
it, and could not ask the user before it acts.

## xAI

The developer documentation is at [docs.grok.com](https://docs.grok.com)
(its [index](https://docs.x.ai/llms.txt)). xAI now publishes as SpaceXSI and
Grok Build is its coding product; the pages below use those names.

**Grok API.** OpenAI-compatible HTTP at `https://api.x.ai`, with
`/v1/chat/completions`, `/v1/responses`, `/v1/messages` and others
([OpenAPI](https://docs.grok.com/openapi.json)), authenticated with an API
key. It is governed by the
[Enterprise Terms of Service](https://x.ai/legal/terms-of-service-enterprise).
Miniphant already lists it as the provider `xai`.

**Grok Build CLI.** The terminal agent `grok`, installed with
`curl -fsSL https://x.ai/cli/unified/install.sh | bash`
([install](https://docs.grok.com/build/overview.md)).

- **Reach.** `grok agent stdio` "runs Grok as an ACP agent over JSON-RPC on
  stdin/stdout"; `grok -p` is headless mode "for scripts, bots, or other
  machine-friendly tasks". In scripts, `--no-auto-update` skips update
  checks ([headless and scripting](https://docs.grok.com/build/cli/headless-scripting.md),
  [CLI reference](https://docs.grok.com/build/cli/reference.md)).
- **Sign-in.** `grok login` (`--device-auth` for headless machines), or
  `XAI_API_KEY`; over ACP the agent offers the methods `xai.api_key` and
  `cached_token`.
- **Asking.** The permission modes are Ask, Auto (a classifier approves what
  it considers safe) and Always-approve. Auto is the default in the terminal
  UI, and the default can be set only in the user's own
  `~/.grok/config.toml`, not in a project's
  ([permissions](https://docs.grok.com/build/features/permissions.md)).
  Allow and deny rules take `--allow` / `--deny` per invocation. Not
  documented: which modes `session/new` offers over ACP, whether
  `session/set_mode` selects Ask, whether `session/new` takes stdio MCP
  servers, and whether `session/load` or `session/resume` is supported.
- **Maps.** As a harness, the same as Codex or Claude Code: chat over ACP;
  memory, routines and connectors through the hub's tools, if it takes the
  MCP server.
- **Cannot.** The hub cannot set Ask through the project directory, so until
  ACP is shown to offer the mode it counts as "acts without asking".

**Grok Bot.** Grok Bot is a separate app from the Grok chat app. It signs in
with a Grok Build account and comes with the Premium, Super and Ultra plans
of the X Subscription ([FAQ](https://docs.grok.com/grok-bot/faq.md)).

- **Reach.** The desktop and phone apps, X Chat, tagging
  [`@bot` on X](https://docs.grok.com/grok-bot/tag-on-x.md), and Slack and
  Microsoft Teams for Team Bots. A routine can start from a webhook ("another
  service sends a request to the routine's URL" with a bearer key) or from
  mail to the bot's own address. A `200` means a run started, and the result
  stays in the bot's chat
  ([routine triggers](https://docs.grok.com/grok-bot/routine-triggers.md)).
  A deep link, `grokbot://app/v1/prompt?id=<bot-id>&text=<message>`, opens
  the bot's chat with the text in the message box, unsent
  ([deep links](https://docs.grok.com/grok-bot/deep-links.md)).
- **No API to converse.** The Grok API's
  [OpenAPI](https://docs.grok.com/openapi.json) has no bot resource. The
  [Admin API's Grok Bot endpoints](https://docs.grok.com/build/agents-window/account/teams/admin-api.md)
  set team policy (enable, capabilities, auto-review, access, network, team
  rules, setup scripts) and send no messages. A "Use Grok Bot" API-key
  permission is named in the
  [OAuth applications page](https://docs.grok.com/build/agents-window/security/oauth-applications.md) without saying
  what it reaches; no endpoint documents it.
- **Connectors.** Grok Bot takes MCP servers over Streamable HTTP, legacy
  SSE, or stdio run on its cloud computer, with OAuth 2.1 or static tokens
  ([MCP support](https://docs.grok.com/grok-bot/mcp.md)).
- **Terms.** The [consumer terms](https://x.ai/legal/terms-of-service) take
  in the [Acceptable Use Policy](https://x.ai/legal/acceptable-use-policy),
  which forbids "accessing the Services through unauthorized automated or
  non-human means, whether through a bot, script, or otherwise". The
  documented webhook and email triggers are authorized entries; scripting
  the app or X Chat is not.
- **Maps.** Nothing as an engine: its memory ("stable preferences, role
  context, and summaries of prior work"), routines and connectors live in
  Grok Bot, on one cloud computer per user.

**Grok companions.** [Grok Help](https://grok.com/help/products-and-models/are-companions-available-on-the-web-or-android)
says companions are in the iOS app only. The developer documentation does
not mention them. Reports that they were retired in September 2026 come from
third parties and from posts by the `@grok` account, not from an xAI notice
that could be opened, so this memo does not state it. Either way they are an
in-app feature with no API.

## OpenAI

**OpenAI API.** Chat Completions and the
[Responses API](https://developers.openai.com/api/docs/guides/migrate-to-responses),
already the provider `openai`. The Assistants API "was officially sunset on
August 26, 2026, and is no longer available"
([migration guide](https://developers.openai.com/api/docs/assistants/migration));
its threads became Conversations of the Responses API.

**Codex.** Already the harness `codex` through `codex-acp`; see
[engines.md](engines.md#asking-before-acting).

**Agents API (beta).** "Gives your application access to the Codex harness
through an OpenAI-managed API": OpenAI keeps the session, its context and an
optional sandbox; the application sends input, follows progress by stream or
webhook, and continues the same session
([Agents API](https://developers.openai.com/api/docs/guides/agents-api.md),
[quickstart](https://developers.openai.com/api/docs/guides/agents-api/quickstart.md)).
It needs an API key with `api.agents.read`, `api.agents.write` and
`api.responses.write`, and the `OpenAI-Beta: agents=v1` header. It is
neither of the two engine kinds: the agent runs at OpenAI, not on the hub's
machine, and it is not a bare model.

**dots.** "Proactive assistants in ChatGPT", each with its own cloud
computer and browser, on ChatGPT Plus, Pro, Business and Enterprise plans
([introducing dots](https://openai.com/index/introducing-dots/),
[more people](https://openai.com/index/bringing-dots-to-more-people-in-chatgpt)).

- **Reach.** ChatGPT on desktop, web and phone; Slack and Teams; calls in
  ChatGPT or Apple CarPlay; texts by iMessage or RCS for eligible Pro users;
  an email address is announced. No API for dots appears in OpenAI's
  developer documentation.
- **Memory.** Shared with ChatGPT's memory
  ([dots FAQ](https://help.openai.com/en/articles/20001529-dots-privacy-security-and-safety-faqs)).
- **Connectors.** ChatGPT's plugins, which are MCP servers
  ([building MCP servers](https://developers.openai.com/api/docs/mcp)), shared
  across dots, ChatGPT and Codex. A plugin can also send events that wake
  a dot: [MCP Events](https://developers.openai.com/plugins/build/mcp-events),
  delivered by webhook to a callback URL ChatGPT supplies.
- **Terms.** The [Terms of Use](https://openai.com/policies/row-terms-of-use/)
  forbid users to "automatically or programmatically extract data or
  Output". Messaging a dot from a script through Slack, iMessage or ChatGPT
  would do that.
- **Maps.** Nothing as an engine. The documented way in for software is the
  other direction: a plugin, an MCP server that ChatGPT and dots call.

## Meta

**Meta Model API.** Meta's hosted models (Muse Wonder, Muse Spark, Muse
Ember, and others) at `https://api.meta.ai/v1`, authenticated with
`Authorization: Bearer $MODEL_API_KEY`
([API reference](https://dev.meta.ai/docs/api-reference.md)). It is
OpenAI-compatible: Chat Completions with
[streaming](https://dev.meta.ai/docs/protocols/chat-completions.md) and
[tool calling](https://dev.meta.ai/docs/tool-calling.md), plus Responses and
an Anthropic-compatible Messages endpoint. The quickstart names
`muse-spark-1.3` as the model
([quickstart](https://dev.meta.ai/docs/quickstart.md)).

- **Terms.** The [Model API Terms of Service](https://dev.meta.ai/legal/terms-of-service)
  forbid using the service "on behalf of any third party", and granting the
  key to one, including "through any model aggregator, API gateway, proxy, or
  similar offering". A hub holding its owner's key for its owner's bots is
  that owner's use; a hub shared with other people would hand them the key's
  use. Where the models may be used is set by the
  [geographic use policy](https://dev.meta.ai/legal/geographic-use-policy).
  Models named `…-contributor` are cheaper in exchange for Meta training on
  the prompts and answers
  ([pricing](https://dev.meta.ai/docs/pricing-rate-limits.md)).
- **Maps.** Everything, as for any provider.

**Muse Code.** Meta's terminal coding agent, `muse`
([Muse Code](https://dev.meta.ai/docs/muse-code.md)). It runs headless with
`muse exec --json` (JSONL events), takes stdio and Streamable HTTP MCP servers
in its settings file
([extending](https://dev.meta.ai/docs/muse-code/extending.md)), and can be
driven by "a stable, versioned session protocol", `muse serve`, with a
TypeScript SDK. Read again on 2026-12-17, from Meta's
[Muse Code SDK docs](https://meta-models.github.io/muse-code-sdk/1.5/guides/msp-concepts/)
(version 1.5):

- **`muse serve`** hosts sessions for one client program over its standard
  streams: JSON-RPC 2.0, the Muse Session Protocol (MSP), whose schema
  `muse schema` prints. The client sends commands (start a session, start a
  turn, decide an approval, each idempotent by `commandId`), the host streams
  the session as cursor-bearing view events folded from a durable log, and
  makes a few requests of its own: approvals and questions for the user. An
  approval request "carries no authority"; the decision is a command,
  `approval/decide`. Sessions resume from a cursor after the host or the
  client restarts. It is on unless `MUSE_EXPERIMENTAL_SDK_ENABLED=off`.
- **`muse acp`** ([Editors over ACP](https://meta-models.github.io/muse-code-sdk/1.5/guides/editors-acp/)),
  on by default but marked experimental with "no compatibility promise",
  runs the same host inside and speaks ACP version 1 on its standard
  streams. It supports `session/new`, `session/load` and resume of saved
  sessions, permission requests with Muse Code's own choices, questions as
  forms, the MCP servers the client passes (stdio and HTTP), and four
  approval modes as session modes: Allow all, Ask before unmatched actions,
  Ask on request, Deny unmatched actions. It has no read-only or plan mode
  yet, refuses `--yolo` and `--approval-mode` (the mode is picked by the
  client), refuses `-c` keys under `permissions`, and logs in only with a
  Muse Code account: `muse login` in a terminal (a device code), or ACP
  URL elicitation, which the hub does not offer. Other providers' keys are
  not supported. Exit code 5 means the gate is closed
  (`MUSE_EXPERIMENTAL_ACP`), 3 that the configuration or credentials did
  not load.

So the ACP adapter this memo expected is built in. Made a harness, the
entry would be `muse acp` in `HARNESSES` with the mode "Ask before
unmatched actions" in `modes` (to be confirmed: the mode ids the ACP
`session/new` answer lists), and `mcp` and `trust` set once a live run
shows how it treats the hub's MCP server; MCP tools a server declares
read-only run unasked "under on-request approvals", which the hub's
`readOnlyHint`s would cover. Writing MSP directly is not needed while
`muse acp` exists; it would be the fallback if the command went away, at
the cost of a second protocol client in the hub (commands, view-event
fold, cursors). No entry is added yet: one in `HARNESSES` is offered to
every user, and nothing about Muse Code has been run. For the owner, to
check it: install Muse Code (`curl -fsSL https://dev.meta.ai/install.sh |
bash`), sign in once with `muse login` on a Muse Code account (a
subscription or Model API billing; Meta Managed Accounts need an API key,
which `muse acp` does not take), and run `muse acp --help` to see the gate
is open.

**Muse.** Meta's personal agent, on a "Muse Secure VM" of its own, reached in
the Muse app on phone and desktop or in WhatsApp
([introducing Muse](https://about.fb.com/news/2026/09/introducing-muse-personal-ai-agent/),
[muse.ai](https://muse.ai/)). It connects to apps such as email, calendar and
Instagram, and keeps a memory the user can read and edit
([security and privacy](https://muse.ai/security-and-privacy)). No API or
custom MCP connector is documented. The
[Muse terms](https://muse.ai/terms) bind the user to the
[Meta Terms of Service](https://www.facebook.com/legal/terms), which say "you
may not access or collect data from our Products using automated means
(without our prior permission)".

**Meta AI.** The assistant in Meta's apps, under the
[Meta AI Terms](https://www.facebook.com/legal/ai-terms) and the same Meta
Terms of Service. Its models are the ones on the Model API; the assistant
itself has no API in Meta's developer documentation.

## Where each fits

No new engine kind is needed to start. Two products are one entry each in the
tables `engines.md` describes, and the rest stay out:

1. **Meta Model API as a provider** (#73, built: `PROVIDERS` has `meta`,
   "Meta", `https://api.meta.ai/v1`, needing a key). Chat, memory, routines
   and connectors all work as for any provider. The hub test
   `meta_bot_calls_the_model_api_with_its_own_key` checks the request against
   a scripted OpenAI-compatible server; no turn has been made with a real
   key. Its terms stay with the user: the key is theirs, used by their own
   bots.
2. **Grok Build as a harness** (#74, built: `HARNESSES` has `grok`,
   `grok --no-auto-update --permission-mode default --allow
   MCPTool(miniphant__*) agent --no-leader stdio`, with the environment
   `GROK_AUTO_PERMISSION_MODE=false`). It asks before writes and commands.
   Its modes `default`, `plan` and `ask` choose an agent, not a permission
   level, so the hub leaves them alone. It takes the hub's MCP server, and
   the hub alone asks for outward tools. `session/resume` and
   `session/load` work. `MPH_CONFORMANCE=grok` passes cases 1–4 and 6–8;
   case 2 passes with its failing step left out, because Grok reports a
   failed command as completed, and case 5 is skipped, as for every real
   harness. The gap: a Claude Code `defaultMode: acceptEdits` in the user's
   `~/.claude/settings.json` still lets it edit files unasked (see
   [engines.md](engines.md#asking-before-acting)). The Grok models need no
   harness: the provider `xai` (`https://api.x.ai/v1`) already reaches them.

Later, and only if wanted:

- **A third engine kind, a remote agent** (built): `openai-agents`, OpenAI's
  Agents API (beta), as `EngineKind::Remote` with `shell: false`,
  `files: false`, `own_tools: true` and `resumes: true`. The vendor runs the
  agent and its session; the hub sends input and maps the stream to
  `Reply`. The API hands back function calls (the hub's tools, which ask as
  for a provider) and MCP approval requests (put to the user), but not
  what runs in a sandbox, so sessions open without one. A bot made from a
  model asks before acting; one naming a saved agent (`agent_id`) does
  not, since its own tools stay its own. Tested against a scripted server
  (`conformance::remote` and the `remote` tests); a real run needs the
  owner's key ([engines.md](engines.md#remote-agents)).
- **Muse Code** as a harness through its own `muse acp`, once checked live
  (see [Meta](#meta)).
- **The reverse direction for consumer agents.** Grok Bot and ChatGPT (and
  so dots) call remote MCP servers. Miniphant offered as one lets them use a
  bot's tools: designed in [remote-mcp.md](remote-mcp.md). Built so far: a
  local Streamable HTTP server, off by default and on loopback only, with a
  token and a tool allow-list per client (`mphd mcp token new`); the same
  server through the owner's own relay (`mphd relay mcp on`); and OAuth 2.1
  with consent on a paired device (`mphd mcp oauth new`), served on
  loopback and through that relay, which is what ChatGPT needs. Tried with
  `wrangler dev` and curl as the client, not yet with a real ChatGPT.
- **Grok Bot's webhook trigger** (built): the connector `grok-bot`, which
  the hub serves itself (`hub = true` in the catalogue), has one tool,
  `start_routine`. It POSTs to the routine's URL with
  `Authorization: Bearer <key>` and, when the bot gives a message, the JSON
  body `{"message": …}`, as the
  [routine triggers](https://docs.grok.com/grok-bot/routine-triggers.md)
  page describes (checked again on 2026-12-17). The URL and key are what
  the user copies from the routine's Webhook section, kept in the vault as
  `grok-bot.url` and `grok-bot.key`. Every call waits for the user; a `200`
  comes back as "accepted, a run started", anything else as no run, said by
  its status (key refused, no routine, over the hourly limits, paused). The
  answer stays in Grok Bot. The hub test `grok_bot` checks this against a
  scripted webhook; no real routine was called.

What stays out: Grok Bot, dots, Muse and Meta AI as Miniphant bots.
Without an API to converse, the only way would be to drive their apps or
their Slack, X Chat, iMessage or WhatsApp presence by script. Each vendor's
terms forbid that, and the hub could neither see nor approve what those
agents do with their own computers and connectors. The apps can still offer
a plain link to them, such as Grok Bot's `grokbot://` deep link, which fills
in the message and leaves sending to the user.
