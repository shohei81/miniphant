<p align="center"><img src="design/icon/rounded.png" width="112" alt="Miniphant icon: a small elephant"></p>

<h1 align="center">Miniphant</h1>

<p align="center">
Your assistants and your coding agents, on every machine you own, in one quiet app.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/chat-dark.webp">
    <img src="docs/images/chat-light.webp" width="840" alt="The Mac app. A bot has read a mail and drafted the reply; its finished steps are folded into one line, and the send waits for Allow or Deny.">
  </picture>
</p>

Miniphant puts two things in one place:

- **Bots** are assistants you chat with or call. Each keeps its own
  instructions, memory, routines and apps. What answers is the coding agent
  or model you already use (Claude Code, Codex, OpenCode, omp, Grok Build,
  Gemini CLI, or a model from OpenAI, Anthropic, Google, xAI, DeepSeek, GLM,
  Kimi, Meta and others), and you can change it without losing the
  conversation.
- **Sessions** are the coding agents running in terminals on your machines.
  You see which are working and which wait for you, read and answer them as
  a chat, look at their terminal, files and changes, and start new ones,
  from the desktop or from your phone.

There is no Miniphant server and no account. A small hub runs on each of your
machines, and your devices connect to it directly over TLS 1.3 with a pinned
certificate, or through a relay of your own that cannot read the traffic.

## What you get

**Notifications in one place, CLI-style answers.** A coding agent asks whether
it may run a command; a bot wants to send a mail. Both land behind the
**Notifications** bell button (lit with an orange dot when something waits),
leaving the main navigation focused on **Sessions** and **Bots**. Agent prompts
render as a CLI-style interactive selector (`❯ 1. …`) with direct click/tap,
keyboard navigation (`↑`/`↓`, `Enter`, `1`–`9`, `Esc`), and an inline reply
prompt instead of detached number buttons.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/inbox-dark.webp">
    <img src="docs/images/inbox.webp" width="840" alt="The inbox: an approval for sending a mail, and a coding agent that asks to run a command, with its answer keys.">
  </picture>
</p>

**Your agents, from anywhere.** Sessions come from
[herdr](https://github.com/herdrdev/herdr), which keeps agent terminals alive.
A session of Claude Code, Codex, OpenCode or omp reads as a rich chat
(Markdown tables, code blocks with copy, sanitized SVG previews, and inline
images) with its finished steps folded into one line; beside it, a right pane
holds an independent interactive **Terminal** shell in the session's working
folder (separate from the agent's own chat TUI, which stays available under
More › **Attach agent terminal**), its **Files** (with image and SVG preview),
and its **Diff** (horizontally scrollable, per turn or since the session
began). **New session** starts an agent in a folder you pick, from a composer
in the middle of the window. On the phone the same pane is a screen of its own.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/sessions-dark.webp">
    <img src="docs/images/sessions.webp" width="840" alt="A Claude Code session as a chat, with the right pane on Diff: the turn changed two files. The sidebar lists sessions on two machines, one row each, with a spinner, a dot or the age of the last activity.">
  </picture>
</p>

**Bots that act, and ask first.** A bot uses apps for you: mail, a calendar,
notes. Anything that sends, shares, posts or deletes waits for your approval.
Anything that pays is refused. Credentials stay in the hub's vault and a bot
never sees them.

**Bots that work while you are away.** "Summarize my inbox every weekday at
eight" becomes a routine. The answer is in the chat when you look.

**Talk to it.** A call connects you to a speech-to-speech model that is the bot
for the length of the call: same instructions, memory and approvals. It hands
real work to the bot's engine and tells you the outcome.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-dark.webp">
    <img src="docs/images/phone.webp" width="840" alt="The Android app: sessions, a session as a chat, a bot's chat with an approval, and the inbox.">
  </picture>
</p>

**Nothing to trust but your own machines.** Bots are directories of plain
files. Secrets stay in the hub's vault (the macOS Keychain, or an
owner-only file or the desktop keyring on Linux). Every connection is
encrypted and pinned, and a device can be revoked in one command.

### The apps

The apps share one quiet, tactile matte design: cool neutral surfaces with
subtle grain, a DeepSeek Blue accent, and clear signal colours for what needs
you (an orange dot) or what failed or ends something (red), in a light theme
and a dark one (`#151517`) that follow the system or your choice. The sidebar
has **New session** or **Import bot** (wrapping external harnesses/agents or
importing `.zip` archives), the two primary tabs **Sessions** and **Bots**
with a separate **Notifications** bell button, stable Claude and Codex usage
meters, and one-line rows whose single mark is a spinner, a dot, or the age of
the last activity (`4m`, `2d`). Chat renders rich Markdown (GFM tables, code
blocks, sanitized SVG previews, and images) and CLI-style interactive choices.
The composer is one card of two rows: the message, then attach, in a bot's chat
the permission mode where the engine has more than one in which it still asks
(Claude Code's Default and Plan), the model, the effort, and send, which turns
into stop while a turn runs.
Settings is a sheet over the window: appearance, live **English / Japanese**
language switching, voice, machines and their connection check, and devices.
[docs/visual-design.md](docs/visual-design.md) is the whole design, and
[design/app](design/app) holds the mockups.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.webp">
    <img src="docs/images/settings.webp" width="840" alt="Settings as a sheet over the Mac app: General, with the appearance as Light, Dark and System tiles, and the paired machines.">
  </picture>
</p>

| Platform | App | Hub | How you get it |
| --- | --- | --- | --- |
| macOS 14 or later, Apple silicon | Miniphant.app, with an embedded Ghostty terminal; it carries the hub and runs it | yes | the installer, the disk image, or Homebrew |
| Linux, arm64 and x86_64 | GTK 4 and libadwaita, with a VTE terminal, as a Flatpak | yes, as a systemd user service | the installer |
| Android 8 or later | Jetpack Compose | no | the APK |
| iOS | SwiftUI, phone first | no | builds from source with Xcode ([ios/README.md](ios/README.md)); not distributed yet |
| Any terminal | `mph`, the command line | | with the hub, or `cargo install` |

## Get started

### Install

The hub runs where your coding agents run; the apps are windows onto it.
Install the hub on every Mac or Linux machine whose bots and sessions you
want, and only the app on a phone. The Mac app carries a hub and runs it,
so on a Mac the app is enough.

**Mac** (Apple silicon, macOS 14 or later) **or Linux** (x86_64, arm64), in a
terminal:

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

It checks every download against the release's checksums and installs, for
your user, `mphd` and `mph` and, on a desktop, the app: Miniphant.app on a
Mac, the Flatpak on Linux (it says what
is missing). On Linux the hub runs as a systemd user service. Then open
Miniphant: on a Mac choose **Run the hub**, on Linux **Use the hub on this
computer**. Choose **Import bot**, connect an engine you use, and say something.

**Without a terminal**, download `Miniphant-<version>.dmg` from the
[Releases page](https://github.com/shohei81/miniphant/releases) and drag
Miniphant to Applications. It is not signed by a known developer yet, so
macOS refuses it the first time: on macOS 15 and later choose Open Anyway in
System Settings › Privacy & Security; on macOS 14 Control-click it and
choose Open.

**Homebrew:**

```sh
brew trust --tap shohei81/tap                     # Homebrew 7 loads other taps once trusted
brew install --cask shohei81/tap/miniphant-app    # the app, with its hub
brew install shohei81/tap/miniphant               # or the hub alone, built from source
```

**Android** (8 or later): open
[Miniphant-0.1.6-debug-signed.apk](https://github.com/shohei81/miniphant/releases/download/v0.1.6/Miniphant-0.1.6-debug-signed.apk)
on the phone and allow your browser to install it. Then, in the Mac app,
Settings › Devices › Pair a phone shows a code to scan with **Pair a
machine**.

[docs/install.md](docs/install.md) goes step by step: which machine gets
what, the installer's options (`--no-app`, `--service`, `--listen`, a
pinned `MINIPHANT_VERSION`), pairing, reaching the hub over Tailscale, and
deploying a relay of your own on `workers.dev` for a phone that cannot
reach it.

`mphd doctor` tells which engines could answer on this machine and how to
fix the others: a harness's program on `PATH`, a provider's key in the
vault. It also warns when Grok Build runs without herdr's hook (fix:
`herdr integration install grok`) and when a harness found in your shell is
missing from the `PATH` of the hub's service. Then it checks the relay and
remote MCP: a relay the hub has not registered at, remote MCP on with no
client or through a relay that carries none, a client whose bot is gone,
and one the hub refuses, with the same revoke and `new` commands the hub's
log gives for it. `mphd doctor --json` gives the same as JSON; see
[Checking the engines](docs/install.md#checking-the-engines).

### From source

You need a Rust toolchain. Miniphant is developed on macOS (Apple silicon).
The hub and CLI are tested on Linux too: Debian 13 on arm64, and on x86_64
built for it and tested under emulation.

```sh
git clone https://github.com/shohei81/miniphant && cd miniphant
cargo install --locked --path crates/mphantd    # mphd, the hub
cargo install --locked --path crates/mphant     # mph, the command line client
```

Start the hub and pair this terminal with it:

```sh
mphd &                    # listens on 127.0.0.1:4747
mphd pair laptop          # prints a pairing link and its QR code
mph login <link>
mph status                # what is on the hub and what waits for you
```

`mph status` sums the hub up on one screen: the machine's sessions and
which wait for an answer, the bots and which are busy, and what waits for
your approval, each with the command that answers it.

For scripts, `status`, `sessions`, `inbox`, `read`, `bots`, `notify`,
`notices` and `approvals` take `--json` and print one JSON object on one
line. `notices` goes on until the hub does, so it prints one object per
line, a line for each notice as it arrives:

| Command | Object |
| --- | --- |
| `mph status --json` | `machine`, `herdr`, `sessions` and `bots` (counts), `busy` (the busy bots' names), `needs_you`, `waiting` (sessions), `approvals` |
| `mph sessions --json` | `machine`, `herdr`, `sessions` |
| `mph inbox --json` | `machine`, `herdr`, `waiting` (screens) |
| `mph read <session> [lines] --json` | a screen |
| `mph bots --json` | `bots` |
| `mph notify --json <title> <body>` | `notice`: the notice it showed |
| `mph notices --json` | `notice`, on each line |
| `mph approvals --json` | `approvals` |

A session is `{session, agent, workspace, title, status, cwd}`: `session`
is the pane the other commands take (`w1:p2`), `status` herdr's (such as
`working`, `blocked`, `idle`), and `title` and `cwd` may be null. A bot is
`{name, title, engine, model, cwd, busy, routines}`, each routine `{name,
schedule, what, report}` with the schedule as `mph` shows it (`08:00
mon,fri`, `every 30m`). An approval is `{id, bot, title, detail}`: `bot` is
null when no bot asked, and `detail` holds the exact arguments, shortened
if very long. A screen is a session with two more fields: `screen`, the
end of its terminal (15 lines in `inbox`, 40 or the lines asked for in
`read`), and `error`, null unless `inbox` could not read that terminal,
when it says why and `screen` is null; `read` fails instead. A notice is
`{id, bot, title, body}`: `id` is the hub's number for it, and `bot` the
bot that sent it, null for a device. `notify --json` waits until the hub
has shown the notice and prints it as `notices --json` does: the one whose
id the hub's answer names, so not another device's notice with the same
words (an older hub names none, and the first with its words stands); `--json` comes
before the title there, as every word after it is the notice.
`herdr` is false when herdr is not running on the hub's
machine; `waiting` holds the `blocked` sessions, and `needs_you` is true
while a session or an approval waits. A session, bot or approval reads the
same in every command, so a waiting session in `mph status --json` is the
one `mph sessions --json` lists, and the one `mph inbox --json` shows with
its screen. `sessions --json` prints one answer, so it is refused with
`--watch`.

`mph` exits 0 when it did what was asked and 1 when it could not (not
logged in, the hub unreachable or refusing, or answering with something
other than what the command asked for: `mph: unexpected data from the hub:
the voice answered with Done { … }`), with `mph: <why>` on standard error.
A command given arguments it
does not take exits 2 with nothing on
standard output; standard error says why and shows only that command's
lines of the usage: ``mph bots: unknown option `--yaml` ``, then `usage:`
and the `bots [--json]` line. A command `mph` does not know exits 2 too.
`mph --help`, or `--help` after any command, prints the whole usage on
standard output.

Make a bot and talk to it. A harness uses its own sign-in; a provider needs a
key in the vault.

```sh
mph bot new pal opencode                    # or: codex, claude, gemini, omp, grok, hermes, kimi
mph chat pal What can you do?

mphd vault set openai                       # reads the key from the terminal
mph bot new scribe openai --model gpt-5
```

For sessions, run [herdr](https://github.com/herdrdev/herdr) 0.9.5 or later on
the same machine and start your agents in it:

```sh
mph sessions --watch
mph inbox                 # sessions waiting for an answer
mph keys w1:p2 1 enter    # answer one
mph prompt w1:p2 run the tests
```

### The apps from source

The released apps are not signed by a known developer yet (the Mac app is
ad-hoc signed, the APK debug-signed). Built from source, the Mac app
carries the hub and `mph` like a downloaded one.

```sh
cd macos && ./build-app.sh && open build/Miniphant.app   # Apple silicon, Swift 6

cd linux && cargo run --release   # GTK 4.18, libadwaita 1.7, VTE 0.80 for GTK 4, libpulse

cd android && export JAVA_HOME=<a JDK 21>
./build-rust.sh && ./gradlew assembleDebug               # Android SDK and NDK, cargo-ndk

just ios                                                  # Xcode, XcodeGen; see ios/README.md
```

Pair an app with a link or QR code from `mphd pair <name>`. A phone has to
reach the hub, so let the hub listen on an address the phone can reach (a
[Tailscale](https://tailscale.com) address is the simple way) and put that
address in the link:

```sh
MPHANT_LISTEN=100.64.0.7:4747 mphd &
mphd pair phone --addr 100.64.0.7:4747
```

Without an address the phone can reach, the hub can go through a relay
instead: a small Cloudflare Worker you deploy yourself with one command,
on your own `workers.dev` address
([relay/README.md](relay/README.md)), that both ends connect out to. The
device's pinned TLS session runs through it unchanged, so the relay cannot
read or change anything ([docs/relay.md](docs/relay.md) has the design and
what a hostile relay could still do). Point the hub at it, and links from
then on name it; a device tries the hub's address first and the relay
1.5 s later:

```sh
mphd relay miniphant-relay.you.workers.dev   # mphd relay status, mphd relay off
mphd pair phone
```

The hub tells its devices which relay it uses, so it can move to another
one later without pairing them again; a device that was away while it
moved can be given the new one in its settings (Relay).

Run a hub on every machine you want to see, and pair your devices with
each; [Install](#install) puts one on a machine without the Mac app. Each
release also has `mphd` and `mph` as archives for macOS (Apple silicon) and
Linux (x86_64, arm64).

## Bots

A bot is a named assistant you talk to in a chat. Miniphant keeps its
instructions, memory, routines and conversation; what answers is an engine
you choose per bot and can change later:

| Engine | What it is | Can do |
| --- | --- | --- |
| A harness: `opencode`, `codex`, `claude`, `gemini`, `omp`, `grok`, `hermes`, `kimi` | The coding agent you already use, with its own sign-in and model settings. Miniphant talks to it over the [Agent Client Protocol](https://agentclientprotocol.com). | Whatever the harness can: shell, files, its own tools. Its permission requests come to you as approvals; Miniphant puts OpenCode, Codex, Claude Code, omp and Grok Build in a mode that asks (see [Security](#security)). |
| A provider: `openai`, `anthropic`, `google`, `xai`, `openrouter`, `groq`, `deepseek`, `zhipu`, `moonshot`, `meta`, `ollama` | A model called directly through its OpenAI-compatible API, with a key from the vault. | Only what Miniphant hands it: apps, memory, notifications, routines, and looking at coding sessions. No shell. |
| A remote agent: `openai-agents` (beta) | An agent its vendor runs, with its session kept there: [OpenAI's Agents API](https://developers.openai.com/api/docs/guides/agents-api). Miniphant sends your message and shows what comes back. | Made from a model: only what Miniphant hands it, as for a provider, asking where a provider bot asks. A saved agent (`agent_id`): the tools it was saved with, none of Miniphant's; it asks only where its own tools hand the approval back. No shell or files on your machine. |

```sh
mph bot new mail opencode --title "Mail bot" --instructions mail.md
mph chat mail Anything from the landlord this week?
mph bot engine mail codex                 # give it another engine
mph chat mail                             # read the conversation back
mph bot stop mail                         # interrupt it
mph bot retry mail                        # answer again what ended in a problem
mph bot details mail                      # the technical detail behind that problem
mph bot reset mail                        # start the conversation over
mph bots
```

The same conversation shows on every device, including what the bot did and
what waits for your approval. The engine starts when you say something and is
stopped after 15 idle minutes; the conversation continues where it was.

Giving a bot an engine that does not ask before it acts is allowed, with a
warning: `mph bot new` and `mph bot engine` print it, and the Mac, Android and
Linux apps show it above that bot's conversation until you close it or the
bot is removed; a bot made again under the same name starts without it.

A new bot can start from a role: Secretary, Home, Travel, Health, Money,
Study, Research or Assistant. The role writes the bot's instructions in
plain words, chooses which connectors it may use, adds routines that only
look and tell (a morning brief, say), and gives it a first task that ends
with something you can use. Without an engine named, the bot gets the one
your other bots have, or an installed harness that asks before it acts.
`~/.mphant/roles.toml` adds roles of your own; [docs/assistant.md](docs/assistant.md)
has the roles and how the apps use them.

```sh
mph roles
mph bot new sec --role secretary --start          # it does its first task
mph bot new trips --role travel --about "a family trip to Kyoto" --no-routines
```

Every bot is told to be brief, to offer a reminder when something will need
doing later, and to say exactly what and to whom before anything leaves the
chat.

A bot stays the same bot when you give it another engine or model, in the
app or by editing `bot.toml`. Its instructions and memory were never the
engine's, and the next engine is handed the conversation so far: the latest
messages word for word and the opening of each earlier one, within a size
that fits any model (about 10,000 characters). The chat gets one line, "Now
answered by …", and goes on. A harness that is started again and can load
its own earlier session keeps doing that instead.

When a bot cannot answer, the chat says so in one plain sentence: the engine
is not installed or needs signing in, the key is missing or was refused, the
account is out of credit, the provider is busy or unreachable, the engine
is not responding (a provider's outage or a hung harness alike: "… is not
responding right now"), it does not know the model, the model declined, the reply was cut
short, something the bot tried failed, or the bot was stopped. The same
holds on a voice call and for a routine. Each problem says whether trying
again can help and what else does (sign in, add a key, change the engine),
so the apps can offer exactly that. Trying again sends the same message to
the bot without you typing it again: its answer follows the problem, or, if
you have said more since, the message is repeated at the end of the
conversation first. The error as the hub saw it is kept out of the chat, in
the bot's directory with keys and tokens removed, and shown when you ask for
the details: `mph bot details`, or Details under the problem in the Mac,
iOS, Android and Linux apps, as selectable monospace text with Copy (each
app says so when the hub kept none).

A bot is a directory of plain files on the hub's machine,
`~/.mphant/bots/<name>/`:

| File | Written by | Purpose |
| --- | --- | --- |
| `bot.toml` | you | Title, engine, model, working directory. |
| `BOT.md` | you | Role and instructions. |
| `MEMORY.md` | the bot, and you | Lasting facts it learned. They survive `bot reset`. |
| `routines.toml` | you or the bot | The work it starts by itself. |
| `chat.jsonl` | Miniphant | The conversation. Earlier ones are in `chats/`. |
| `problems.jsonl` | Miniphant | Why turns failed: the details behind the last 50 problems. |

`~/.mphant/USER.md` holds facts about you that every bot is told. For a
harness or provider not in the table, set `command = ["my-agent", "acp"]` or
`base_url = "https://…/v1"` (with `key = "<vault name>"`) in `bot.toml`.
Such a harness counts as asking before it acts only if you name the ACP
session mode in which it does, `asking_mode = "…"`; Miniphant then sets
that mode on every session. A provider must be reached over HTTPS unless
it runs on the hub's machine.
[Your data](#your-data) shows how to read and correct what a bot remembers
and how to take a bot out of Miniphant.

DeepSeek, GLM and Kimi are providers by name like the others. The name is
also the name of the key in the vault:

```sh
mphd vault set deepseek
mph bot new pal deepseek --model deepseek-flash
```

| Name | Platform | Model names, for example |
| --- | --- | --- |
| `deepseek` | DeepSeek, one address everywhere (`api.deepseek.com`) | `deepseek-flash`, `deepseek-v4-pro` |
| `zhipu` | GLM outside mainland China (Z.ai, `api.z.ai`) | `glm-5.4` |
| `zhipu-cn` | GLM in mainland China (BigModel, `open.bigmodel.cn`) | `glm-5.4` |
| `moonshot` | Kimi outside mainland China (`api.moonshot.ai`) | `kimi-k3`, `kimi-k2.6` |
| `moonshot-cn` | Kimi in mainland China (`api.moonshot.cn`) | `kimi-k3`, `kimi-k2.6` |

The two platforms of a vendor have separate accounts, and a key from one is
refused by the other, so each name has its own key. The model name is passed
on as you give it; the vendor's documentation lists the current ones. What
these models think before they answer stays out of the chat. Kimi's command
line is a harness as well (`kimi`); sign in by running it once in a terminal.

`meta` is Meta's Model API (`api.meta.ai`), which serves Meta's Muse models,
for example `muse-spark-1.3`, with a key from the
[Model API dashboard](https://dev.meta.ai/), stored as `mphd vault set meta`.
Meta's terms let the key be used only by you, not passed on to others, so
keep it on a hub only you use. Models whose names end in `-contributor`
are cheaper because Meta trains on what you send them and what they answer
([other companies' bots](docs/other-bots.md)).

`openai-agents` is OpenAI's Agents API, in beta. Its key needs the
`api.agents.read`, `api.agents.write` and `api.responses.write` permissions
and is stored as `mphd vault set openai-agents`. A bot made with a model
(`model = "gpt-6-astra"`) gets Miniphant's tools as functions; one whose
`bot.toml` names a saved agent (`agent_id = "agt_…"`) keeps that agent's own
tools. Sessions open without a sandbox, since what the agent runs there is
not handed back for approval. The session continues across restarts of the
hub; one OpenAI no longer has is replaced and told the conversation
([engines](docs/engines.md#remote-agents)). It was built against a scripted
server only: no turn has been made with a real key.

A harness bot reaches Miniphant by running `mph` as itself: `mph notify`
reaches your devices, and `mph sessions`, `read` and `prompt` let it work
with the coding agents on the machine. A provider bot has the same abilities
as tools, and instructing a coding agent asks you first.

### Routines

A routine is work a bot starts by itself. It says what to do and when: at a
time of day (optionally only on some weekdays) or on an interval.

```sh
mph routine add mail brief --at 08:00 --days mon,tue,wed,thu,fri Summarize my inbox
mph routine add mail watch --every 30m --report Check for mail from the landlord
mph routines
mph routine remove mail watch
```

When a routine is due the hub says its instruction in the bot's conversation,
and the bot answers there. `--report` tells the bot to change nothing and only
tell you. `--until YYYY-MM-DD` ends a routine. A time of day that passed while
the hub was off is caught up the same day. Bots can add routines for
themselves, so "do this every Monday" in a conversation is enough.

Routines are stored in `routines.toml` in the bot's directory.

### Skills

A skill is a named procedure kept once in `~/.mphant/skills/<name>/SKILL.md`
and shared by all the bots of a hub, whatever their engine: how to write the
weekly report, the steps of a release. Every bot may use every skill unless
you choose otherwise (below). [docs/skills.md](docs/skills.md) has the
format and what the choice does and does not stop.

### Connectors and approvals

A connector is a service a bot may use for you: mail, a calendar, files,
chat, notes, tasks, issues, code, web search, maps. The hub runs or reaches
the service's [MCP](https://modelcontextprotocol.io) server and holds its
keys and sign-ins, so a bot never sees a token. The hub ships a catalogue of
the vendors' own servers, each hosted by the vendor or pinned to one
version:

| Connector | Kind | Server | Runs | You provide |
| --- | --- | --- | --- | --- |
| `gmail` | mail | [Google's Gmail MCP server](https://developers.google.com/workspace/gmail/api/guides/configure-mcp-server) | `https://gmailmcp.googleapis.com/mcp/v1` | your own Google OAuth client (Desktop app), then a sign-in |
| `google-calendar` | calendar | [Google's Calendar MCP server](https://developers.google.com/workspace/calendar/api/guides/configure-mcp-server) | `https://calendarmcp.googleapis.com/mcp/v1` | the same, then a sign-in |
| `google-drive` | files | [Google's Drive MCP server](https://developers.google.com/workspace/drive/api/guides/configure-mcp-server) | `https://drivemcp.googleapis.com/mcp/v1` | the same, then a sign-in |
| `microsoft-365` | mail | [Microsoft's Work IQ MCP server](https://learn.microsoft.com/en-us/microsoft-365/copilot/extensibility/work-iq/mcp/overview): Outlook mail and calendar, OneDrive | `https://workiq.svc.cloud.microsoft/mcp` | a work or school account in a tenant with Work IQ; an Entra app registration with admin consent, then a sign-in |
| `slack` | chat | [Slack's MCP server](https://docs.slack.dev/ai/slack-mcp-server) | `https://mcp.slack.com/mcp` | an internal Slack app of your workspace (client ID and secret), then a sign-in |
| `notion` | notes | [Notion MCP](https://developers.notion.com/docs/mcp) | `https://mcp.notion.com/mcp` | a sign-in |
| `todoist` | tasks | [Todoist's MCP server](https://github.com/Doist/todoist-ai) | `https://ai.todoist.net/mcp` | a sign-in |
| `linear` | issues | [Linear's MCP server](https://linear.app/docs/mcp) | `https://mcp.linear.app/mcp` | a sign-in |
| `atlassian` | issues | [Atlassian Rovo MCP server](https://developer.atlassian.com/cloud/rovo-mcp/guides/supported-tools/): Jira and Confluence | `https://mcp.atlassian.com/v2/mcp` | a sign-in |
| `gitlab` | code | [GitLab MCP server](https://docs.gitlab.com/user/model_context_protocol/mcp_server/) | `https://gitlab.com/api/v4/mcp` | a sign-in; the top-level group has to allow the MCP server |
| `github` | code | [GitHub's MCP server](https://github.com/github/github-mcp-server) (MIT) | `https://api.githubcopilot.com/mcp/` | a fine-grained personal access token |
| `brave-search` | search | [Brave Search MCP server](https://github.com/brave/brave-search-mcp-server) (MIT) | `npx -y @brave/brave-search-mcp-server@2.2.0` on the hub's machine; needs Node.js | a Brave Search API key |
| `google-maps` | maps | [Google Maps Experience agent tools](https://developers.google.com/maps/ai/maps-experience-agent-tools): places, routes, weather | `https://mapstools.googleapis.com/mcp` | a Google Maps Platform API key |
| `browser` | browser | [Playwright MCP](https://github.com/microsoft/playwright-mcp) (Apache-2.0) | `npx -y @playwright/mcp@0.0.87` on the hub's machine, per bot, driving a headless Chromium of the bot's own; needs Node.js 20 and Chrome, Edge or Chromium | nothing |
| `grok-bot` | assistant | the hub itself, posting to a [Grok Bot routine's webhook](https://docs.grok.com/grok-bot/routine-triggers.md) | nothing on the hub's machine | the routine's webhook URL and key |

Not in the catalogue: Dropbox, whose server signs in only the clients it
lists (an app of your own would have to name the exact port the browser
returns to), and personal Microsoft accounts (Outlook.com, personal
OneDrive), which Microsoft's server does not take. Any MCP server can still
be added by hand, below.

```sh
mph connectors                  # the catalogue and where each stands
mph connector add brave-search  # asks for the key, checks that it works
mph connector add notion        # prints the page to sign in on
mph connector sign-in gmail     # sign in again
mph connector remove github [--forget]   # --forget also drops its keys
mph bot connectors pal gmail google-calendar   # pal may use only these
mph bot connectors pal --all    # every one, now and later (the default)
mph bot skills list pal         # the skills pal may use and those on the hub
mph bot skills add pal weekly-report [--force]   # --force: not on the hub yet
mph bot skills remove pal weekly-report
mph bot skills all pal          # every skill, now and later (the default)
mph bot skills none pal
```

`mph bot skills` needs a hub of protocol 16 or later, and the Mac, iPhone,
Linux and Android apps show a bot's skills only once they are updated too;
`mph` says when the hub is too old.

Keys go into the hub's vault as `<connector>.<key>` and cannot be read back.
A sign-in happens in a browser: on the hub's machine the browser comes back
to the hub by itself. From another machine, `mph connector sign-in` catches
the browser's return itself and hands it to the hub; from a phone, the app
does the same, or you paste the address of the page that did not load.
Google's sign-in by code does not cover Gmail, Calendar or Drive, so those
need that hand-over; Notion, Todoist, Linear, Atlassian, GitLab, Slack and
Microsoft 365 work the same way. The sign-in is renewed by the hub and
handed only to the connector's server. Miniphant ships no OAuth client
secrets: Notion, Todoist, Linear, Atlassian and GitLab let the hub register
itself; for Google, Slack and Microsoft 365 you create a client of your own
(the hub tells you where).

#### A browser of the bot's own

The `browser` connector gives each bot that may use it a browser of its own
for pages that have no other way in. The hub starts Chrome, Edge or
Chromium headless on the bot's own profile in `~/.mphant/browsers/<bot>/`
(never your own browser's profile), when the bot first uses it, and closes
it after 15 idle minutes; sites you signed in to there stay signed in. It
uses the browser named by `MPHANT_BROWSER`, else Chrome, Edge or Chromium
where they are usually installed, else Playwright's Chromium
(`npx playwright install chromium`); it installs nothing itself, and
`mph connector check browser` says what is missing. Every click and
keystroke is judged by the element it lands on: paying, typing into a
password, card or bank field, and running code in the page are refused;
submitting a form and clicking anything that sends, posts, books, signs or
deletes waits for your approval, which shows the page, the element and what
the form holds.

```sh
mph bot browser pal --watch frames/        # a picture per change, as JPEG files
mph bot browser pal --take-over            # use it yourself: click X Y, type TEXT, key Enter, scroll X Y DY, open URL
mph bot browser pal --forget               # close it and delete its profile
```

While you have the browser, the bot waits. That is how you sign in to a site
for the bot or type a card number. The Mac, Linux and Android apps do the
same from a bot's chat: watch its browser, take it over and hand it back
(on a device paired for control), or forget it. The Mac, iPhone, Linux and
Android apps show an approval's picture of the page in its card. See
[docs/computer-use.md](docs/computer-use.md).

#### Starting a Grok Bot routine

Grok Bot has no API to talk to, but a routine of yours can start from a
webhook: ask your Grok Bot for a webhook trigger, then copy the URL and key
from the routine's Webhook section into `mph connector add grok-bot`. A bot
may then start that routine with a message (`grok-bot__start_routine`); every
call waits for your approval. Grok Bot does the work and answers in its own
chat: the bot only learns whether a run started (`200`), or why not (the key
was refused, no such routine, over its hourly limits). See
[docs/other-bots.md](docs/other-bots.md).

#### A bot's tools for remote agents (preview)

The hub can serve one bot's tools over MCP to an agent elsewhere, such as
Grok Bot, with a token per agent naming the tools it may call. It is off
unless `MPHANT_MCP_LISTEN` gives a loopback address; `mphd relay mcp on`
also serves it at `https://<relay>/mcp/<hub id>` through a relay you
deployed yourself (that relay reads MCP traffic, tokens included). Calls
that send, share, post or delete still wait for your approval. See
[docs/remote-mcp.md](docs/remote-mcp.md).

```sh
mphd mcp token new grok --bot pal --tools remember,mail__read_note
MPHANT_MCP_LISTEN=127.0.0.1:4748 mphd     # serves http://127.0.0.1:4748/mcp
mphd mcp token list                       # mphd mcp token revoke grok
```

An agent that signs in with OAuth instead of a fixed token is registered
the same way, with the addresses its sign-in may return to (https, or http
to 127.0.0.1 or [::1]). It is a public client held to PKCE unless
`--secret` gives it a secret, which is printed once. Signing in shows a
code on the agent's page and asks on your devices; approve only if the
codes match. Access tokens last an hour, refresh tokens are rotated on
every use, and a grant lasts 90 days at most. OAuth is served wherever MCP
is, on the loopback address and through your own relay after `mphd relay
mcp on`, and only once a client is registered. Through the relay the agent
is given only `https://<relay>/mcp/<hub id>`: its first request, without a
token, is answered with where to sign in, and the metadata and sign-in
pages are served beside that URL. A token is good only at the URL it was
issued for, so one from a sign-in on loopback is refused through the relay.

```sh
mphd mcp oauth new chatgpt --bot pal --tools remember --redirect https://example.com/callback
mphd mcp oauth list                       # clients and how many grants each holds
mphd mcp oauth revoke chatgpt             # ends its grants too
mphd relay mcp status --json              # on or off, the URL, and every client
```

`mphd relay mcp status` lists every client with its bot, whether it holds
a token or signs in with OAuth, and whether the hub refuses it (`ok` or
`refused (<why>)`, as below), under a header counting the clients and the
refused ones; standard error gives each refused client's reason and fix,
in the words of the hub's log and `mphd doctor`: ``The hub refuses
`<client>`: <reason>. To <fix>``.
`--json` prints the same as one JSON object, with `refused` the count and
each client's `state`, `reason` and `hint`. No token, secret or digest is
shown.

A client is bound to the bot it was made for, not to its name. `mph bot
remove`, or importing a bot in its place, revokes every token and OAuth
client of that bot with their grants; a bot deleted by hand and made again
under the same name refuses the old clients' tokens. A token from
Miniphant 0.1.3 or earlier is kept only while its bot's directory is older
than the token, and refused where the file system cannot say; make it
again with `mphd mcp token revoke` and `mphd mcp token new`. The hub's log
says so on each refused request, with the exact two commands for that
client: its tools, and for OAuth its redirect URIs and `--secret`. When
the bot is gone, it gives both ways out: revoke the client if the bot is
not coming back, or make the bot again, then revoke and make the client
again. See
[docs/remote-mcp.md](docs/remote-mcp.md).

`mphd mcp token list` and `mphd mcp oauth list` mark each client by the
rule the hub applies to every request: `ok`, or `refused (deleted)` (its
bot is gone), `refused (replaced)` (the bot of that name is another) or
`refused (legacy)` (from 0.1.3 or earlier, not provably for this bot). For
each refused client, standard error gives the reason and the commands that
fix it, as `mphd relay mcp status` does. `--json` prints an array of
clients with `state` and, when refused, `reason` and `hint` (the fix,
without its leading "to").

`~/.mphant/connectors.toml`, in the shape of the built-in
[catalogue](crates/mphantd/connectors.toml), adds connectors or replaces
them by name.
[docs/connectors-live.md](docs/connectors-live.md) is how each one is tried
against its real service, and `scripts/connectors-drift.sh` compares the
tools a live server lists with the catalogue.

#### Apps written by hand

Any other MCP server can be added in `~/.mphant/apps.toml`; it appears in
`mph connectors` as custom:

```toml
[[app]]
name = "mail"
command = ["npx", "-y", "some-mail-mcp-server"]
ask = ["archive_*"]            # also ask before these tools
allow = ["send_read_receipt"]  # never ask for these
refuse = ["empty_trash"]       # never do these
[app.env]
MAIL_TOKEN = "vault:mail"      # filled from the vault

[[app]]
name = "tracker"
url = "https://mcp.tracker.example/mcp"  # MCP over HTTP
[app.headers]
Authorization = "Bearer vault:tracker"
# or, for a server that describes its own sign-in: [app.oauth]
```

```sh
mphd vault set mail         # reads the secret from the terminal or stdin
mph apps
mph app tools mail
mph app call mail search '{"query": "from:landlord"}'
```

A harness bot gets these tools, and the hub's own, as MCP tools: the hub
lists `mph mcp` as an MCP server when it opens the harness's session, and
each call is judged as below. `mph app call` does the same from a shell.

Secrets live in the macOS Keychain, or with `MPHANT_VAULT=file` in an
owner-only file in the hub's directory (the default on other systems). On
Linux, `MPHANT_VAULT=secret-service` keeps them in the desktop's keyring
(GNOME Keyring, KWallet) through `secret-tool`; it encrypts them with the
login password, but unlike the Keychain it hands them to any program of the
same user while it is unlocked.
A server that repeats a key or token in what it answers has it replaced by
`[hidden]` before a bot or a device sees it.

Before the hub makes a call it decides who has to agree:

| Call | What happens |
| --- | --- |
| Pays, buys or transfers | Refused. The bot is told to hand it to you. No setting changes this. |
| Sends, shares, posts, publishes, deletes, creates or writes (a tool named `create_…`, `add_…`, `new_…`, `insert_…`, `upload_…` or `…_write…`), or the tool declares itself destructive | Waits until you allow or deny it on one of your devices (15 minutes at most). |
| Anything else | Runs at once. |

Each connector in the catalogue comes with its own `ask`, `allow` and
`refuse` lists on top of these: creating or updating something waits for
you however the tool is named (a draft, an event, an issue, a page),
GitHub and GitLab never delete, Drive
never deletes, Atlassian is not given the right to delete, and so on. Where
the service itself asks before it acts, as Google's servers do, the hub
passes on "allow once" only for a call you allowed.

`mph approvals` lists what is waiting with the exact arguments, and
`mph approve <id>` or `mph deny <id>` answers. Bots cannot answer.
`mph approvals --json` gives the list to a script; [From
source](#from-source) has its shape.

### Voice

A voice call connects you to a speech-to-speech model: it hears you and
answers in its own voice, with no text in between, and you can talk over it.
During the call that model is the bot. It has the bot's instructions and
memory, uses the bot's tools under the same approval rules, and hands real
work to the bot's engine (a harness that runs commands, say) and tells you
the outcome. What both of you said is written into the bot's chat.

```sh
mphd vault set xai
mph voice xai grok-voice-latest eve      # provider, model, voice
mph voice                                 # show it; `mph voice off` removes it
```

`xai` and `openai` are known by name. Any other provider that speaks OpenAI's
Realtime protocol over a WebSocket goes into `~/.mphant/voice.toml` with
`base_url` (and `key`, a vault secret's name; `dialect = "xai"` if it takes
its session settings the way xAI does). `transcribe = "<model>"` names the
model that writes down what you say, where the provider wants one named.

The hub holds the connection to the provider, so the key stays in its vault
and the phone only talks to the hub. A call in which nobody speaks for five
minutes is ended. `mph call <bot>` is a call over standard input and
output, as raw 24 kHz mono 16-bit audio, for trying a provider without an
app; it has no echo cancellation, so use headphones.

## Your data

What a bot learns about you is yours. You can read it, correct it, take it
out and move it, from the command line or from a paired device.

```sh
mph bot memory mail                  # what the bot remembers
mph bot memory mail --edit           # correct it in $EDITOR; --set <file> replaces it
mph user --edit                      # what every bot is told about you

mph bot export mail                  # writes mail-2026-12-10.zip here
mph bot export mail ~/backups/mail.zip
mph bot import mail-2026-12-10.zip   # on this hub or any other
mph bot import mail-2026-12-10.zip --name mail-2
```

A change to a bot's memory reaches a harness when its next conversation
starts and a provider's model with the next message.

An export is one zip file of plain files. Zip, because every computer and
every phone opens it without installing anything, and because a zip reader
sees the whole list of files before it unpacks one, which lets the hub
refuse a bad archive before writing anything.

| In the archive | What it is |
| --- | --- |
| `README.md` | This table. |
| `miniphant.toml` | The bot's name, when and on which machine the archive was made, how many links were left out, and the format's number (1). |
| `bot.toml`, `BOT.md`, `MEMORY.md`, `routines.toml` | The bot's definition, instructions, memory and routines, as they are in its directory. |
| `chat.jsonl` | The conversation as the hub keeps it, one JSON message per line. |
| `chat.md` | The same conversation as Markdown, to read. |
| `chats/<time>.jsonl`, `.md` | Earlier conversations, one for each `bot reset`, in the same two forms. |
| `files/…` | Everything else in the bot's directory: the files it gathered. |

Never in an archive: secrets from the vault, the bot's own login to the hub
(`.mphant/`), the engine's log, session id and model context, the errors
behind problems (`problems.jsonl`), `USER.md` (it belongs to the hub, not to
one bot), symbolic links and what they point to, and anything outside the
bot's directory. A working directory given with `--cwd` is not the bot's own
and is not packed; its path stays in `bot.toml`.

An archive holds at most 10,000 files, 1 GiB unpacked and 256 MiB packed; a
bot that keeps more is refused with the limit it broke. The hub packs into a
temporary file and the device fetches it in pieces of 256 KiB over the
connection it already has, one piece per request, so neither side holds more
than a piece in memory and chat, notices and approvals keep flowing. The
file is written under `<name>.part` and renamed when it is complete.

`mph bot import` makes the bot again from such a file. Nothing in an
archive is trusted:

- Paths that are absolute or contain `..`, links, special files, files that
  appear twice, archives over the limits above, encrypted or zip64 archives
  and unknown engines are refused, and nothing is written.
- `bot.toml`, the routines and the conversation are parsed and written anew;
  routines count from the moment of the import. Every file is created for
  the owner only and never executable, whatever the archive says. The hub's
  own files (`.mphant/`, `session`, `engine.log`, …) cannot come in.
- The working directory is not taken over: the bot works in its own
  directory until you give it another.
- A name that is taken is refused. `--name <new-name>` imports under another
  name; `--replace` deletes the bot that has the name and puts this one in
  its place.
- Some things only you can vouch for, and without `--trust` the import
  stops and lists them: a `command` in `bot.toml` (a program that would run
  on the hub's machine with your rights), a `base_url` (an address that would
  be sent the conversation and a key from the vault), and files for a bot
  that a harness answers (a harness takes settings, tools and hooks from the
  directory it works in). An engine known by name, and files for a model
  without a shell, need no vouching. Bots cannot vouch.

Importing a bot is taking on its instructions and routines. Read `BOT.md`
and `routines.toml` in an archive you did not make; the import prints which
routines will start by themselves. Keys do not travel: store them on the new
hub with `mphd vault set <name>`.

A device paired read-only can read a bot's memory and export a bot, as it
can read its conversation; it cannot change memory or import.

## How it fits together

```mermaid
flowchart LR
  subgraph devices["Your devices"]
    desktop["Mac and Linux apps"]
    phone["Android and iOS apps"]
    cli["mph"]
  end
  relay["Your relay (optional): a Cloudflare Worker"]
  subgraph machine["Each of your machines"]
    hub["mphd, the hub"]
    herdr["herdr: agent terminals"]
    engines["Engines: claude, codex, opencode, omp, grok, …"]
    apps["Connectors and apps: MCP servers"]
  end
  providers["Model, remote agent and voice providers"]
  desktop -- "TLS 1.3, pinned" --> hub
  phone -- "TLS 1.3, pinned" --> hub
  cli -- "TLS 1.3, pinned" --> hub
  phone -.->|"the same pinned TLS, as opaque bytes"| relay
  relay -.-> hub
  hub --> herdr
  hub --> engines
  hub --> apps
  hub -- "HTTPS" --> providers
```

The hub owns every bot's conversation, memory, routines, apps and approvals,
so each device shows the same state and a bot keeps working when no device is
connected. [docs/design.md](docs/design.md) has the decisions and the
protocol.

## Security

- **Encryption**: every connection is TLS 1.3. The hub creates a self-signed
  certificate on first use.
- **Pinning**: a pairing link carries the SHA-256 of that certificate, and the
  client accepts no other. There is no certificate authority to trust or to
  compromise.
- **Devices**: `mphd pair <name>` prints a pairing link once, as text and as
  a QR code. The hub keeps only the SHA-256 of its secret. `mphd devices`
  lists devices and `mphd revoke <name>` removes one and closes its open
  connections within a second.
- **Relay**: a relay carries the pinned TLS session as opaque bytes. The hub
  proves its identity to the relay with its certificate's key, and tells it
  which devices to admit by a value derived one way from each secret's
  SHA-256, so the relay holds nothing that opens the hub. A TLS failure
  through a relay is reported as "cannot reach", never as "pair again", and
  at most half the hub's connections may come through it.
- **Least privilege**: `mphd pair <name> --read-only` creates a device that
  can watch and read (terminals, conversations, memory, a bot's archive) but
  not send prompts or keys, change a bot, or import one.
- **Files**: the hub's directory (`~/.mphant`, or `$MPHANT_HOME`) and the
  client's saved link are readable by their owner only. The apps keep
  pairing links in the Keychain (Mac, iOS), encrypted with a key in the
  Android Keystore, or in the desktop's Secret Service (Linux).
- **Vault**: keys and sign-ins live in the macOS Keychain, or in an
  owner-only file (`MPHANT_VAULT=file`, the default on Linux), or in the
  desktop's keyring (`MPHANT_VAULT=secret-service`). `mphd vault` stores and
  removes them on the hub's machine; no device and no bot can read one back,
  and a server that repeats one in its answer has it replaced by `[hidden]`.
- **Approvals**: calls that pay are refused; calls that send, share, post,
  publish, create, write or delete wait for you on one of your devices
  (15 minutes at most), with the exact arguments. Bots cannot approve, and
  neither can a device paired read-only.
- **Apps**: credentials are given only to the connector's own server
  process, or sent only to its own address.
- **Remote MCP**: off unless `MPHANT_MCP_LISTEN` names a loopback address;
  each remote agent has its own token (the hub keeps its SHA-256) naming the
  one bot and the tools it may call, revoked with `mphd mcp token revoke`.
  It can also be reached through a relay you deployed yourself, only after
  `mphd relay mcp on` (off by default). The relay then sees MCP requests and
  answers, since it terminates TLS for MCP, but never device traffic or
  approvals, which stay pinned end to end. With an OAuth client registered
  it also carries the sign-in pages, codes and tokens, though the consent
  itself is given on your device. It rate-limits each token, and the
  sign-in routes, which carry none, per hub
  ([docs/remote-mcp.md](docs/remote-mcp.md#through-your-relay)).
- **Bots' browsers**: each runs on a profile of its own under the hub's
  directory, never your own browser's, with the system keychain, sync and
  extensions off. Its DevTools connection is a pipe only the hub holds;
  Playwright MCP reaches it through a loopback WebSocket whose path is a
  256-bit secret. A harness runs as your user and can still read that
  profile like any of your files.
- **Harness bots**: Miniphant starts each harness it knows in the most
  careful setting in which it still works, and sets its mode again on
  every session (`session/set_mode`), so what the harness asks about
  reaches your devices as an approval. A harness that refuses the mode, or
  leaves it for one that does not ask, is not given the message or is put
  back. The apps' permission switch offers only modes that still ask.
- **Archives**: an export never contains a secret, a login or anything
  outside the bot's directory. An import is checked before anything is
  written, and a program or address named by the archive is only taken over
  when you say so.

What a harness bot asks before, checked by having each harness `rm` a file
and POST a file to a local server, refusing and then allowing
([docs/engines.md](docs/engines.md#asking-before-acting) has the details):

| Harness | How it is made to ask | Asks before |
| --- | --- | --- |
| OpenCode | its permission rules (`OPENCODE_PERMISSION`): everything but reading and searching inside its directory asks | commands, edits, fetching pages, anything outside its directory, `.env` files |
| Codex | session mode `read-only`: Codex's sandbox allows no writes and no network, and the user, not Codex's own reviewer, approves stepping out of it | anything that writes or reaches the network; commands that only read run without asking |
| Claude Code | session mode `default` ("always ask before making changes"), whatever `defaultMode` your settings or a resumed session had | commands Claude Code does not consider read-only, edits, fetching pages |
| omp | `--approval-mode always-ask` | commands, edits, deletes, subagents; reading files and public web pages is not asked |
| Grok Build | `--permission-mode default` ("ask") with its Auto mode switched off (`GROK_AUTO_PERMISSION_MODE=false`) | commands Grok Build does not consider read-only, edits; `mkdir`, `touch` and reading are not asked |
| Gemini CLI, Hermes, Kimi Code | not made to ask; `mph bot new` and `mph engines` say so | whatever their own settings say |

Approvals guard against a bot's mistakes and against text that tricks it.
They do not confine the bot: a harness runs with your user's rights on the
hub's machine, and rules in your own harness settings that allow a command
outright (Claude Code's `permissions.allow`, opencode's per-agent
`permission`, omp's `tools.approval`, Codex's rules files, Grok Build's
`[permission] allow`) still apply, and so does `defaultMode: acceptEdits`
in your `~/.claude/settings.json`, which Grok Build reads too and which
lets it edit files unasked.

A device with control access can type into your agents, which is equivalent to
shell access on the hub's machine. Treat pairing links like SSH keys.

## Status

Early. Nobody uses it day to day yet.

- The hub, the CLI and the Mac, Linux and Android apps do what this page
  describes. The pictures are drawn from the mockups in
  [design/app](design/app), which the apps follow.
- Voice calls have only run against a scripted provider, never a real one or
  a real microphone. The `openai-agents` engine has only run against a
  scripted server.
- The latest release, 0.1.6, is a pre-release, as were 0.1.0 to 0.1.5. Its
  Mac app is ad-hoc signed and not notarized and its APK debug-signed; it
  has Flatpaks for arm64 and x86_64. Releases are built on a Mac by
  `packaging/release-all.sh`, which builds and checks a whole release,
  signed once there is a Developer ID and a release key
  ([docs/releasing.md](docs/releasing.md)); the release workflow
  (`.github/workflows/release.yml`) has not run on GitHub yet.
- The iOS app (`ios/`) builds from source with Xcode and is not
  distributed; it has not been built with Xcode or run on a phone yet
  ([ios/README.md](ios/README.md)).
- Remote MCP through your own relay, OAuth sign-in included, is built and
  tested locally with `wrangler dev`, not yet on a deployed relay or with a
  real Grok Bot or ChatGPT
  ([docs/remote-mcp.md](docs/remote-mcp.md#phases)).
  The relay has no push notifications yet ([docs/relay.md](docs/relay.md)).

## Development

`cargo test` runs the hub against a scripted herdr, a scripted harness and a
scripted model provider. The stand-ins (harnesses, providers, MCP apps,
Chromium, vendors' services) are Rust, built into the test binaries
(`crates/mphantd/tests/fakes`), so the tests need no Python; a test fails
if a fixture or test names it. `scripts/connectors-drift.sh`, which the
`mph` connectors test runs, is `sh` and `awk`, and that test fails if a
script it runs names another interpreter: nothing in `just check` needs
`python3`.
`just check` runs what a change must pass: `cargo fmt --check`, clippy with
warnings denied, and the tests. `just fmt` formats. Neither covers the apps.

| Path | Role |
| --- | --- |
| `crates/mphantd` | The hub daemon, `mphd`. |
| `crates/mphant` | The command line client, `mph`. |
| `crates/mphant-client` | Client core: pinned TLS connection, reconnection. |
| `crates/mphant-ffi` | Swift and Kotlin bindings for the client core (UniFFI). |
| `crates/mphant-protocol` | Wire types shared by all of the above. |
| `macos` | The macOS app (Swift, embedded Ghostty terminal). |
| `ios` | The iOS app (SwiftUI), phone first; its Xcode project comes from `project.yml`. |
| `apple` | The Swift rules the macOS and iOS apps share (`swift test` there). |
| `android` | The Android app (Kotlin, Jetpack Compose). |
| `linux` | The Linux app (Rust, GTK 4 and libadwaita, VTE terminal) and its Flatpak manifest. |
| `relay` | The relay, a Cloudflare Worker with a Durable Object, deployed by you ([relay/README.md](relay/README.md)). |
| `design` | The icon and the app mockups. |
| `docs` | Design notes and guides; [docs/install.md](docs/install.md) is the place to start. |
| `packaging` | The installer, the Mac disk image, the Homebrew formula and cask, the Flatpaks, and the release scripts. |
| `scripts` | Maintenance scripts, such as `connectors-drift.sh`. |
| `site` | The landing page, published from the `gh-pages` branch. |

## License

Apache-2.0
