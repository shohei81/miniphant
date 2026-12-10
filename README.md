<p align="center"><img src="design/icon/rounded.png" width="112" alt="Miniphant icon: a small elephant"></p>

<h1 align="center">Miniphant</h1>

<p align="center">
Your assistants and your coding agents, on every machine you own, in one quiet app.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/chat-dark.webp">
    <img src="docs/images/chat-light.webp" width="840" alt="The Mac app. A bot has read a mail and drafted the reply; the send waits for Allow or Deny.">
  </picture>
</p>

Miniphant puts two things in one place:

- **Bots** are assistants you chat with or call. Each keeps its own
  instructions, memory, routines and apps. What answers is the harness or model
  you already use (opencode, Codex, Claude Code, Gemini, or any OpenAI-compatible
  API), and you can change it without losing the conversation.
- **Sessions** are the coding agents running in terminals on your machines.
  You see which are working and which wait for you, and you answer from the Mac
  or from your phone.

There is no Miniphant server and no account. A small hub runs on each of your
machines, and your devices connect to it directly over TLS 1.3 with a pinned
certificate.

## What you get

**One inbox for everything that waits for you.** A coding agent asks whether it
may run a command; a bot wants to send a mail. Both land in the same list on
every device, with the exact command or arguments, and one tap answers.

<p align="center">
  <img src="docs/images/inbox.webp" width="840" alt="The inbox: an approval for sending a mail, and a coding agent that asks to run a command.">
</p>

**Your agents, from anywhere.** Sessions come from
[herdr](https://github.com/herdrdev/herdr), which keeps agent terminals alive.
On the Mac a session is the real terminal. On the phone you read it, answer its
question, or send it a prompt.

<p align="center">
  <img src="docs/images/sessions.webp" width="840" alt="Sessions on two machines. One is working, one waits for an answer, one has finished.">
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
  <img src="docs/images/phone.webp" width="840" alt="The Android app: bots, a chat with an approval, the inbox, and a call.">
</p>

**Nothing to trust but your own machines.** Bots are directories of plain
files. Secrets live in the macOS Keychain. Every connection is encrypted and
pinned, and a device can be revoked in one command.

## Get started

You need a Rust toolchain. Miniphant is developed and tested on macOS (Apple
silicon); the hub and CLI should build on Linux, which is untested.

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
```

Make a bot and talk to it. A harness uses its own sign-in; a provider needs a
key in the vault.

```sh
mph bot new pal opencode                    # or: codex, claude, gemini, omp, hermes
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

### The apps

Neither app is signed or published yet, so both are built from source.

```sh
cd macos && ./build-app.sh && open build/Miniphant.app   # Apple silicon, Swift 6

cd android && export JAVA_HOME=<a JDK 21>
./build-rust.sh && ./gradlew assembleDebug               # Android SDK and NDK, cargo-ndk
```

Pair an app with a link or QR code from `mphd pair <name>`. A phone has to
reach the hub, so let the hub listen on an address the phone can reach (a
[Tailscale](https://tailscale.com) address is the simple way) and put that
address in the link:

```sh
MPHANT_LISTEN=100.64.0.7:4747 mphd &
mphd pair phone --addr 100.64.0.7:4747
```

Run a hub on every machine you want to see, and pair your devices with each.

## Bots

A bot is a named assistant you talk to in a chat. Miniphant keeps its
instructions, memory, routines and conversation; what answers is an engine
you choose per bot and can change later:

| Engine | What it is | Can do |
| --- | --- | --- |
| A harness: `opencode`, `codex`, `claude`, `gemini`, `omp`, `hermes`, `kimi` | The coding agent you already use, with its own sign-in and model settings. Miniphant talks to it over the [Agent Client Protocol](https://agentclientprotocol.com). | Whatever the harness can: shell, files, its own tools. Its permission requests come to you as approvals. |
| A provider: `openai`, `anthropic`, `google`, `xai`, `openrouter`, `groq`, `deepseek`, `zhipu`, `moonshot`, `ollama` | A model called directly through its OpenAI-compatible API, with a key from the vault. | Only what Miniphant hands it: apps, memory, notifications, routines, and looking at coding sessions. No shell. |

```sh
mph bot new mail opencode --title "Mail bot" --instructions mail.md
mph chat mail Anything from the landlord this week?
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

A bot stays the same bot when you give it another engine or model, in the
app or by editing `bot.toml`. Its instructions and memory were never the
engine's, and the next engine is handed the conversation so far: the latest
messages word for word and the opening of each earlier one, within a size
that fits any model (about 10,000 characters). The chat gets one line, "Now
answered by …", and goes on. A harness that is started again and can load
its own earlier session keeps doing that instead.

When a bot cannot answer, the chat says so in one plain sentence: the engine
is not installed or needs signing in, the key is missing or was refused, the
account is out of credit, the provider is busy, unreachable or having
trouble, it does not know the model, the model declined, the reply was cut
short, something the bot tried failed, or the bot was stopped. The same
holds on a voice call and for a routine. Each problem says whether trying
again can help and what else does (sign in, add a key, change the engine),
so the apps can offer exactly that. Trying again sends the same message to
the bot without you typing it again: its answer follows the problem, or, if
you have said more since, the message is repeated at the end of the
conversation first. The error as the hub saw it is kept out of the chat, in
the bot's directory with keys and tokens removed, and shown when you ask for
the details.

A bot is a directory of plain files on the hub's machine,
`~/.mphant/bots/<name>/`:

| File | Written by | Purpose |
| --- | --- | --- |
| `bot.toml` | you | Title, engine, model, working directory. |
| `BOT.md` | you | Role and instructions. |
| `MEMORY.md` | the bot | Lasting facts it learned. They survive `bot reset`. |
| `chat.jsonl` | Miniphant | The conversation. |
| `problems.jsonl` | Miniphant | Why turns failed: the details behind the last 50 problems. |

`~/.mphant/USER.md` holds facts about you that every bot is told. For a
harness or provider not in the table, set `command = ["my-agent", "acp"]` or
`base_url = "https://…/v1"` (with `key = "<vault name>"`) in `bot.toml`. A
provider must be reached over HTTPS unless it runs on the hub's machine.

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

### Apps and approvals

An app is a service a bot may use for you: mail, a calendar, a notes folder.
The hub runs the app's [MCP](https://modelcontextprotocol.io) server and holds
its credentials, so a bot never sees a token. Apps are listed in
`~/.mphant/apps.toml`:

```toml
[[app]]
name = "mail"
command = ["npx", "-y", "some-mail-mcp-server"]
ask = ["archive_*"]            # also ask before these tools
allow = ["send_read_receipt"]  # never ask for these
refuse = ["empty_trash"]       # never do these
[app.env]
MAIL_TOKEN = "vault:mail"      # filled from the vault
```

```sh
mphd vault set mail         # reads the secret from the terminal or stdin
mph apps
mph app tools mail
mph app call mail search '{"query": "from:landlord"}'
```

Secrets live in the macOS Keychain, or with `MPHANT_VAULT=file` in an
owner-only file in the hub's directory (the default on other systems).

Before the hub makes a call it decides who has to agree:

| Call | What happens |
| --- | --- |
| Pays, buys or transfers | Refused. The bot is told to hand it to you. No setting changes this. |
| Sends, shares, posts, publishes, deletes, or the tool declares itself destructive | Waits until you allow or deny it on one of your devices (15 minutes at most). |
| Anything else | Runs at once. |

`mph approvals` lists what is waiting with the exact arguments, and
`mph approve <id>` or `mph deny <id>` answers. Bots cannot answer.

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

## How it fits together

```mermaid
flowchart LR
  subgraph devices["Your devices"]
    mac["Mac app"]
    phone["Android app"]
    cli["mph"]
  end
  subgraph machine["Each of your machines"]
    hub["mphd, the hub"]
    herdr["herdr: agent terminals"]
    engines["Engines: opencode, codex, claude, …"]
    apps["Apps: MCP servers"]
  end
  providers["Model and voice providers"]
  mac -- "TLS 1.3, pinned" --> hub
  phone -- "TLS 1.3, pinned" --> hub
  cli -- "TLS 1.3, pinned" --> hub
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
- **Least privilege**: `mphd pair <name> --read-only` creates a device that
  can watch and read but not send prompts or keys.
- **Files**: the hub's directory (`~/.mphant`, or `$MPHANT_HOME`) and the
  client's saved link are readable by their owner only.
- **Apps**: credentials stay in the hub's vault and are given only to the
  app's own server process. Calls that reach other people or destroy data
  need your approval each time, and bots cannot approve.

Approvals guard the app path against a bot's mistakes and against text that
tricks it. They do not confine the bot: a harness runs with your user's rights
on the hub's machine, so its own permission settings still matter.

A device with control access can type into your agents, which is equivalent to
shell access on the hub's machine. Treat pairing links like SSH keys.

## Status

Early. Nobody uses it day to day yet.

- The hub, the CLI and both apps do what this page describes. The pictures
  show the design the apps are being moved to.
- Voice calls have only run against a scripted provider, never a real one or
  a real microphone.
- The apps are unsigned and unpublished; there is no iOS app.

## Development

`cargo test` runs the hub against a scripted herdr, a scripted harness and a
scripted model provider.

| Path | Role |
| --- | --- |
| `crates/mphantd` | The hub daemon, `mphd`. |
| `crates/mphant` | The command line client, `mph`. |
| `crates/mphant-client` | Client core: pinned TLS connection, reconnection. |
| `crates/mphant-ffi` | Swift and Kotlin bindings for the client core (UniFFI). |
| `crates/mphant-protocol` | Wire types shared by all of the above. |
| `macos` | The macOS app (Swift, embedded Ghostty terminal). |
| `android` | The Android app (Kotlin, Jetpack Compose). |
| `design` | The icon and the app design. |

## License

Apache-2.0
