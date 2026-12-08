# Miniphant

Personal assistants and coding agents, on every machine you own, in one place.

Miniphant sits on top of [herdr](https://github.com/herdrdev/herdr). herdr keeps
agent terminals alive; Miniphant adds a hub per machine, named bots with memory
and routines, an approval inbox, and native clients for macOS and Android.

Status: early. The hub serves one machine's sessions to paired devices, and the
CLI can watch them, read their terminals, and answer them. See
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
herdr.

## Bots

A bot is a named agent that keeps its instructions and memory whichever
harness runs it. Its definition is a directory of plain files on the hub's
machine, `~/.mphant/bots/<name>/`:

| File | Written by | Purpose |
| --- | --- | --- |
| `bot.toml` | you | Title, harness, working directory. |
| `BOT.md` | you | Role and instructions. |
| `MEMORY.md` | the bot | Lasting facts it learned. |
| `AGENTS.md` | Miniphant | Generated on every start from the files above and `~/.mphant/USER.md`. |

```sh
mphant bot new mail codex --title "Mail bot" --instructions mail.md
mphant bot start mail      # opens a herdr workspace and starts the harness
mphant bots
mphant notices             # follow what bots tell you
```

Starting a bot opens a herdr workspace in its working directory, launches the
harness, and tells it to read `AGENTS.md`. That works with every harness herdr
can start, without per-harness configuration. A bot has one session; starting
a running bot does nothing.

Inside its session a bot can run `mphant` as itself: `mphant notify` reaches
your devices, and `mphant sessions`, `read` and `prompt` let it work with the
other agents on the machine.

### Routines

A routine is work a bot starts by itself. It says what to do and when: at a
time of day (optionally only on some weekdays) or on an interval.

```sh
mphant routine add mail brief --at 08:00 --days mon,tue,wed,thu,fri Summarize my inbox
mphant routine add mail watch --every 30m --report Check for mail from the landlord
mphant routines
mphant routine remove mail watch
```

When a routine is due the hub starts the bot if needed and gives it the
instruction. `--report` tells the bot to change nothing and only notify you.
`--until YYYY-MM-DD` ends a routine. A time of day that passed while the hub
was off is caught up the same day. Bots can add routines for themselves, so
"do this every Monday" in a conversation is enough.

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
mphantd vault set mail         # reads the secret from the terminal or stdin
mphant apps
mphant app tools mail
mphant app call mail search '{"query": "from:landlord"}'
```

Secrets live in the macOS Keychain, or with `MPHANT_VAULT=file` in an
owner-only file in the hub's directory (the default on other systems).

Before the hub makes a call it decides who has to agree:

| Call | What happens |
| --- | --- |
| Pays, buys or transfers | Refused. The bot is told to hand it to you. No setting changes this. |
| Sends, shares, posts, publishes, deletes, or the tool declares itself destructive | Waits until you allow or deny it on one of your devices (15 minutes at most). |
| Anything else | Runs at once. |

`mphant approvals` lists what is waiting with the exact arguments, and
`mphant approve <id>` or `mphant deny <id>` answers. Bots cannot answer.

## Security

- **Encryption**: every connection is TLS 1.3. The hub creates a self-signed
  certificate on first use.
- **Pinning**: a pairing link carries the SHA-256 of that certificate, and the
  client accepts no other. There is no certificate authority to trust or to
  compromise.
- **Devices**: `mphantd pair <name>` prints a pairing link once, as text and as
  a QR code. The hub keeps only the SHA-256 of its secret. `mphantd devices`
  lists devices and `mphantd revoke <name>` removes one and closes its open
  connections within a second.
- **Least privilege**: `mphantd pair <name> --read-only` creates a device that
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
`mphantd pair <name> --addr host:port` so the link carries an address the
device can reach.

## Layout

| Crate | Role |
| --- | --- |
| `mphantd` | The hub daemon. |
| `mphant` | Command line client. |
| `mphant-client` | Client core: pinned TLS connection, reconnection. |
| `mphant-ffi` | Swift and Kotlin bindings for the client core (UniFFI). |
| `mphant-protocol` | Wire types shared by all of the above. |

## License

Apache-2.0
