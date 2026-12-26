# Miniphant design

## Goal

A place to run coding agents for people whose hands know Vim: agents, shells,
files and changes in windows and tabs, every action a key away, on every
machine you own. Vim is the way it is worked, not something to rebuild: there
is no editor in it, only one text field to write to agents.

From a phone the same sessions can be read, answered and started, by touch.

## Decisions

| Area | Decision |
| --- | --- |
| Agents | Any coding agent that runs in a terminal. It always runs in its own interface there. The apps keep no list of any agent's menus, models or commands: they ask the hub, which asks the agent's own commands or reads its screen, and show the real terminal for the rest. |
| Terminals | The hub's own. A small process holds them, so agents outlive the hub, its updates and every app ([terminals.md](terminals.md)). |
| Hub | `mphd`, one per machine, Rust, one binary, plain files. Everything devices know comes from it. |
| Keyboard | One model for both desktop apps, in Rust (`crates/mphant-desk`): windows, tabs, keys, commands, pickers, texts with a cursor. The apps draw what it says ([keys.md](keys.md)). |
| Writing to an agent | One text field in all agents' conversations, with Vim's modes, in the app's own design. The hub puts what is sent into the agent's field. |
| Whose keys | In an agent's terminal its text field has its own Vim mode. While that is in Normal mode the app takes only what starts with the leader or `Ctrl-w`; everything else is the agent's. |
| Configuration | `~/.config/miniphant/config.toml`, the same file on macOS and Linux. The agents' own files are never changed. |
| Conversation | How an agent opens. Read from its own transcript, with its questions, commands and state from its screen ([session-view.md](session-view.md)). |
| Look | One ground and one set of colours, made from the terminal's theme ([visual-design.md](visual-design.md)). |
| Changes | Read only: diffs against `HEAD` and per turn. Staging and committing are left to the agent or a shell. |
| Transport | [iroh](https://www.iroh.computer) between machines, which finds the way by itself, directly or through a relay ([relay.md](relay.md)); a loopback socket on the same machine; [SSH](#over-ssh) where the user prefers it. Inside, always the same session: TLS 1.3 pinned to the hub's certificate, then a WebSocket. No certificate authority, no plaintext mode, no address or port to give. |
| Devices | Each is paired once, by a code that lets in one device, or gets its login over SSH. A login is where the hub is, its certificate's fingerprint and a secret; from another machine the device's own key counts with it. The hub stores only the secret's SHA-256. A device has control or is read-only. Removing one closes its connections at once. |
| Client core | One Rust library for all apps (`crates/mphant-client`), given to Swift and Kotlin through UniFFI (`crates/mphant-ffi`). |
| License | Apache-2.0. |

## What belongs in it

Other places to run agents, T3 Code and Orca among them, were looked at for
this. What such a place needs, whoever makes it, and what is left to other
programs:

| | |
| --- | --- |
| Here | Every agent the user has, side by side; starting, answering, stopping, ending and going on again; another model, effort or agent for work under way; what waits for the user, on every device; what an agent did and changed, and saying something to it line by line; its real terminal and a shell beside it |
| Later | A working tree of its own for a session, so that two agents can work in one repository |
| Not here | A browser, an editor, staging, commits and pull requests: an agent or a shell does them, and there are better programs. Boards, issue trackers and schedules: they plan work, this is where it is done. A market of plugins: the agents have theirs. States a user has to keep up, such as archived or settled: a session that ended is among the earlier conversations by itself |

## The parts

```
crates/mphant-protocol   wire types, shared by everything below
crates/mphant-term       the terminal host, what a terminal shows, keys
crates/mphantd           the hub, mphd
crates/mphant-client     the client core: connection, reconnection, attaching
crates/mphant            the command line, mph
crates/mphant-desk       how the desktop apps are worked
crates/mphant-render     SVG and formulas as pictures
crates/mphant-ffi        the client core, the desk and the pictures for Swift and Kotlin
macos  linux             the desktop apps
ios  android             the phone apps
```

- **Machine**: a computer with a hub. **Session**: a terminal the hub keeps,
  with an agent or a shell in it. A session has a number, a name (its folder's
  unless you give one), a status, and a conversation when the hub can read the
  agent's transcript.
- **Window, tab**: how a desktop app shows sessions and texts. They belong to
  the app and its window, not to the hub: closing one ends nothing.

### The desk

`Desk` is a state machine without a toolkit. The app hands in every key press
as the character on a Latin layout, whatever input method is on; the desk
answers whether it took the key and what to do (start a session, load a file,
send, scroll, copy). In the composer's Insert mode a native text field writes,
input methods included, and tells the desk what is in it; Normal and Visual
mode are the desk's. After each answer the app draws `Desk::shown()`: tabs,
windows with their frames, sidebar, status line, picker, hints. So both apps
behave the same, and the behaviour is tested without a window.

In its terminal an agent needs a moment to go from Insert to Normal after
`Esc`, and the hub a moment to see it. Keys typed in between are held until it
is known whose they are, rather than reach the wrong reader. The same holds
after an `Esc` or `Enter` that may close what the agent opened over its
conversation; keys that turn out to be the composer's are given to the app
again, in order (`Effect::Retype`).

## The protocol

JSON text messages for commands and events, binary messages for terminals and
files, on one connection; the types and their meaning are in
`crates/mphant-protocol/src/lib.rs`. The rules that hold for all of it:

- A device sends requests with an `id`; the hub answers each exactly once,
  and sends events of its own accord: the session list whenever it changes,
  notices, the state of terminals on show.
- When a command changes the session list, the device that sent it hears the
  new list before the answer.
- A message is at most 1 MiB. Unknown fields are ignored; unknown values of a
  status or kind read as "unknown".
- The hub says its version in `Welcome`. This is protocol **19**. It speaks to
  17 and later only: a client that meets an older hub says that Miniphant must
  be updated there, and tries again slowly.
- Read-only devices can see everything a session shows. What types, starts,
  ends, renames, or looks at folders beyond the sessions' own needs control.

### How agents are run

The hub starts the program its maker ships, in a terminal, and nothing sits
between you and it: what an agent can do there on the day it is released works
in Miniphant too, with your own settings, plugins and sign-in. A protocol made
for editors, such as ACP, would put another program in its place, which knows
less than the agent's own interface, and a session begun in one could not simply
go on in the other. So what a conversation shows is read from what the agent
writes down itself, and its terminal is always one key away.

- **What can be started** (`StartOptions`): for Claude Code, Codex, omp,
  opencode and Grok Build the version, whether you are signed in, the models,
  their efforts and what is used when nothing is chosen. The hub asks each
  agent's own commands, all at once and in the background: when it starts, after
  a sign-in, and when somebody asks and the answers are older than a minute.
  Names, addresses and keys in what they print are neither passed on nor logged.
- **A model and an effort** count for the session they were chosen for. The
  agent's settings stay as they are; opencode alone remembers by itself which
  effort a model was used with last. Only what the agent lists is taken. While
  it runs, another one is told to it as you would (`SetModel`), with what that
  agent makes of it for its new sessions
  ([terminals.md](terminals.md#what-the-hub-makes-out)).
- **Earlier conversations** (`Conversations`, `NewSession.resume`) are the
  agents' own: the hub lists what they keep and starts them with one of them. It
  stores none itself, so one begun outside of Miniphant goes on in it, and the
  other way round.
- **Installing and signing in** (`SetUpAgent`) runs the maker's own command in a
  session that ends with it, with a code to type elsewhere where there is one.
  Grok Build is not started while you are signed out: it would open a browser by
  itself.

### What the hub reads for a device

- **Files**: by a relative path only inside the session's working folder; paths
  are resolved, so neither `..` nor a link leads out. Lists and searches leave
  out what git ignores, and `.git` always. A file is shown as text up to 256 KiB
  and carried whole, for pictures, up to 32 MiB. A device with control may also
  read what a list leaves out and fetch a file by an absolute path. Nobody reads
  in the hub's own folder, where the keys are, except what was uploaded.
- **For a device that may only watch** what a list leaves out cannot be read by
  name either. It gets no files, searches or changes at all of a session that
  works in the home folder or above it, in a dot folder of it such as `~/.ssh`,
  in a Mac's `~/Library` outside its cloud folders, or in the system's `/etc`
  and `/root`. Where git fails, everything counts as ignored. It does see every
  terminal and conversation, with whatever is shown there.
- **Search**: file names loosely, text by line, at most 500 results, stopped
  when the device asks anew.
- **Changes**: `git diff` against `HEAD`, untracked files included, or what
  changed during one of the agent's last turns, from snapshots the hub takes
  when a turn begins and ends. How many files and lines differ from `HEAD`
  stands with each session in the list (`Session.changes`). It is counted when
  a turn or a command ends and when somebody looks at the session, so it can
  lag behind an editor.
- **Steps**: what an agent did, from its transcript, and the input and output
  of one when asked ([session-view.md](session-view.md#steps)).
- **Usage**: how much of an account's limits is used, as the agents recorded
  it on that machine. Nothing is asked of their services.
- **Uploads**: a photo or file a device sends for an agent to read lands in the
  hub's directory and is deleted after a week. The agent gets its path in front
  of the message; in the conversation it is a file of that message again, under
  the name it had on the device, also where the agent made a picture of it.

### Connections

Over iroh (`crates/mphantd/src/peer.rs`, `crates/mphant-client/src/peer.rs`):

- **Keys.** The hub and every device have an Ed25519 key of their own, by which
  iroh finds and proves them. iroh is trusted with neither content nor access:
  the pinned TLS session and the device's secret are inside, and a hub's
  answer counts only from its certificate.
- **The hub talks to nobody without a reason.** It opens its endpoint when a
  device of another machine is paired, a code is open, or an app wants the
  machine seen nearby, and closes it when nothing of that is left. For its own
  machine it listens on loopback only, whatever `MPHANT_LISTEN` says, which
  picks the port.
- **Who gets in.** Only a paired device's key. While a code is open or the
  machine is visible, strangers may connect, for ten seconds each: eight at a
  time with a code, and eight others to ask.
- **Limits.** One address or key has at most eight handshakes under way of 32,
  eight of which are kept for paired keys that come through a relay. A device
  has 24 connections, whatever keys it uses, and those that have not signed in
  yet count too; all from other machines together 48, which leaves this
  machine's 64 alone. A connection has 32 requests worked on at once. For a
  device 64 MiB of files are held that it did not take yet, on all its
  connections together.
- **What a hub says** of its relay and addresses is checked as a link is: a
  relay without TLS counts only on the same machine, and an odd one changes
  nothing.
- **One connection per device and machine**, a stream in it for each session.
  A relay delivers to one connection per key, so `mph`, of which several run
  at once, has a family of eight keys made from one; the hub learns all of them
  when it is paired.
- **Keeping up.** The hub tells connected devices when its relay or its
  addresses change, and they store it with their login. It keeps its UDP port
  over restarts, so that a device on the same network finds it without asking
  anybody.

**A code** holds the hub's key, its certificate's fingerprint, a ticket, the
relay and up to four addresses. The ticket is good for ten minutes and one
device: it is bound to the first key that comes with it, which may come again
until the device has used its login, as the answer may have been lost. The user
is told each time. The ticket ends when it is closed, when the device comes with
any of its keys, when the device is removed, and when the one that made the code
is; the hub looks at it once more
right before it stores the device. `mphd pair` shows no code with control in a
Miniphant terminal while a device that may only watch is paired, as that one
would see it. Over SSH it cannot know who watches the terminal, so it says that
first and waits for Enter.

**All machines with one code.** An app that shows a code adds a random key to
it, which no hub gets to see. Once the user saw which device came and wants it
to have the other machines too, the app asks those for invitations, seals them
with that key (ChaCha20-Poly1305), and has the hub hand them to the device that
used the ticket, whatever it is called by then. A device takes only what opens
with the key it scanned, from the hub it scanned it for, for ten minutes, and
only a key it scanned: one in a link another machine wrote is thrown away. So
the hub in between can neither use these invitations nor add any: only a code
shown by the user's own app can bring machines. The links of
`mphd pair` have no such key: they bring one machine.

**When a connection breaks.** iroh notices a silent way within 15 s and takes
another if there is one; a hub that stops says goodbye, so that devices do not
wait. The client core also pings the hub after 20 s without a byte from it and
counts the connection as lost when 10 s more pass without one. It then
connects again, waiting longer each time up to 30 s, also when connections are
made but end within 30 s, and attaches every terminal on show anew. A
connection too slow for what an agent writes hears the latest version of each
message and skips those before. The hub's log says when and why a device left. A computer that slept looks at its network as it wakes.
A phone's app says when it goes to the background and when the network
changes, as the system tells only the app. A refused key or secret and a
certificate that does not match are final: the device has to be paired again.
A device that was removed while it was away hears so when it comes back, as
long as others are paired; without any the hub is not there to say it.

**What iroh brings that is left out**: asking routers to open ports, which
sends to the whole network, its metrics, and a fast path on Apple systems that
uses a private interface.

**The firewall of macOS**, when it is on, asks once whether `mphd` may accept
incoming connections: at the first packet from another device, so right after
the code was scanned, not when the endpoint opens. Until it is answered, and
after *Deny*, it drops what others send first. With a relay that costs
nothing, not even the direct way on the same network, because the relay
introduces both ends and the hub sends the first packet. Without a relay, or
without internet, no device gets in. The answer belongs to the program's path;
an update there is not asked about again. Tried on macOS 26.7 with a hub that
was denied. By default the firewall lets signed programs through unasked, so
this concerns builds without a developer certificate, and Macs where that is
turned off.

### Machines nearby

A computer can be let in without a code when both are on one network
(`crates/mphant-protocol/src/ask.rs`).

1. **Being seen.** While the app on a machine is open, and its user turned
   that on, the hub announces itself with DNS-SD as `_miniphant._udp`:
   its peer key, the machine's name and Miniphant's version, and where it is
   reached. Phones neither look nor are seen.
2. **Asking.** The other machine connects to that key and opens a TLS session
   with the hub's certificate, which it does not know yet. Both show six
   digits made from both keys, that session and a nonce from each side. The
   asked side commits to its nonce before it sees the other's, as in
   Bluetooth's numeric comparison, so somebody in between cannot make both
   sides show the same digits, but for one chance in a million.
3. **Answering.** Every app connected to the asked machine shows who asks:
   *Allow*, *Allow both ways* or *Refuse*. Allowing gives an invitation, the
   same as in a QR code.
4. **Confirming.** The asking side uses it only after its user said that the
   digits are the same there. Else anybody could announce themselves under a
   known name and allow whoever asks.
5. **Both ways** is a choice of both users. That the asked machine allowed it
   shows on the asking one as a wish, *studio also wants to type in the
   sessions of this computer*, and *Connect* leaves it at one way. Only
   *Connect both ways* gives an invitation in return. It goes to the app on the
   asked machine that wants its hub seen, and an app takes one only from the hub
   on its own computer: no hub can add machines to devices elsewhere this way.
   Links that another machine wrote, on either side, bring that machine alone:
   a key for further ones in them is thrown away.

One machine asks at a time, for a minute, and at most one new request comes in
two seconds. It has two seconds to go through with the digits. Every request
counts, also one that hung up at once or said nothing more; only those that
were allowed do not. After five in
ten minutes nobody is heard until the first is over, and a refused key is not
heard for ten minutes. So somebody in between, who has the laptop's digits and
asks the studio until it shows the same by chance, has five tries in a million
and not thousands. The price is that somebody on the network can use up the
five; a code still works then.

The announcement is made in the hub and read in the app, by `mdns-sd`: the
same code on macOS and Linux, and no daemon to depend on. It shares mDNS's
port with the system's own responder, under a host name of its own; tried
beside `mDNSResponder` (on loopback) and `avahi-daemon`, each sees what the
other announces. iroh's own lookup was the other choice; it asks the network
about once a second for as long as it runs. macOS asks once whether Miniphant
may use the local network, for the app and its hub together. A refusal looks
like an empty network.

### Over SSH

A phone needs no code for a machine it can sign in to over SSH, and nothing of
iroh or a relay (`crates/mphant-client/src/ssh.rs`).

1. **The machine's key.** On first contact the app shows the host key's
   fingerprint and asks. Until the user says yes, and whenever a machine later
   shows another key, nothing is sent to it: no name, no password, no key. A
   changed key is an error of its own that ends the connection; the app says
   what it can mean, and trusts the new key only when the user chooses that.
2. **Signing in** with a key made on the phone (Ed25519), an imported key,
   with its passphrase if it is locked, or a password. A password can put the
   phone's key into `~/.ssh/authorized_keys` and is not needed again.
3. **Joining.** The first time, the phone runs `mphd join --name <phone> --kind phone` there,
   in the environment of the user's login shell, and also looks for `mphd`
   where the installers put it. `mphd join` starts the hub unless it runs, as
   the service it is installed as or else by itself, and prints one line of
   JSON with a login at the hub's address as its own machine reaches it. That
   is only the machine's word: before an app gets the login, the client connects
   with it once, to a hub that proves the certificate named there.
4. **From then on** the phone connects to that address through a forwarded
   channel (`direct-tcpip`). Inside is the session every device has: TLS
   pinned to the hub's certificate, then the device's secret. Shells opened on
   the machine use the same SSH connection, also when it has no hub. They end
   with that connection; the hub's sessions do not.

What this trusts:

- The host key stands for the machine, and through it for the hub's
  certificate, which the phone learns from `mphd join`.
- Whoever signs in as the user already has everything of the user's, so
  `mphd join` asks for nothing more. The login it makes is a device like any
  other, listed and revoked with the rest. It replaces only a login that
  `mphd join` made under that name, never one that was paired.
- Revoking the device ends its way to the hub, not to the machine: for that its
  line has to go from `authorized_keys`.
- Keys and passwords lie in the phone's secure storage. The client core keeps
  them only while they are in use, prints them nowhere and wipes its copies.
  russh does not wipe the ones it makes of a password as it sends it.

**From a computer** (`crates/mphant-client/src/hosts.rs`) it is the system's own
`ssh`, with the user's configuration, keys, agent and jump hosts. The apps offer
the names in `~/.ssh/config` and the files it includes. `mphd join` runs as from
a phone, and the hub is reached with `ssh -W`. `ssh` is told to ask nothing. If
it needs a person, for a password or a host key it does not know, the app runs
it in a terminal window, where it asks in its own words; the connection it
leaves behind, at a socket in a folder that has to be this
user's alone, serves what follows for as
long as it lasts, up to twelve hours after its last use. Until someone signs in
again nothing more is tried. A changed host key is never passed over. Only plain
names reach `ssh`, never one that begins with `-`.

The phones use `russh`, in Rust, pinned to an exact version. It speaks to OpenSSH 6.5
and later: X25519 with or without ML-KEM, ChaCha20-Poly1305 or AES-256-GCM, and
Ed25519 or RSA keys on both sides, RSA with SHA-2 only. No ECDSA: every OpenSSH
server has one of the others too, and it would add half a megabyte to the
phones' library. The server has to allow forwarding (`AllowTcpForwarding`, on
unless someone turned it off). A silent connection is noticed and made again as
on every route.

## Notifications

Three things are worth telling: a session waits for an answer, a session has
finished, and a notice (`mph notify`, for agents and scripts to use).
Something you have seen on one device is withdrawn on all of them:

- a session that is on screen with the app in front (`Command::Seen`) goes
  from done to idle for every device;
- a notice that was opened or shown (`Command::SeenNotice`) is cleared
  everywhere, also on a device that was away (`ServerMessage::NoticesSeen` on
  connect).

The desktop apps play a sound when the configuration names one.

**Android** keeps one connection per hub in a foreground service; there is no
push service. Measured on the Android 17 emulator against a hub on the same
Mac, screen off, on battery, deep Doze forced: a notification arrives 0.4 s
after its cause, after 1, 10 and 30 idle minutes, and also when the process
was killed meanwhile, because Android restarts the service. If the service is
stopped and may not come back, a periodic job connects in Doze's maintenance
windows, which can be hours apart. A phone whose battery use the user, or the
maker, set to restricted hears nothing until the app is opened. An exemption
from battery optimisation changed nothing measurable, so the app does not ask
for one.

**iOS** notifies only while the app runs. There is no push for either: only a
server that holds this project's keys at Apple and Google could send one, and
the project runs none.

## What lies on disk

`~/.mphant`, or `MPHANT_HOME`, readable by its owner only:

| | |
| --- | --- |
| `identity.json` | the hub's certificate and key |
| `devices.json` | the paired devices: name, kind, access, the SHA-256 of the secret, the keys it comes with |
| `peer-key`, `peer-port` | the hub's key in iroh, and the UDP port it had last |
| `hub-login` | what `mphd pair` signs in to the running hub with; good on this machine only and for as long as that hub runs |
| `terminals/` | the host's socket and log, and the next session's number |
| `recent.json` | the folders sessions were started in |
| `relay.toml`, `relay-state` | the choice of relay with its token, and what the running hub last said of it |
| `login` | the login `mph` uses, from `mph login` |
| `device-key`, `device-locks/` | the key `mph` has for hubs on other machines, and which of its family are in use |
| `hub.log` | what a hub that `mphd join` started without a service has to say |

Directories of Miniphant 0.1.6 and earlier that nothing reads any more stay
where they are ([upgrading.md](upgrading.md#what-went) says which).

## Risks

- **Detection by screen.** Modes, input areas and statuses are read from what
  agents draw, and agents change weekly. The terminal itself never depends on
  it; the fixtures in `crates/mphantd/tests` are recorded from real screens, so
  a new version is a new recording. `crates/mphantd/src/typing/record.rs` makes
  them, and `crates/mphantd/tests/record-omp.py` those of every look omp has.
- **Transcripts** are the agents' private formats. One that cannot be read
  leaves the terminal.
- **libghostty's embedding API** is internal to Ghostty and may change. The
  version is pinned.
- **A device with control is a shell** on the hub's machine. Its login is to
  be kept like an SSH key, and a code while it is open.
