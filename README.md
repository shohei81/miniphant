<p align="center"><img src="design/icon/rounded.png" width="112" alt="Miniphant icon: a small elephant"></p>

<h1 align="center">Miniphant</h1>

<p align="center">
Coding agents, worked with the keys of Vim, on every machine you own.
</p>

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/split-dark.webp">
<img src="docs/images/split-light.webp" width="900" alt="The Mac app: sessions of two machines in the sidebar, a conversation with Claude Code, the changes it made beside it, and a shell below those">
</picture>
</p>

Miniphant is a place to run coding agents for people whose hands know Vim.
Claude Code, Codex, omp, OpenCode and others run in windows and tabs beside
your shells; splitting, moving, finding a session, starting an agent, reading
a diff and answering a question each take a few keys and never the mouse.

- **One way to write to all of them.** Agents open as conversations with one
  text field, the same for each: Vim's Normal and Visual mode, the agent's own
  commands after `/`, files after `@`.
- **The agents stay themselves.** Each runs in its own interface, in a real
  terminal, one key away. What only it can show, such as its model picker,
  appears live over the conversation.
- **They go on without you.** A small hub on each machine keeps the
  terminals. Close the app, update it, restart the hub: nothing stops.
- **Every machine in one window.** The sidebar lists the sessions of all of
  them, with what works, what is done and what waits for you.
- **The same sessions on your phone**: read them as a conversation, answer
  questions, start new ones.

There is no Miniphant server and no account. One scan connects a phone, and
nobody in between can read what passes.

Coming from 0.1.6 or earlier? That was another product: read
[what changed and what to do](docs/upgrading.md).

## A tour by keyboard

Space is the leader. Press it and wait, and a panel shows what can follow. The
status line always has the keys that count now, and `:` finds every command, by
Vim's names too.

**Start.** `Space a n` asks for a folder. Type a few letters of its name
(folders you used last come first, and those `zoxide` and `ghq` know are there
too) or a path, completed with `Tab`. `Enter` starts what that folder ran last;
`Ctrl-a` chooses another agent, `Ctrl-o` its model, `Ctrl-e` the effort.
`Ctrl-v` starts it beside the current window, `Ctrl-x` below.

**Change your mind.** `Space a m`, or the names below the text field, lists the
models and efforts of an agent that runs. `Ctrl-a` in that list hands the work
to another agent, which gets the conversation to read.

A session is a conversation with a text field below it. What the agent writes
appears in it as it is written.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/conversation-dark.webp">
<img src="docs/images/conversation-light.webp" width="760" alt="A conversation: your message, the agent's steps with one opened to show a test run, its reply with a formula and a table, and the text field with a draft">
</picture>
</p>

**Talk to it.** Write, press `Enter`. `/` offers the agent's own commands and
`@` files. Press `Esc` and you are in Normal mode: `dw`, `ci"` and `u` edit
your draft, `Ctrl-l` goes to the window on the right, and `Ctrl-c` stops the
agent. When it asks something, the question takes the field's place, with the
command it is about, and `1` answers it.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/commands-dark.webp">
<img src="docs/images/commands-light.webp" width="760" alt="/m in the text field lists the matching commands of the agent, here Claude Code, with what each does">
</picture>
</p>

What only the agent can show, such as its settings or the picker of `/model`,
opens over the conversation as its real terminal.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/popup-dark.webp">
<img src="docs/images/popup-light.webp" width="760" alt="The model picker of Claude Code, in its own terminal, over the conversation">
</picture>
</p>

**Read.** Replies come with Markdown, formulas and pictures drawn, and finished
steps folded into a line. `Ctrl-d` and `/` scroll and search from the field.
`Ctrl-k` goes up to the messages: `{` and `}` move from one of yours to the
next, `y` copies one, `Enter` opens the steps and then what went into a step
and came out, and `i` goes back down. `Space a x` shows Execution, everything
the agent did in the session. `Space a c` turns the conversation into the
agent's terminal, and back.

**Check.** `Space g d` shows what changed, `]c` the next hunk, `gf` opens the
file, `q` goes back a step. `Space f f` finds a file, `Space f g` text
in all of them. There is no staging and no editor: tell the agent, or open
yours in a shell.

**A shell.** `Space t t` opens one in the same folder. `Esc` at its prompt
lets you walk through the output with Vim's motions and copy; `i` goes back.
`Ctrl-\ Ctrl-n` leads out of any program.

**Come back.** `Space a a` goes to the next session that waits for you,
`Space f b` finds any session on any machine, `Ctrl-o` goes back to where you
were, and `Ctrl-w v` with `Enter` puts the last two side by side. `H` and `L` go
through the tabs and `Space Tab Tab` makes a new one.

**Close without a second thought.** `:q` closes a window and its session goes on.
`Space b d` ends a session, `Space b u` opens it again where it stood, with its
conversation, its model and what you had not sent.
`Space f r` finds every earlier conversation of your agents, those from outside
Miniphant too.

All keys are in [docs/keys.md](docs/keys.md), and `Space ?` shows them in the
app. The mouse works too, but nothing needs it.

## Install

The hub runs where your coding agents run; the apps are windows onto it. The
Mac app carries a hub and runs it, so on a Mac the app is enough.

**Mac** (Apple silicon, macOS 14 or later) **or Linux** (x86_64, arm64):

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

It checks every download against the release's checksums and installs, for
your user, `mphd` (the hub) and `mph` (the command line) and, on a desktop,
the app: Miniphant.app on a Mac, a Flatpak on Linux. Then open Miniphant: on a
Mac turn on **Run agents on this Mac**, on Linux **Run agents on this computer**.

**Homebrew:**

```sh
brew trust --tap shohei81/tap                     # Homebrew 7 loads other taps once trusted
brew install --cask shohei81/tap/miniphant-app    # the app, with its hub
brew install shohei81/tap/miniphant               # or the hub alone, built from source
```

**By hand:** `Miniphant-<version>.dmg` from the
[Releases page](https://github.com/shohei81/miniphant/releases). It is not
signed by a known developer yet, so macOS refuses it the first time: choose
Open Anyway in System Settings › Privacy & Security.

**Android** (8 or later): open the
[APK](https://github.com/shohei81/miniphant/releases/download/v0.1.12/Miniphant-0.1.12.apk)
on the phone and allow your browser to install it.

[docs/install.md](docs/install.md) goes step by step: servers without an app,
the installer's options, connecting, updating and removing.

### Add a phone

1. Press `Space m d` on the computer: a code appears. On a server,
   `mphd pair` shows one.
2. Scan it, in Miniphant or with the phone's camera.
3. The computer says who came. If you have other machines, `Enter` gives the
   phone those too, `Esc` does not.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/connect-dark.webp">
<img src="docs/images/connect-light.webp" width="760" alt="The code to scan, which works once and for 10 minutes, with a choice whether the device may type or only watch, and a button to copy a link for a computer">
</picture>
</p>

### Add a computer

1. Press `Space m a`: the list has the machines **nearby**, the hosts of your
   `~/.ssh/config`, and *Paste a link*.
2. Choose one with `Enter`. With one nearby, both screens show six digits; allow
   it there if they are the same.
3. Done: its sessions stand in the same sidebar.

On one network there is nothing to set up and no address to type. To reach your
machines **from anywhere else**, install [Tailscale](https://tailscale.com) on
them and on your phone and turn it on: the same code covers that, too, and
Miniphant needs no setting for it. Miniphant itself has no server and no
account. [docs/reach.md](docs/reach.md) says more, also what others on your
network can see.

**SSH** needs nobody else at all. A machine you can sign in to is reached through
that connection, from a computer with your own `ssh` and from the phone with
Connect over SSH, where it even gives you a terminal if there is no hub yet
([docs/install.md](docs/install.md#over-ssh)).

### Platforms

| Platform | App | Hub |
| --- | --- | --- |
| macOS 14 or later, Apple silicon | Miniphant.app, with an embedded Ghostty terminal | yes, run by the app |
| Linux, arm64 and x86_64 | GTK 4 and libadwaita, with a VTE terminal, as a Flatpak | yes, a systemd user service |
| Android 8 or later | Jetpack Compose | no |
| iOS | SwiftUI; [builds from source](ios/README.md) with Xcode, not distributed yet | no |
| Any terminal | `mph` | |

### Which agents

Anything that runs in a terminal, from a shell. These the hub can start and
recognise:

| | Starts in Vim mode | As a conversation |
| --- | --- | --- |
| Claude Code, Codex, omp, Antigravity | yes | yes |
| opencode, Grok Build | as you configured it | yes |
| pi | it has none | yes |
| Gemini CLI, GitHub Copilot, Cursor, Amp | as you configured it | no, as its terminal |

The agents' names and marks belong to their owners, who neither made nor
endorse Miniphant.

## Configuration

One file for both desktop apps, `~/.config/miniphant/config.toml`. All of it
is optional:

```toml
leader = "space"

[agents]
vim = true                # false: a plain text field, and agents as you configured them
view = "chat"             # or "terminal": open agents as their terminals

[appearance]
colors = "terminal"       # your Ghostty theme for the whole app, or "miniphant"
theme = "system"          # or "light", "dark"

[sound]
waiting = "~/sounds/request.mp3"
done = "~/sounds/done.mp3"

[keys.normal]
"<leader>wl" = "window.right"

[keys.terminal]           # also while you type, and in an editor
"cmd+l" = "window.right"
```

Every command has a name you can bind; [docs/keys.md](docs/keys.md) lists them
all. If you use Ghostty, the keys you gave its splits work in Miniphant from
the start, and so do its colours. The agents' own configuration is never
changed.

## On the phone

The phone apps are made for touch. The first page has what waits for you, with
its answers on it, then the sessions by machine. A session is its conversation;
its menu leads to its terminal, with a row for Esc, Tab, Ctrl and the arrows,
to its files and changes, and to **Execution**: every command the agent ran and
every file it touched, with the output. You write in a text field, with photos,
files, quick prompts and, after `/`, the agent's own commands. A question can
be answered from the notification too.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-sessions-dark.webp">
<img src="docs/images/phone-sessions-light.webp" width="195" alt="The first page: a command that waits for a yes or no, a question below it, then the sessions of a machine">
</picture>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-session-dark.webp">
<img src="docs/images/phone-session-light.webp" width="195" alt="A session: the conversation, with the agent's question and its answers at the end">
</picture>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-execution-dark.webp">
<img src="docs/images/phone-execution-light.webp" width="195" alt="Execution: the commands, searches and edits of an agent, one of them failed">
</picture>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-ssh-dark.webp">
<img src="docs/images/phone-ssh-light.webp" width="195" alt="Connect over SSH: host, user, and the phone's own key to add on the server">
</picture>
</p>

## The command line

`mph` does from any terminal, and from scripts, what the apps do:

```sh
mph login                             # once: the hub on this machine
mph login <link>                      # or another one, with a link from `mphd pair`
mph new claude ~/src/api --text "Fix the failing test"
mph agents                            # which agents there are, with their models
mph new codex . --model gpt-6-luna --effort high         # for this session only
mph history                           # what the agents kept of earlier conversations
mph history login page                # those in which that was said, and where
mph new --resume <id>                 # go on with one
mph new claude . --worktree           # in a working tree of its own, on a new branch
mph sessions --watch
mph attach 3                          # its terminal, here; Ctrl-\ Ctrl-n leaves it
mph inbox                             # what waits for an answer
mph keys 3 1                          # answer it
mph prompt 3 now run all tests
mph stop 3                            # stop what it does
mph subagents 3                       # the agents it started, and what each does
mph commands 3                        # what it offers under /
mph model 3                           # the model and effort it uses
mph model 3 gpt-6-sol --effort high   # go on with others
mph diff 3                            # what it changed, as a patch
mph close 3 --remove-worktree         # end it, and remove that tree if all is committed
mph notify "Build" "It is done"       # on every device
```

`mph --help` has the rest. `status`, `sessions`, `agents`, `history`, `inbox`,
`read`, `commands`, `model`, `files`, `diff`, `notify`, `notices` and `usage` take
`--json`; the shapes are in the help. `mph` exits 0 when it did what was asked,
1 when it could not, and 2 for a command it does not take, with the reason on
standard error.

`mphd` is for the hub's own machine: `pair`, `devices`, `rename` and `revoke`,
`reach`, which says where other machines find this one, `doctor`, which says
which agents it can start and what is in the way, and `terminals stop`, which
ends every session.

## Security

- **Both ends prove who they are.** Every connection is TLS 1.3 to the one
  certificate the device learned when it was let in. In it the device proves a
  key of its own and gives its secret, of which the hub keeps only the SHA-256. A
  copied login is worth nothing without that key. There is no certificate
  authority to trust or to compromise, and Tailscale, where you use it, carries
  what it cannot read.
- **A code** lets in one device and is good for ten minutes. Until it is used,
  whoever has it can use it.
- **Your other machines** are given to a device only after you saw who came and
  said yes. What it gets for them is sealed with a key from the code, which no
  hub sees, so a hub can neither use it nor add a machine to your devices.
- **A computer nearby** is let in when you allow it. The six digits on both
  screens come from both machines' keys and the connection itself, so they differ if
  somebody stands in between. After five requests in ten minutes that you did not
  allow, no more are heard for a while. Both ways takes a yes on both computers.
- **What is open, and when.** For other machines the hub has one TCP port, 4748.
  It is open only while a device of another machine is paired, a code is open,
  or the app is open and Settings › Permissions › *Find devices nearby* is on,
  which it is not at first. It answers on the networks your machine is on, not to
  the internet, and lets in only paired devices and whoever has a code.
- **Removing a device** in Settings › Devices, or with `mphd revoke <name>`,
  closes its connections at once. One let in to watch only can read but not type,
  start or end anything. It sees all that your terminals show, but no file that
  git ignores.
- **SSH.** The phone shows the fingerprint of a machine it does not know and
  asks; if a machine's key changes later, it warns and does not connect until
  you say that you trust the new one. It keeps the host, the user and that key.
  Your SSH key or password lies in the Keychain, or on Android sealed with a
  key of the Keystore. A private key never leaves the phone; a password goes
  only to the machine it is for. Inside the SSH connection runs the same pinned
  TLS. Computers use the `ssh` of the system, with your configuration.
- **The phone in other hands.** The app can ask for your face, fingerprint or
  the phone's passcode; notifications then have no answers on them, and a tap
  opens the app behind its lock. They can also leave out what an agent asks.
- **Files.** `~/.mphant` and the socket of the terminals are readable by you
  only. The desktop apps keep logins the same way, in files only you can read;
  the phones in the Keychain and the Android Keystore. A session's files are shown from its working folder only.
- **Agents** run with your rights and their own permission settings.
  Miniphant changes none of them, and approves nothing by itself.

A device that may type into your agents has the equivalent of a shell on that
machine: let in only what you would give one.

## How it fits together

```mermaid
flowchart LR
  subgraph devices["Your devices"]
    desktop["Mac and Linux apps"]
    phone["Android and iOS apps"]
    cli["mph"]
  end
  subgraph machine["Each of your machines"]
    hub["mphd, the hub"]
    host["terminal host"]
    agents["claude, codex, omp, …, shells"]
  end
  desktop -- "TLS 1.3, pinned" --> hub
  phone -- "TLS 1.3, pinned" --> hub
  cli -- "TLS 1.3, pinned" --> hub
  hub --> host
  host --> agents
```

| Document | |
| --- | --- |
| [install.md](docs/install.md) | Installing, connecting devices, updating, removing |
| [keys.md](docs/keys.md) | Every command and key, the configuration file |
| [terminals.md](docs/terminals.md) | How sessions are kept, read and sent |
| [session-view.md](docs/session-view.md) | How a session becomes a conversation |
| [design.md](docs/design.md) | The decisions, the parts, the protocol |
| [visual-design.md](docs/visual-design.md) | How the apps look |
| [reach.md](docs/reach.md) | How other machines reach a hub: the same network, Tailscale, SSH, firewalls |
| [packaging.md](docs/packaging.md), [releasing.md](docs/releasing.md) | How releases are built and published |
| [upgrading.md](docs/upgrading.md) | Coming from an earlier version |

## Status

Early. Nobody uses it day to day yet.

- The releases are pre-releases. 0.1.7 is the first of this product; those
  before it are the former one.
- The Mac app is not signed by a developer Apple knows yet: macOS has you allow
  it once.
- The iOS app passes its tests on a Mac, as a Mac Catalyst process, but has not
  run on a phone.
- What an agent's text field is doing, its commands and its questions are read
  from its screen. A new version of an agent may draw them differently; then
  some may be missing or wrong in the conversation until Miniphant learns it.
  Its terminal always works.

## From source

You need a Rust toolchain. Miniphant is developed on macOS (Apple silicon);
the hub and the command line are tested on Linux too.

```sh
git clone https://github.com/shohei81/miniphant && cd miniphant
cargo install --locked --path crates/mphantd    # mphd, the hub
cargo install --locked --path crates/mphant     # mph, the command line

mphd &                    # the hub
mph login                 # let mph in on this machine
mph new claude . --attach
mphd pair                 # a code for a phone or another computer
```

The apps:

```sh
cd macos && ./build-app.sh && open build/Miniphant.app   # Apple silicon, Swift 6

cd linux && cargo run --release                          # GTK 4.18, libadwaita 1.7, VTE 0.80 for GTK 4

cd android && export JAVA_HOME=<a JDK 21>
./build-rust.sh && ./gradlew assembleDebug               # Android SDK and NDK, cargo-ndk

just ios                                                 # Xcode, XcodeGen; see ios/README.md
```

`just check` is what a change must pass. It runs these one after another,
stops at the first failure and says how long each took; each is also a recipe
of its own:

| Recipe | Checks | Needs, besides Rust and `just` |
| --- | --- | --- |
| `rust-check` | formatting, clippy with warnings denied and the tests of the workspace; the client core with each app's features alone | OpenSSH's `sshd`, `lsof` |
| `scripts-test` | the helper scripts, and what goes into a hub archive | Python 3 |
| `icons-check` | that every app has the icons of `design/icons` | Python 3 |
| `android-check` | unit tests, lint and a debug build, without the native libraries | a JDK from 17 on and an Android SDK; Android Studio has both |
| `linux-check` | formatting, clippy and tests of the Linux app | on Linux GTK 4.18, libadwaita 1.7, VTE and `xvfb-run`; on a Mac Docker Desktop |
| `apple-test` | the Swift the Mac and iOS apps share | a Mac with the Command Line Tools |
| `ios-check` | types, strings and unit tests, on Mac Catalyst | the same |
| `mac-check` | a debug build and the tests of the Mac app | the same, Apple silicon |

The last three run on a Mac only. On a Mac `linux-check` starts Docker Desktop
when it is not running and stops it again afterwards, but not beside an Android
emulator, which Docker Desktop would end as it starts. It keeps an image and
the volume `miniphant-linux-target`, about 4.5 GB together. The tests need no
agent, no account and no network beyond the machine: agents' screens and
transcripts are recorded fixtures. `just advisories`, by itself, looks for known
vulnerabilities in the crates; it needs `cargo-deny` and the network.

| Path | Role |
| --- | --- |
| `crates/mphantd` | The hub, `mphd`. |
| `crates/mphant` | The command line, `mph`. |
| `crates/mphant-term` | The process that holds the terminals, what a terminal shows, keys. |
| `crates/mphant-desk` | How the desktop apps are worked: windows, keys, commands, pickers. |
| `crates/mphant-render` | SVG and formulas as pictures. |
| `crates/mphant-client` | The client core: ways to a hub, pinned TLS, reconnection, attaching. |
| `crates/mphant-ffi` | Swift and Kotlin bindings (UniFFI). |
| `crates/mphant-protocol` | Wire types shared by all of the above. |
| `macos`, `linux`, `ios`, `android` | The apps. |
| `apple` | The Swift the macOS and iOS apps share. |
| `design` | The icon and the app mockups. |
| `packaging` | The installer, the disk image, Homebrew, the Flatpaks, the release scripts. |
| `scripts` | Helpers the build scripts share. |
| `site` | The landing page, published from the `gh-pages` branch. |

## License

Apache-2.0
