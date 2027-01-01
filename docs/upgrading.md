# Coming from an earlier version

## What to update first

Whatever you like. From 0.1.9 on, the phone, the computer it connects to and `mph` need
not have the same version: Google Play may bring the phone a new one while the computer
keeps its own, or the other way round. Each release is tried with all of these versions
before it goes out.

- **The phone is newer than the computer**: everything the computer's version can do works
  from the phone. What it cannot do yet, the phone leaves out, or says that Miniphant is to
  be updated on that computer. Run the installer there again, `brew upgrade`, or take the
  update the Mac app offers.
- **The phone is older than the computer**: it goes on as before, without what is new.
  Update the app on the phone to get that.
- **While a computer is updated**, its sessions go on. The phone and the other computers
  connect again by themselves, and what you wrote to an agent meanwhile is sent then. It is
  the same if you go back to an older version, down to 0.1.9.

The same holds between two computers. This needs at least the version named, both on the
computer where the session runs and on the device you use:

| | From |
| --- | --- |
| Pinning a session | 0.1.11 |
| A working tree of its own for a session, finding a conversation by what was said in it, the agents an agent started, `@session:3`, what may be wrong with a machine | 0.1.12 |
| Your devices knowing each other | 0.1.13 |
| A session that keeps its number when you open it again | 0.1.13, once the computer was restarted after its update |
| Finding any folder by its name for a new session, choosing when the computer stays awake | 0.1.15 |
| The steps for using the computer from anywhere saying that a phone came that way | 0.1.16, on the computer |
| Sessions that come back after a restart of the computer | 0.1.20, on the computer |
| The pages that agents serve, and HTML files as pages | 0.1.21 |

A phone or computer with 0.1.12 or earlier that you let in with a code of a newer one gets
that one computer. Update it first, or use a code of each of your other computers too.

A phone or computer with 0.1.18 or earlier does not find a Mac over SSH where the app of
0.1.19 or later runs. Update it first, or let it in with a code.

Anything before 0.1.9 is updated on both ends, as said below.

## From 0.1.8 to 0.1.18, on a Mac

Update as usual, then quit Miniphant and open it again. The Mac app has another name for
macOS from 0.1.19 on, `dev.miniphant.Miniphant`: the earlier one ended in `.app`, so macOS
took three of its folders for applications, and the Finder did not open the one with the
logs. The first start brings everything over in about a second: logins, settings, the hub,
the links to `mph`. Your sessions go on, and no phone and no computer has to be connected
again.

What macOS asks once more, as it asks every new app:

| It asks | When | Answer |
| --- | --- | --- |
| Allow "mphd" to find devices on local networks? | **Find devices nearby** is on | Allow |
| "Miniphant" Notifications | You had turned notifications on | Allow |

It may ask once more for a folder such as Documents too, if a session works in one, and
say that Miniphant added an item that can run in the background: that is the hub, as before.

- **A link of your own** to `~/Library/Application Support/dev.miniphant.app/bin` has to
  lead to `~/Library/Application Support/dev.miniphant.Miniphant/bin` now. Those that the
  app made in `/usr/local/bin` or `~/.local/bin` do so already.
- **Sessions from before the update** still look for `mph` at the old place. While one of
  them runs, a link stays there. It goes with the first start after they have ended.
- **"Quit the Miniphant that is still open"**: do that, and open the new one again.
  Nothing was moved yet.
- **"Make some room on the disk or restart this Mac"**: nothing is lost, and the hub runs as
  before. The next start finishes the update.
- **An older version opened again** changes nothing of this. If it runs agents on this Mac
  too, the new one asks you to **Connect again** to this Mac, once.

## From 0.1.15

Update as usual.

## From 0.1.13 or 0.1.14

Update as usual. There are two keyboards now, and you keep Vim's. The [standard
one](keys.md#the-standard-keyboard), where letters are always text, is in Settings › Keys,
or *Change keyboard* in the list of all commands. If your configuration file says
`vim = false`, you have the standard one from the start, and are told so once: Space opens
no menu any more, and `Esc` stops the agent or does nothing.

## From 0.1.9 to 0.1.12

Update as usual.

### What to do then

**Have your devices know each other**: let each phone and each other computer in once more,
with a code, and say **It is mine** when you are asked. From then on a machine or a device
that you add on one is on all of them, and one you remove is gone from all
([install.md](install.md#your-devices)). Until then everything works as before, one by one.

### What is different

- **Keys**: what is about a session is after `<leader>b` now, `<leader>bd` ends one and
  `<leader>bu` brings it back. The keys of before go on, and the status line says the new
  one ([keys.md](keys.md#keys-of-before)). `Esc` in Normal mode stops no agent any more:
  `<C-c>` does.
- **The look**: the app no longer reads what Ghostty is set to. If it wore that, it has
  written it into your configuration once, and looks as before. `:Import` brings it over
  again, or from another terminal ([keys.md](keys.md#importing-from-another-terminal)).
- **A session's number** counts over all machines in the desktop apps.

## From 0.1.7 or 0.1.8

Machines and devices now connect over TCP: on the same network by themselves,
from anywhere else with Tailscale on at both ends ([reach.md](reach.md)). In
0.1.7 and 0.1.8 they went through iroh and its relays.

### What to do then

1. **Update both ends**: the hub on every machine, and every app. An old one and
   a new one do not find each other. On the machine itself, and over SSH, they do.
2. **Install Tailscale** where you connect from another network, on the hub's
   machine and on the device, before the next step.
3. **Connect each device once on the same network.** There it learns the
   machine's name and its address on Tailscale.

**Who stays paired**: a device that reaches the machine at an address it already
knows. That is most of them, once they are on the same network. Its key, its
secret and the machine's port stay the same.

**Who has to pair again**, with a new code: a device that knows no address of the
machine, or whose machine got another one meanwhile. Codes and links that 0.1.7
or 0.1.8 made do not work. An Android phone with 0.1.7 has to be paired again in
any case, as that app has to be uninstalled first
([install.md](install.md#on-android)).

### What is gone

- `mphd relay` and the choice of a relay in the settings. `mphd reach` shows where
  the machine is found. If you ran a relay of your own, you can switch it off.
- In `~/.mphant`: `peer-key`, `relay.toml`, `relay-state` and `device-locks`.
  Nothing reads them, and you may delete them. Keep `peer-port` and
  `device-key`.

## From 0.1.6 or earlier

Up to 0.1.6, Miniphant was a home for bots, with coding sessions from herdr
beside them. Since 0.1.7 it is an environment for coding agents, worked from
the keyboard, that keeps its own terminals.

### What to do

1. **Update everything together**: the hub on every machine, and every app.
   They speak protocol 17 and nothing older. An app that meets an older hub
   says that Miniphant must be updated there; an older app cannot read a new
   hub.
2. **Connect phones and other computers once more**, with a new code: press
   Space, `m`, `d` on the computer, or run `mphd pair` on a server, and scan it
   ([install.md](install.md#connecting)). Machines find each other in a new way,
   and a login from before says so. The app and `mph` on the hub's own machine
   stay connected. You give the hub no address any more: it finds its own, that
   on Tailscale too, and has a port for other machines ([reach.md](reach.md)).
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
   `mphd relay` is gone. `install.sh` has no `--vault` and no `--listen` any
   more and stops when given one.
6. **If you deployed a relay**, delete the Worker at Cloudflare: nothing uses
   it.

### What is new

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

### What went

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
