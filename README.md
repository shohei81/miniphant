<p align="center"><img src="design/icon/rounded.png" width="128" alt="Miniphant icon: a small elephant"></p>

# Miniphant

Personal assistants and coding agents, on every machine you own, in one place.

Miniphant sits on top of [herdr](https://github.com/herdrdev/herdr). herdr keeps
agent terminals alive; Miniphant adds a hub per machine, bots you chat with
(answered by the harness or model you choose) with memory, routines, apps and
approvals, and native clients for macOS and Android.

Status: early, and not yet used day to day by anyone. The hub, the CLI and
both apps do what is described here. Voice calls have only run against a
scripted provider, never a real one or a real microphone. See
[docs/design.md](docs/design.md).

## Build and run

```sh
cargo build
cargo run -p mphantd                       # hub, next to a running herdr server
cargo run -p mphantd -- pair laptop        # prints a pairing link and its QR code
cargo run -p mphant -- login <link>        # on that device
cargo run -p mphant -- sessions --watch    # follow sessions
cargo run -p mphant -- inbox               # sessions waiting for an answer
cargo run -p mphant -- keys w1:p2 1 enter  # answer one
cargo run -p mphant -- prompt w1:p2 run the tests
```

Requires herdr 0.9.5 or later. `cargo test` runs the hub against a scripted
herdr, a scripted harness and a scripted model provider.

### Apps

```sh
cd macos && ./build-app.sh && open build/Miniphant.app   # Apple silicon, Swift 6

cd android && export JAVA_HOME=<a JDK 21>
./build-rust.sh && ./gradlew assembleDebug               # needs the Android SDK and NDK, cargo-ndk
```

Pair either with the link or QR code from `mphd pair <name> --addr host:port`.
Both show sessions (a live terminal on the Mac for local ones), bot chats,
routines, and an inbox of waiting sessions and approvals, and notify for
approvals, replies and notices. Neither is signed or published yet.

## Bots

A bot is a named assistant you talk to in a chat. Miniphant keeps its
instructions, memory, routines and conversation; what answers is an engine
you choose per bot and can change later:

| Engine | What it is | Can do |
| --- | --- | --- |
| A harness: `opencode`, `codex`, `claude`, `gemini`, `omp`, `hermes` | The coding agent you already use, with its own sign-in and model settings. Miniphant talks to it over the [Agent Client Protocol](https://agentclientprotocol.com). | Whatever the harness can: shell, files, its own tools. Its permission requests come to you as approvals. |
| A provider: `openai`, `anthropic`, `google`, `xai`, `openrouter`, `groq`, `ollama` | A model called directly through its OpenAI-compatible API, with a key from the vault. | Only what Miniphant hands it: apps, memory, notifications, routines, and looking at coding sessions. No shell. |

```sh
mph bot new mail opencode --title "Mail bot" --instructions mail.md
mph bot new pal openai --model gpt-5      # after: mphd vault set openai
mph chat pal What is on my calendar today?
mph chat pal                              # read the conversation back
mph bot stop pal                          # interrupt it
mph bot reset pal                         # start the conversation over
mph bots
```

The same conversation shows on every device, including what the bot did and
what waits for your approval. The engine starts when you say something and is
stopped after 15 idle minutes; the conversation continues where it was.

A bot is a directory of plain files on the hub's machine,
`~/.mphant/bots/<name>/`:

| File | Written by | Purpose |
| --- | --- | --- |
| `bot.toml` | you | Title, engine, model, working directory. |
| `BOT.md` | you | Role and instructions. |
| `MEMORY.md` | the bot | Lasting facts it learned. They survive `bot reset`. |
| `chat.jsonl` | Miniphant | The conversation. |

`~/.mphant/USER.md` holds facts about you that every bot is told. For a
harness or provider not in the table, set `command = ["my-agent", "acp"]` or
`base_url = "https://…/v1"` (with `key = "<vault name>"`) in `bot.toml`. A
provider must be reached over HTTPS unless it runs on the hub's machine.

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

### Apps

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

The hub listens on `127.0.0.1:4747`. To reach it from other devices, set
`MPHANT_LISTEN` (for example to a Tailscale address) and pair with
`mphd pair <name> --addr host:port` so the link carries an address the
device can reach.

## Layout

| Path | Role |
| --- | --- |
| `crates/mphantd` | The hub daemon. |
| `crates/mphant` | Command line client. |
| `crates/mphant-client` | Client core: pinned TLS connection, reconnection. |
| `crates/mphant-ffi` | Swift and Kotlin bindings for the client core (UniFFI). |
| `crates/mphant-protocol` | Wire types shared by all of the above. |
| `macos` | The macOS app (Swift, embedded Ghostty terminal). |
| `android` | The Android app (Kotlin, Jetpack Compose). |

## License

Apache-2.0
