# Installing Miniphant

This page takes you from nothing to a bot answering on your phone. It
covers which machine gets what, the one-command installer, Homebrew, the
first launch of the unsigned Mac app, pairing, and the relay for a phone
that cannot reach your machine directly.

The releases so far are pre-releases: early, and not yet used day to day.

## Which machine gets what

Miniphant has two parts.

- **The hub** (`mphd`, with the command line `mph`) runs on the machine
  where your coding agents run: it starts the bots, watches the agent
  sessions in [herdr](https://github.com/herdrdev/herdr) and keeps
  everything in `~/.mphant`. It runs on macOS (Apple silicon) and Linux
  (x86_64, arm64). Install one on every machine whose bots and sessions you
  want to reach.
- **The apps** are windows onto hubs: the Mac app, the Linux app and the
  Android app. An app can be paired with several hubs. A phone, or a laptop
  you only look from, gets just the app.

The Mac app carries a hub of its own and offers to run it, so on a Mac the
app alone is enough. The Linux app does not: install the hub beside it.

| Machine | Install |
| --- | --- |
| The Mac you code on | The app (it runs the hub), or both with the installer |
| A Linux desktop you code on | The hub and the Flatpak app, with the installer |
| A server or a headless Mac | The hub alone: the installer with `--no-app`, or Homebrew |
| An Android phone | The APK |

## On a Mac

Open Terminal and run:

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

It puts Miniphant.app in `/Applications` (in `~/Applications` if you
cannot write to `/Applications`) and `mphd` and `mph` in `~/.local/bin`.
Then open Miniphant, choose **Run the hub**, then **New bot**, pick an
engine you use, and say something. The app starts the hub at every login
from then on.

An app installed this way opens with a double click: macOS asks about
unsigned apps only when they come from a browser download.

Without a terminal, download `Miniphant-<version>.dmg` from the
[latest release](https://github.com/shohei81/miniphant/releases), open
it, drag Miniphant onto Applications, and see
[Opening the app the first time](#opening-the-mac-app-the-first-time).

The app needs Apple silicon and macOS 14 or later.

### With Homebrew

Homebrew 7 loads formulae and casks from other people's taps only once
you trust them, so trust the tap first:

```sh
brew trust --tap shohei81/tap
brew install --cask shohei81/tap/miniphant-app   # the app, with its hub
brew install shohei81/tap/miniphant              # or the hub alone, built from source
brew services start miniphant                    # run that hub at login
```

Homebrew marks the app as downloaded, so it needs the first-launch steps
below.

### Opening the Mac app the first time

The app is not signed by a known developer or notarized, so macOS will not
open a copy that came from a browser or Homebrew with a double click.
Once per installation:

- **macOS 15 and later:** open Miniphant; macOS says it cannot check it, so
  choose Done. Open System Settings › Privacy & Security, scroll to
  Security, choose **Open Anyway** next to "Miniphant was blocked", confirm
  with your password, and choose Open.
- **macOS 14:** Control-click (or right-click) Miniphant in Applications,
  choose **Open**, and choose Open again.

After each update the Keychain asks once for your login password for every
item the app keeps there ("Miniphant wants to use your confidential
information"); **Always Allow** answers it until the next update.
[packaging.md](packaging.md) explains why.

## On Linux

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

It puts `mphd` and `mph` in `~/.local/bin` and runs the hub as a systemd
user service. On a desktop with `flatpak` it also installs the app, whose
GNOME runtime comes from Flathub. Then open Miniphant and choose **Use the
hub on this computer**.

What it cannot do, it says:

- Without `flatpak` it skips the app; install flatpak
  (`sudo apt install flatpak`, `sudo dnf install flatpak`) and run it again.
- The releases have a Flatpak for arm64 and, from 0.1.3, for x86_64. For
  0.1.2 and earlier on x86_64, build it from source
  ([packaging.md](packaging.md#the-linux-app)).
- Without a systemd user session (a container, some WSL setups) run it with
  `--no-service` and start `mphd` yourself.

The hub starts when you log in. For it to run while you are logged out:
`loginctl enable-linger $USER`.

## On Android

Download the APK on the phone and open it:
[Miniphant-0.1.5-debug-signed.apk](https://github.com/shohei81/miniphant/releases/download/v0.1.5/Miniphant-0.1.5-debug-signed.apk)
(the [landing page](https://shohei81.github.io/miniphant/#download) has a
QR code for it). Android asks you to allow installing apps from your
browser; allow it for this install. It needs Android 8 or later.

The APK is signed with a debug key. A properly signed version will not be
able to replace it: you will uninstall it first, which drops its pairings.

## The installer's options

Pass options after `sh -s --`, e.g.
`curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh -s -- --no-app`,
or set the variable beside each.

| Option | Variable | Default |
| --- | --- | --- |
| `--version v0.1.5` | `MINIPHANT_VERSION` | The latest release, or the newest pre-release while there is no release |
| `--app`, `--no-app` | `MINIPHANT_APP=yes\|no` | Yes on a Mac and on a Linux desktop |
| `--app-dir DIR` | `MINIPHANT_APP_DIR` | `/Applications`, or `~/Applications` |
| `--bin DIR` | `MINIPHANT_BIN` | `~/.local/bin` |
| `--service`, `--no-service` | `MINIPHANT_SERVICE=yes\|no` | Yes on Linux; on a Mac only without the app, which runs the hub itself |
| `--listen ADDR` | `MINIPHANT_LISTEN` | `127.0.0.1:4747`, this machine only |
| `--vault KIND` | `MINIPHANT_VAULT` | `keychain` on a Mac (or `file`); `file` on Linux (or `secret-service`, the desktop's keyring) |

Every download is checked against the release's `SHA256SUMS`, nothing runs
as root, and running the installer again updates what it installed. The
service is a launch agent `dev.miniphant.hub` on a Mac (log in
`~/Library/Logs/Miniphant`) and `~/.config/systemd/user/mphd.service` on
Linux. The script is [packaging/install.sh](../packaging/install.sh); read
it before you pipe it into a shell if you like.

## Pairing

A device talks to a hub only after pairing: the hub makes a one-time link
(also shown as a QR code) holding its address and its certificate's
fingerprint, and the device keeps it. Treat a link like an SSH key.

**The Mac app and its own hub** pair by themselves when you choose Run the
hub.

**A phone with the Mac app's hub:**

1. On the Mac, open Settings › Devices › **Pair a phone**. It shows a QR
   code and says whether the phone can reach this Mac (below).
2. On the phone, open Miniphant, choose **Pair a machine**, then **Scan QR
   code** and point the camera at the Mac's screen. Confirm with **Pair**.

**Any device with a hub in a terminal:**

1. On the hub's machine, make a link named after the device:

   ```sh
   mphd pair phone --addr 100.64.0.7:4747   # the address the device reaches the hub at
   ```

   It prints the link and its QR code.
2. On the device: the phone scans the QR code or takes the pasted link
   (Pair a machine); the Mac and Linux apps take it in **Add machine**;
   another terminal runs `mph login <link>`, then `mph status` to see that
   it reaches the hub and what waits there.

`mphd devices` lists what is paired and when each device was last
connected, `mphd rename <name> <new-name>` renames one, and
`mphd revoke <name>` ends one device's access. On a Mac whose app runs the
hub, Settings › Devices does the same.

### Reaching the hub

By default the hub listens on `127.0.0.1:4747`, which only its own machine
can reach. For a phone or another computer, either:

- **Tailscale** (the simple way): put both on your
  [tailnet](https://tailscale.com) and have the hub listen on its Tailscale
  address. In the Mac app: Settings › General › Address. Elsewhere: run the
  installer again with `--listen 100.64.0.7:4747` (your machine's
  `tailscale ip -4`), then pair with that address; or
- **a relay** of your own, next.

## A relay of your own

When the phone cannot reach the hub (no Tailscale, no open port), both can
connect out to a small Cloudflare Worker you deploy on your own
`workers.dev` address. The device's TLS session, pinned to the hub, runs
through it unchanged: the relay cannot read or change anything.
[docs/relay.md](relay.md) has the design.

You need a free Cloudflare account, Node.js 20 or later, `mphd` on the
command line (the Mac app installs it from Settings › General) and a clone
of this repository.

1. Log in to Cloudflare once:

   ```sh
   git clone https://github.com/shohei81/miniphant && cd miniphant/relay
   npm ci
   npx wrangler login
   ```

   A new account picks its `workers.dev` subdomain at the first deploy.
2. Deploy. On the hub's machine, `./deploy.sh` alone serves this hub; for
   several hubs, give each one's `mphd relay id`:

   ```sh
   ./deploy.sh                      # or: ./deploy.sh <hub id> <hub id> ...
   ```

   It prints the relay's host, e.g. `miniphant-relay.you.workers.dev`.
3. On each hub's machine, point the hub at it and check that it registered:

   ```sh
   mphd relay miniphant-relay.you.workers.dev   # in the Mac app: Settings › This Mac › Relay
   mphd relay status
   ```

4. Pair as above. Links name the relay from now on; a device tries the
   hub's address first and the relay 1.5 s later. Devices paired before
   learn the relay the next time they connect directly.

To serve another hub later, run `./deploy.sh` again with every id.
`mphd relay off` takes a hub off the relay. [relay/README.md](../relay/README.md)
says more, including how to try the relay on your own machine first.

## Checking the engines

`mphd doctor` tells which engines could answer on this machine and how to
fix the others: for each harness whether its program is on `PATH` (with its
version, except for Grok Build and Hermes, whose `--version` may do more
than print it), and for each model provider and remote agent whether its
key is in the hub's vault, stored with `mphd vault set <engine>`. It says
only present or absent, never any part of a key, and notes a key found in
the environment, such as `OPENAI_API_KEY`, which the hub does not read.
It writes nothing itself, not even `~/.mphant`; a harness asked for its
version may set up its own cache directories, as OpenCode does.

A harness that is found can still come with warnings, each with its fix:

- **Grok Build without herdr's hook.** herdr's hook is the
  `herdr-agent-state.sh` script in Grok's `hooks` directory, registered for
  the start of a session in `hooks/herdr.json`; without it herdr cannot tell
  the Grok session in a pane. Grok's directory is `GROK_CONFIG_DIR`, else
  `GROK_HOME`, else `~/.grok`. The fix is `herdr integration install grok`.
- **A hub service that would not find it.** It checks the `PATH` of the
  terminal you run it in, then reads the hub services installed for you:
  the installer's launch agent `dev.miniphant.hub`, the Mac app's
  `dev.miniphant.app.hub` (in `~/Library/LaunchAgents`, or in the app's
  support directory when the hub does not start at login) and the systemd
  user unit `mphd.service` with its drop-ins. A harness on your shell's
  `PATH` but not on the one a service sets, or missing from the manager's
  default when the service sets none, is warned about with how to fix it:
  for the Mac app, put the directory on `PATH` in your login shell's
  profile and restart the app and its hub; for the installer's launch
  agent, add it to `EnvironmentVariables` and `launchctl bootout` and
  `bootstrap` it; for systemd, add an `Environment=` line under
  `[Service]` and `systemctl --user daemon-reload` and `restart`.

After the engines it lists the hub services found and the `PATH` each
starts the hub with. With none found it says so: a hub started another way
may run with another `PATH`, so a program found here may still be missing
for the hub.

Last come the relay and remote MCP ([remote-mcp.md](remote-mcp.md)), from
the files in the hub's home only; the relay itself is not asked. It names
the relay (`mphd relay <host>`) and whether the hub last said it is
registered there, whether remote MCP through the relay is on, and the
clients that may call a bot's tools, each with its kind (`token` or
`oauth`) and bot. It warns, each time with the fix:

- **A relay the hub is not registered at:** the hub has not reported on it
  (is it running?), or it is waiting, with the reason it gave.
- **Remote MCP on, but useless:** the relay did not say when the hub
  registered that it is one you deployed yourself, so it carries no MCP; or
  no client has a token or an OAuth registration.
- **A client whose bot no longer exists.** `mph bot remove` revokes a
  bot's clients, so this is a bot whose directory was deleted by hand. The
  hub refuses its calls, and a bot made again under that name refuses it
  too, since a client is bound to the bot it was made for, not its name.
  The warning gives the same fix as the hub's log, both ways out: if the
  bot is not coming back, remove the client (`mphd mcp token revoke
  <client>`); to bring the bot back, make the bot again, then make the
  client again (`mphd mcp token revoke <client>`, then `mphd mcp token new
  …` with its tools, or the same for `oauth`) and give the agent the new
  token or client id.
- **A client the hub refuses** although its bot exists: the bot was
  deleted by hand and made again, or the client is from Miniphant 0.1.3 or
  earlier and not provably for this bot. The warning gives the hub's reason
  and the exact commands that make the client again (revoke, then `new`
  with its tools, and for OAuth its redirect URIs and `--secret`), built by
  the same code as those in the hub's log line refusing it; give the
  agent the new token or client id. `mphd doctor --json` marks such clients
  with `refused`, the reason, in `remote.clients` (null
  when the hub accepts it).
- **A file that cannot be read:** `relay.toml`, `mcp-clients.json` or
  `mcp-oauth.json`.

`mphd doctor --json` gives the same as JSON: `home`, `engines` (each with
`ok`, its `problem` and `hint`, and its `warnings`, each a `problem` and a
`hint`), `services` (each hub service found, with the `PATH` it sets or
why it could not be read) and `remote` (`relay`, `registered`, which is
null when the hub has not reported on the relay, `mcp`, `clients`, each a
`name`, `bot` and `kind`, and `warnings`).

## Updating and removing

Run the installer again, or `brew upgrade`, to update. The Mac app also
checks GitHub once a day and offers newer releases.

- **Mac app:** Settings › General › Uninstall stops its hub and removes the
  launch agent; then move Miniphant to the Bin.
- **Installer's hub on a Mac:**
  `launchctl bootout gui/$(id -u)/dev.miniphant.hub`, then delete
  `~/Library/LaunchAgents/dev.miniphant.hub.plist` and `~/.local/bin/mphd`
  and `mph`.
- **Linux:** `systemctl --user disable --now mphd.service`, delete the unit
  and the two programs, and `flatpak uninstall --user dev.miniphant.Miniphant`.

Your bots and their conversations stay in `~/.mphant` until you delete it.
