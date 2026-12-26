# Coming from 0.1.6 or earlier

Up to 0.1.6, Miniphant was a home for bots, with coding sessions from herdr
beside them. Since 0.1.7 it is an environment for coding agents, worked from
the keyboard, that keeps its own terminals.

## What to do

1. **Update everything together**: the hub on every machine, and every app.
   They speak protocol 17 and nothing older. An app that meets an older hub
   says that Miniphant must be updated there; an older app cannot read a new
   hub.
2. **Connect phones and other computers once more**, with a new code: press
   Space, `m`, `d` on the computer, or run `mphd pair` on a server, and scan it
   ([install.md](install.md#connecting)). Machines find each other in a new way,
   and a login from before says so. The app and `mph` on the hub's own machine
   stay connected. Tailscale, an open port or an address for the hub is not
   needed any more; the hub now listens on its own machine only.
3. **Start your agents in Miniphant.** Sessions that run in herdr are not
   shown any more. They are not touched either: herdr goes on, and you can
   finish work there. An agent's own resume command (`claude --resume`,
   `codex resume`, `omp --resume`) opens an earlier conversation in a new
   session.
4. **Run the installer again on Linux**, rather than only replacing the
   programs: it writes the systemd unit anew, with `KillMode=process`, which
   lets sessions outlive a restart of the hub.
5. **Scripts**: sessions are numbers now (`3`, not `w1:p2`), and the JSON of
   `mph` has changed with them; `mph --help` has the shapes.
   `mphd pair` takes no name and no `--addr`, and waits until a device joined;
   `mphd relay id` is gone. `install.sh` has no `--vault` and no `--listen` any
   more and stops when given one.
6. **If you deployed a relay**, delete the Worker at Cloudflare: nothing uses
   it. A hub that had one now uses the public relays of iroh's makers. To use
   one of your own, or none, see [relay.md](relay.md).

## What is new

- **Agents open as conversations** with one text field for all of them, with
  Vim's modes, the agent's own commands after `/` and files after `@`. The real
  terminal is one key away, and opens by itself for what only it can show.
- **Windows, tabs and keys** as in Vim, the same on Mac and Linux, in your
  terminal's colours. Every command has a name to bind ([keys.md](keys.md)).
- **What an agent did** folds into a line and opens step by step, with the
  output. Execution (`Space a x`, or a session's menu on the phone) shows all of
  it.
- **Questions** show the command they are about and what each answer means, and
  take your own words. You can answer them from the phone's first page and from
  a notification.
- **Connecting takes a scan.** One code brings the phone this machine and, when
  you say yes, your others. Computers are added from a list of those nearby and
  the hosts of `~/.ssh/config`. A phone can also connect over SSH
  ([install.md](install.md#connecting)).
- **The phone apps can be locked** with a face, a fingerprint or the passcode,
  and can keep what agents ask out of notifications.

## What went

Conversations with bots and everything made for them: engines and model
providers, roles, routines, connectors and their sign-ins, approvals, the
vault, voice calls, the bot's browser, skills, memory and notes, archives,
and MCP for remote agents. The commands for them are gone from `mph` and
`mphd`.

**Their data stays on disk**, unread and unchanged, in `~/.mphant`: `bots/`
with every conversation (`chat.jsonl`), instructions (`BOT.md`) and memory
(`MEMORY.md`), and beside it `USER.md`, `skills/`, `routines` inside each
bot, and the files that configured connectors, voice and remote MCP. Secrets
stay where they were, in the macOS Keychain, the desktop's keyring or the
vault file in `~/.mphant`. Nothing deletes them; you can, once you have taken
out what you want to keep. Tokens given to other services are best revoked
there.

The logins of your bots (devices named `bot:…`) no longer open the hub: it
refuses them, leaves them out of `mphd devices`, and removes them from
`devices.json` the next time you pair, rename or revoke a device.
