# Miniphant design

## Goal

A place for developers to run their coding agents, such as Claude Code and Codex:
agents, shells, files and changes in windows and tabs, on every machine they own.
From a phone the same sessions can be read, answered and started, by touch.

Nobody has to know Vim to begin. For those whose hands know it, every action is a
key away, and the keys are Neovim's. Vim is a way to work it, not something to
rebuild: there is no editor in it, only one text field to write to agents.

### Whom to think of

Of somebody who meets Miniphant for the first time, with one computer and one phone,
on a network we have not seen, and with nobody to ask. A change is right when that
person gets on with it:

- What to do next is said where they are, in words they know.
- It asks for no account, setting or tool from elsewhere where there is a way without.
- Their phone and their computer may be updated in any order, the phone first as well.
- It holds on devices, networks and shells that are not ours.

## Decisions

| Area | Decision |
| --- | --- |
| Agents | Any coding agent that runs in a terminal. It always runs in its own interface there. The apps keep no list of any agent's menus, models or commands: they ask the hub, which asks the agent's own commands or reads its screen, and show the real terminal for the rest. |
| Terminals | The hub's own. A small process holds them, so agents outlive the hub, its updates and every app. After a restart of the computer the hub opens them again, each with its conversation ([terminals.md](terminals.md)). |
| Hub | `mphd`, one per machine, Rust, one binary, plain files. Everything devices know comes from it. |
| Keyboard | One model for both desktop apps, in Rust (`crates/mphant-desk`): windows, tabs, keys, commands, pickers, texts with a cursor. The apps draw what it says ([keys.md](keys.md)). |
| Writing to an agent | One text field in all agents' conversations, with Vim's modes, in the app's own design. The hub puts what is sent into the agent's field. |
| Whose keys | In an agent's terminal its text field has its own Vim mode. While that is in Normal mode the app takes only what starts with the leader or `Ctrl-w`; everything else is the agent's. `Ctrl-\ Ctrl-n` leads out of every terminal. Everywhere else a key means what it means in Neovim, and all of them, by mode, are in one table that the configuration file, the `:` line, the hints and [the list](keys.md) share. |
| Configuration | `~/.config/miniphant/config.toml`, the same file on macOS and Linux. The agents' own files are never changed. |
| Conversation | How an agent opens. Read from its own transcript, with its questions, commands and state from its screen ([session-view.md](session-view.md)). |
| Look | One ground and one set of colours, made from one theme, the app's own or one the user chose ([visual-design.md](visual-design.md)). |
| Changes | Read only: diffs against `HEAD` and per turn. Staging and committing are left to the agent or a shell. |
| Transport | TCP between machines, on the network both are on or, from anywhere, over the user's own Tailscale ([reach.md](reach.md)); a loopback socket on the same machine; [SSH](#over-ssh) where the user prefers it. Inside, always the same session: TLS 1.3 pinned to the hub's certificate, then a WebSocket. No server of ours, no certificate authority, no plaintext mode, no address or port to type. |
| Devices | Each is paired once, by a code that lets in one device, or gets its login over SSH. A login is where the hub is, its certificate's fingerprint and a secret; from another machine the device's own key counts with it. The hub stores only the secret's SHA-256. A device has control or is read-only. Removing one closes its connections at once. |
| Client core | One Rust library for all apps (`crates/mphant-client`), given to Swift and Kotlin through UniFFI (`crates/mphant-ffi`). |
| License | Apache-2.0. |

## What belongs in it

Other places to run agents, T3 Code and Orca among them, were looked at for
this. What such a place needs, whoever makes it, and what is left to other
programs:

| | |
| --- | --- |
| Here | Every agent the user has, side by side; starting, answering, stopping, ending and going on again; another model, effort or agent for work under way; what waits for the user, on every device; what an agent did and changed, and saying something to it line by line; the [pages](#pages) it makes, on the computer and on the phone; its real terminal and a shell beside it; a [working tree of its own](terminals.md#starting-a-session) for a session, so that two agents can work in one repository |
| Not here | A browser for the web: a page is what an agent made, and every other link goes to the browser one has. An editor, staging, commits and pull requests: an agent or a shell does them, and there are better programs. Boards, issue trackers and schedules: they plan work, this is where it is done. A market of plugins: the agents have theirs. States a user has to keep up, such as archived or settled: a session that ended is among the earlier conversations by itself |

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
again, in order (`Effect::Retype`). When the hub does not say within two seconds
what the agent asks, or a click comes before it is known that they are the
composer's, nobody gets them, and only those that work everywhere count.

## The protocol

JSON text messages for commands and events, binary messages for terminals,
files and pages, on one connection; the types and their meaning are in
`crates/mphant-protocol/src/lib.rs`. The rules that hold for all of it:

- A device sends requests with an `id`; the hub answers each exactly once,
  and sends events of its own accord: the session list whenever it changes,
  notices, the state of terminals on show.
- When a command changes the session list, the device that sent it hears the
  new list before the answer.
- A message is at most 1 MiB. Unknown fields are ignored; unknown values of a
  status or kind read as "unknown".
- The hub says in `Welcome` which protocol it speaks. This is protocol **24**. It
  speaks to 17 and later only: a client that meets an older hub says that
  Miniphant must be updated there, and tries again slowly. The hub also names
  its release, which an Android phone then updates itself to
  ([packaging.md](packaging.md#updates-on-a-phone)).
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

- **What can be started** (`StartOptions`): for Claude Code, Codex, omp, pi,
  opencode, Grok Build and Antigravity the version, whether you are signed in,
  the models, their efforts and what is used when nothing is chosen. The hub
  asks each agent's own commands, all at once and in the background: when it
  starts, after a sign-in, and when somebody asks and the answers are older than
  a minute.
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
  name either, and a search finds only what can. It gets no files, searches or
  changes at all of a session that works in the home folder or above it, in a dot
  folder of it such as `~/.ssh`, in a Mac's `~/Library` outside its cloud folders,
  or in the system's `/etc` and `/root`. Where git fails, everything counts as
  ignored. It does see every terminal and conversation, with whatever is shown
  there.
- **Search**: file names loosely, text by line, at most 500 results, stopped
  when the device asks anew.
- **Earlier conversations**: what the agents of the machine kept, also of sessions
  that were never in Miniphant, and those of them in which something was said
  ([session-view.md](session-view.md#earlier-conversations)). There is no index: a
  search reads the agents' own files, for two seconds at most. Both need control.
- **Changes**: `git diff` against `HEAD`, untracked files included, or what
  changed during one of the agent's last turns, from snapshots the hub takes
  when a turn begins and ends. How many files and lines differ from `HEAD`
  stands with each session in the list (`Session.changes`). It is counted when
  a turn or a command ends and when somebody looks at the session, so it can
  lag behind an editor.
- **Steps**: what an agent did, from its transcript, and the input and output
  of one when asked ([session-view.md](session-view.md#steps)).
- **Subagents**: the agents that a session's agent started, what each is to do and
  does now, and their conversations. While one is at work the session is, too
  ([session-view.md](session-view.md#subagents)). A device that only looks may
  ask.
- **Usage**: how much of an account's limits is used and what is paid by use, as
  the agents recorded it on that machine
  ([session-view.md](session-view.md#limits-and-money)). Nothing is asked of their
  services, and no key is read. The client core puts the answers of all machines
  together (`crates/mphant-client/src/usage.rs`):
  - **A quota is a provider and an account**, whichever agents on whichever machines
    spend it. With each reading goes a hash of what the provider calls the user and
    the organization and of the e-mail address, the same on every machine; the
    address itself, the organization's name and the plan only for a device with
    control.
  - Two readings are of one account when something both know of it is the same and
    nothing differs. Unless that is the user and the organization, their windows must
    not contradict each other either: two of a kind that both ran when the older
    reading was made and end more than ten minutes apart are of two accounts. One
    that began later says nothing, as providers start windows over early. Where
    nothing is known of the account, as from a hub before protocol 22, a window of a
    day or longer that ends in the same minute tells. What could belong to either of
    two accounts stays by itself.
  - **For each window the latest reading counts**; percentages are never added up. A
    reading from the future, by a clock that is ahead, counts as made when it arrived.
    A window that is over is unused again. While a longer one over all models is used
    up, nothing is left of the shorter ones.
  - **What is paid by use** adds up over agents and machines. It is what the agents
    worked out from list prices, so the bill may differ, and tokens where they have no
    price. What a subscription paid is not in it.
- **Diagnostics** (`Diagnostics`, `mph doctor`): what the hub knows of itself, its
  connections and the way it reads each session, for finding out why something does
  not work, and its latest 100 troubles. Next to nothing is kept for it: a few
  numbers, and each trouble once with how often it came. The rest is read when
  somebody asks. As it is made for a public issue, nothing that was said is in it,
  no title of a conversation and no command line, only the names of programs' files;
  the home folder is `~`. A device needs control to ask. The client core adds its
  half, and makes one text of both that all apps show
  (`crates/mphant-client/src/diagnostics.rs`).
- **Uploads**: a photo or file a device sends for an agent to read lands in the
  hub's directory and is deleted after a week. The agent gets its path in front
  of the message; in the conversation it is a file of that message again, under
  the name it had on the device, also where the agent made a picture of it. One
  taken out of the message while it is sent stops, and what arrived is deleted.
- **One agent about another**: `@session:3` in what is sent to an agent is a file with
  what session 3 of that machine changed and said, which the hub writes as the
  message goes out ([terminals.md](terminals.md)). So it works from every device,
  and none of them has to read the other session for it.

### Pages

An agent makes a page and says `http://localhost:5173`, or writes an HTML file. A
device with control sees both as one does at the machine; the apps have a web view
for it, and the way there is the client core's (`crates/mphant-client/src/pages.rs`).

- **Connections** (`Connect`, `crates/mphantd/src/connect.rs`). The hub connects a
  channel of the device's connection to a port of its own loopback, `127.0.0.1` or
  else `::1`, and passes on the bytes, whatever they are: so HTTP, TLS and websockets
  work as they are. It never connects to its own ports. Either side sends 256 KiB
  that the other did not take yet at most, so that neither a large upload nor a page
  that is not read fills any memory. Terminals take turns with all pages and files,
  and the hub sees by pings how long what it sends is on its way
  (`crates/mphantd/src/pace.rs`): it has only as much of pages and files under way as
  keeps the line busy, so that a key waits a tenth of a second behind them at most.
- **The page finds itself where it is at the machine**, at `http://localhost:` and
  the same port. Cookies, an API on another port and live reload depend on that. On
  Macs, Linux and iPhones the core listens on that port of the device's loopback, for
  IPv4 and IPv6, and on those of the session's other pages, which it looks for every
  five seconds while a page is on show. A port that another program of the device has
  stays with that; the page is at a free one then. The programs of a session choose
  their ports themselves, so 16 are open for it at most, and only those that answered
  over HTTP; the one the user asks for always is. When the session is on the same
  machine nothing listens. WebKit on a Mac and an iPhone takes no proxy for `localhost`, or
  this would be one everywhere. WebKitGTK does, but then also for what a page has from the
  internet, where that one does not lead.
- **On Android** every app can go to a port of the loopback. There the core is an HTTP
  proxy with a password made up at each start, which only the app's web view gets. The
  realm it asks in is made up, too: a page can ask for a password as well, and Android
  tells the app no more than host and realm. It leads to the machine's loopback and nowhere else. What it answers itself, and not
  the program, says `Proxy-Status: miniphant`.
- **Who comes through** (`crates/mphant-client/src/pages/`). Anybody on a computer can
  connect to its loopback. So on macOS and Linux the core asks the system whose program
  is at the other end, and drops whoever is not the user of the app (`owner.rs`). Of
  what is HTTP/1 each request is read, and is a connection of its own to the program: one
  with a `Host` that is no name of the loopback is refused, as a site of the internet can
  have its name lead there, and one with an `Origin` that is none, as a site can have a
  browser ask. With `Origin: null`, which any site can bring about, only GET and HEAD
  go on, and no websocket. TLS passes as it is. A connection has ten seconds to say what
  it wants, and takes one of the 120 places only after it proved that it may. Of those
  that did not yet, 48 have room; when more come, the one that waits longest goes.
- **HTML files** are served by the core on every device, also on the machine itself, as
  a page opened as `file://` may load no modules. It fetches them with `Download`, in
  parts of 2 MiB, so that a long film neither has to fit nor to arrive before it plays.
  Paths are resolved by the hub, which lets nothing out of the session's folder. What
  was built to be served from its own folder, such as `dist/index.html`, finds its
  files there, too. The pages of each folder have a port of their own, so that they do
  not see what others stored, and it answers only to who has the key that the first
  address carries and that is a cookie afterwards. They are at `127.0.0.1` and not at
  `localhost`, as a browser sends a cookie to all ports of its host.
- **A page is not the user.** An HTML file can come from anywhere, and it can read what
  is served beside it and send that away. So the hub reads for it nothing whose path has
  a part that begins with a dot, as it was asked for or where a link leads, but
  `.well-known`: not `.env`, `.git` or `.ssh`. What git ignores it does read, as that is
  where builds are. In a session that works in the home folder or above it, a page has
  its own folder alone, and one in the home folder itself what lies there beside it. All
  else is not there for it, without a word why.
- **Each machine has a store of its own in the web view**, for cookies, for what pages
  keep and for service workers: `http://localhost:5173` is another page on another
  machine.
- **What there is** (`Pages`, `crates/mphantd/src/pages.rs`). When a device asks, and
  only then, the hub looks which of the user's processes listen on loopback. Counted
  are those started from a session, by their parents or by what their environment says,
  or that work in a session's folder, and others that work below the home folder. Each
  is asked for `/` once, for a second at most, to know whether it speaks HTTP and what
  its title is.
- **Open as long as a page is on show**: the ports close when the last web view lets the
  door go, and with the client. When the connection to the hub breaks, those of the
  page end; new ones wait ten seconds for it to come back.

### Connections

From another machine a device comes over TCP (`crates/mphantd/src/peer.rs`,
`crates/mphant-client/src/peer.rs`):

- **A port of its own.** For other machines the hub has port 4748, or a free
  one when that is taken. It keeps the one it had, so that devices find it again
  after a restart. The port is open only with a reason: a device of another
  machine is paired or is one of the user's, a code is open, or an app wants the
  machine seen nearby.
  For its own machine the hub listens on loopback only, whatever
  `MPHANT_LISTEN` says, which picks that port.
- **Every network, not the internet.** The port listens on all networks of the
  machine, those of Tailscale and other VPNs among them, for IPv4 and IPv6.
  A connection is heard only if it comes from one of these networks, or from an
  address that nobody has on the internet. Any other is closed without a word.
- **Keys.** TLS 1.3 proves both ends. The hub shows its certificate, and the
  device accepts the one with the fingerprint it knows and no other. The device
  shows an Ed25519 key of its own in place of a certificate (a raw public key,
  RFC 7250) and proves it. Then it gives its secret in the WebSocket's upgrade.
  The hub lets it in only when secret and key belong to the same device, so a
  copied login is worth nothing without the key.
- **Who gets in.** Only a paired device, one with the ticket of an open code,
  one of the user's devices ([below](#the-users-devices)), or, while the machine
  is visible, one that asks: eight of each of the last two at a time.
  Anybody else on the network can go through TLS and is then refused. Each has
  ten seconds for TLS and ten for the upgrade.
- **Limits.** One address, of IPv6 one network, has at most eight connections
  that have not said yet who they are. A device has 24 connections; all from
  other machines together 48, which leaves this machine's 64 alone. A connection
  has 32 requests worked on at once. For a device 64 MiB of files are held that
  it did not take yet, on all its connections together, and it has 256 connections
  to [pages](#pages) at once.
- **Finding it.** A code or a login names the port, up to four addresses, and the
  machine's name on its network, such as `studio.local`. The likeliest address is
  first: that of the network the machine is on, then Tailscale's, those of
  further networks, and one of IPv6; those of containers and virtual machines are
  left out. The device begins with the one of these addresses that answered last. It
  tries the next one 250 ms later beside it, or at once when one fails, the name
  last, and keeps the first that shows the right certificate. All of it has ten
  seconds.
- **Keeping up.** While the port is open the hub looks at its networks every five
  seconds. When its addresses change it tells the connected devices, which
  store them with their login. They check them as they check a link: at most four
  addresses, and no name but one that ends in `.local`. What leads nowhere
  changes nothing.
- **One connection for each client.** An app has one to each machine, and every
  `mph` that runs has its own, all with the same key.

**Why not iroh.** It found the way between any two networks by itself, and it was
slow to notice that a way was gone. After the hub was killed, a device was back
only after 21 to 32 seconds, and after 15 seconds of silence a direct connection
went over a relay for up to a minute. Its public relays are for development only
and come without a promise.

**A code** holds the fingerprint of the hub's certificate, a ticket, and where
the hub is found. The ticket is good for ten minutes and one device: it is bound
to the first key that comes with it, which may come again until the device has
used its login, as the answer may have been lost. The user is told each time. The
ticket ends when it is closed, when the device comes with its login, when the
device is removed, and when the one that made the code is; the hub looks at it
once more right before it stores the device. `mphd pair` shows no code with
control in a Miniphant terminal while a device that may only watch is paired, as
that one would see it. Over SSH it cannot know who watches the terminal, so it
says that first and waits for Enter.

**All machines with one code.** An app that shows a code adds a random key to
it, which no hub gets to see. The device that scans it says who it is, with a MAC
by that key over its word, the hub and its login key. So the app knows without
the hub that this is the device with the code, and what it is called, and asks
*Is it yours?* If it is, the app seals what it knows of the user's devices with
that key (ChaCha20-Poly1305) and has the hub hand it over. A device takes only
what opens with the key it scanned, from the hub it scanned it for, once, for ten
minutes, and only a key it scanned: one in a link another machine wrote is thrown
away. So the hub in between can add neither a device nor a machine. The links of
`mphd pair` have no such key: they bring one machine. A device or a hub from before
protocol 22 is given an invitation for each machine instead, sealed the same way.

**When a connection breaks.** When a hub ends, also when it is killed, the system
of its machine closes its connections, and devices know at once. A way that falls
silent tells nobody. So the client core pings the hub after 20 s without a word
from it, and more often while its diagnostics are on show, and counts the
connection as lost when 10 s more pass without an answer.
It then connects again, after a second at first and waiting longer each time, up
to 10 s, or 30 s over SSH, and attaches every terminal on show anew. The same wait
grows when connections are made and do not last. Any byte counts as a word: a long
answer on a slow line is not taken for silence. When the network changes or a
computer woke from sleep, it pings at once, and a client that waits tries at once.
An attempt under way then begins anew, as it may wait for an answer on the network
before. The core sees by the clock that a computer slept; a phone's app says when it
goes to the background and when the network changes, as the system tells only the
app. A refused key or secret is final: the device has to be paired again. So is a
certificate that does not match over SSH; on a network it only means that another
machine has that address now, and the next address is tried. A device that was
removed while it was away hears so when it comes back, as long as others are
paired; without any the port is closed. A connection too slow for what an agent
writes hears the latest version of each message and skips those before, and all
but the last 1000 messages of a conversation. The hub does not ping, as an app
that sleeps could not answer. It has the system ask a machine that was quiet for
ten minutes, once a minute, and close the connection after five questions without
an answer. The hub's log says when and why a device left, and its diagnostics name
those that were refused or broke off. So that these can say what came over SSH,
which the hub sees as its own machine, a device names its version and that way in
the `User-Agent` of its first request.

**Prompts wait.** Any other command fails while there is no connection. A prompt
stays in the client core (`crates/mphant-client/src/prompts.rs`) for up to an
hour and goes out once the hub is there; until then it can be taken back. Those to
one session go out in order, each once the hub has answered the one before it. When
the connection breaks before that answer, the device cannot know whether the agent
has the prompt, so the core sends it again on the next connection. Each has a random
key, by which the hub types it once and says again what came of it. It types one
with a key to its end, also when the connection is gone, remembers the key for two
hours, and notes it on the terminal as the prompt goes out, for the hub that comes
after a restart. A hub from before protocol 21 knows no keys: from there a prompt
whose answer was lost comes back to the user, who can look whether the agent has it.
One that is refused comes back with the reason, for example while the agent asks
something, and one that waited for an hour does too. With it comes back what was
written behind it for that session, as that was meant for an agent that has read the
first. What waits is for the agent that was in the session when it was written: the
client notes that with the prompt and says so to the hub, which types it to no other
and to no shell ([terminals.md](terminals.md)). What waits is gone with the app, which is told of each change and keeps it as
a draft.

**The firewall of macOS**, when it is on, asks once whether `mphd` may accept
incoming connections. After *Deny* no other machine gets in, on any network;
only SSH leads to the hub then. `mphd reach` and `mphd doctor` warn of it while a
device is paired. The answer belongs to the program's path; an update there is not
asked about again. By default the firewall lets signed programs through unasked,
so this concerns builds without a developer certificate, and Macs where that is
turned off.

### The user's devices

A device or a machine is added once, on any of the user's devices, and is there on
all; removed once, it is gone from all. No server is behind that. Each device and
each hub keeps a book of signed entries (`crates/mphant-client/src/circle.rs`), and
they hand each other what is new whenever they are connected. The apps' half is
`circle/keeper.rs`, the hub's `crates/mphantd/src/circle.rs`.

- **An id for each device**, an Ed25519 key only for this. With it a device signs
  its *card* (its name, its login key, and the login key's signature of the id),
  whom it lets in, who is gone, and which machines there are and where. A hub
  signs nothing: it can keep back an entry and cannot make one.
- **Who is trusted** is counted anew from the entries, never stored. A device
  trusts itself, a hub whom somebody at the machine brought: its own app, one that
  came over SSH, or the first device of `mphd pair`. From there on, whoever is
  vouched for by one that is trusted is, too. One that joins vouches for the one
  whose code it was and for nobody else.
- **Removing is for good.** An id that a trusted device said is gone never comes
  back. With it goes whoever stands by its word alone. The app shows these first,
  and vouches anew for those the user keeps. Someone removed who comes back does so
  with a new code and a new id. Two that remove each other before either is heard
  are both out. One that stood by the removed one's word alone cannot take its
  place, unless nobody else removed it. A device that leaves takes nobody along.
- **No date decides** who is trusted: clocks are wrong, and a thief dates as he
  likes. Dates only tell the latest of several names or addresses.
- **What a thief left.** With a stolen device's keys somebody can let in devices of
  his own at a hub that nobody else is connected to, and have these remove the first.
  The device that signed the removal says of each it finds there afterwards that it
  is gone, too, if it came through the removed one alone. Only that device does it.
- **At the hub** such a device comes to `/member` without a code, with its login key
  proven by TLS and with the entries that vouch for it, and gets a login. Whoever is
  no such device hears only that, and by whom it was removed if it was. When a book
  rules somebody out, the hub ends the pairing and the open connections, and those of
  the guests that only it had let in. It writes `circle.json` before `devices.json`
  and sets right at its start what lay between.
- **Whoever is only a guest**, let in for one machine, never sees the book and cannot
  change it. The hub's own word goes further than the book: `mphd revoke`, or its own
  app, shuts a login key out until a new code of that machine, whatever the others
  say. The app on that machine is out until its user starts over there: it does not
  do so by itself. `mphd distrust` forgets the book.
- **Limits.** 32 devices, 64 machines, 512 bytes for an entry, 128 entries of one
  device. Of the removed ones what they vouched for is kept, up to 256 entries, as a
  hub that was off for long needs it to see why the others are trusted. A whole book
  fits into one message.
- **What it cannot do.** A machine that is off hears of a removal when one of the
  user's devices next connects to it; until then it lets the removed one in. A device
  let in by another shortly before that one was removed, and not known to the remover
  yet, falls with it and needs a code again. A hub that a thief brought in first takes
  the machine's own word to put right. Whoever has a shell on a machine can change
  everything there, and whoever can sign in to it over SSH still can after a removal.

### Machines nearby

A computer can be let in without a code when both are on one network
(`crates/mphant-protocol/src/ask.rs`).

1. **Being seen.** While the app on a machine is open, and its user turned
   that on, the hub announces itself with DNS-SD as `_miniphant._tcp`:
   the fingerprint of its certificate, the machine's name and Miniphant's
   version, and where it is reached. Phones neither look nor are seen.
2. **Asking.** The other machine connects there, opens a TLS session with the
   certificate that was announced, and shows its own key. None of that proves
   yet whose they are. Both show six digits made from the asking machine's key,
   the asked one's certificate, that session and a nonce from each side. The
   asked side commits to its nonce before it sees the other's, as in
   Bluetooth's numeric comparison, so somebody in between cannot make both
   sides show the same digits, but for one chance in a million.
3. **Answering.** Every app connected to the asked machine shows who asks:
   *Allow*, *Allow both ways* or *Refuse*. Allowing gives an invitation, the
   same as in a QR code. The app on that machine offers *It is mine*, too: then it
   is a code of that app, with which the other can become
   [one of the user's devices](#the-users-devices). The other side is asked the
   same, and the digits stand for the camera. Unlike there, the asked hub sees the
   key: it could name a device that is not there, on a machine where it can do
   anything anyway.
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
other announces. macOS asks once whether Miniphant may use the local network,
for the app and its hub together. Until the answer and after a refusal the
network looks empty, and the app reaches no machine on it; one on Tailscale it
still does. The first connection therefore always fails, also that of an `ssh`
the app started. So once a machine was not reached, the app asks the system about
its address, without sending anything there: `NWConnection` says whether the
permission is what is missing, and `NWBrowser` whether the user was asked already
(`apple/Sources/ConnectionRules/LocalNetworkAccess.swift`). What was tried is
tried again as soon as the system lets it.

### Over SSH

A phone needs no code for a machine it can sign in to over SSH, and the hub
opens no port for it (`crates/mphant-client/src/ssh.rs`).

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
unless someone turned it off).

From a phone and from a computer alike, a silent connection is noticed and made
again as on every route, and the device's sleep and network count here too.

### Keeping the computer awake

An agent on a computer that sleeps does nothing, and nobody reaches it. So the hub
keeps it awake: while an agent works or waits for an answer, or whenever it is
plugged in, or never, as its user has it. On battery an agent that only waits does so
for 30 minutes: longer than a break, and a small part of a charge. A shell does not
count, as a server in one never rests.

A program of the system does it for as long as a command of the hub's runs, and that
command ends within seconds of the hub, also when that is killed: `caffeinate -i` on a
Mac, and on Linux the first that works of `gnome-session-inhibit`, `kde-inhibit` and
`systemd-inhibit --what=idle`. The last alone would not do: GNOME does not heed it, and
KDE only leaves the screen on for it. `--what=sleep` is no way either: a hub that is a
systemd user service belongs to no session, and polkit would ask for an administrator's
password. When none does it the hub says so once.

## Notifications

Three things are worth telling: a session waits for an answer, a session has
finished, and a notice (`mph notify`, for agents and scripts to use).
Something you have seen on one device is withdrawn on all of them:

- a session that is on screen with the app in front (`Command::Seen`) goes
  from done to idle for every device;
- a notice that was opened or shown (`Command::SeenNotice`) is cleared
  everywhere, also on a device that was away (`ServerMessage::NoticesSeen` on
  connect).

After a restart of the computer the hub itself gives a notice of the sessions that
were cut off ([terminals.md](terminals.md#after-a-restart)). An agent that was cut off
has not finished: its session is done all the same, and no device tells of that, as
another run of the agent is there (`Session.run`).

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
for one. The service starts again by itself after the phone restarted and after an
update of the app. Service and job are there only while the phone has a machine to connect
to: not when each is left out in the app or has to be paired again. The hub says
that a session waits, not that it asks something else now, so the app reads the
terminal again after each answer given on the phone, and all the while a screen
shows the question.

Android demands a notification of such a service. It has a button to Android's page
for *Connection*, where it can be switched off; the service and the questions go on
without it. Swiped away, it stays away until the app was opened and left again. There
is no public way without the service: Android keeps an app that belongs to a device
running (`CompanionDeviceManager`), but lets only apps built into the phone say
themselves that the device is there. The diagnostics of a machine say what holds the
connection, and when there was none in the last day.

**iOS** notifies only while the app runs. There is no push for either: only a
server that holds this project's keys at Apple and Google could send one, and
the project runs none.

## What lies on disk

`~/.mphant`, or `MPHANT_HOME`, readable by its owner only:

| | |
| --- | --- |
| `identity.json` | the hub's certificate and key |
| `devices-from-anywhere.json` | when each device last came over Tailscale |
| `devices.json` | the paired devices: name, kind, access, the SHA-256 of the secret, the key it comes with, who let it in |
| `circle.json` | what the hub knows of [the user's devices](#the-users-devices), and whom this machine shut out |
| `awake.json` | [when the computer is kept awake](#keeping-the-computer-awake) |
| `peer-port` | the TCP port for other machines |
| `hub-login` | what `mphd pair` signs in to the running hub with; good on this machine only and for as long as that hub runs |
| `terminals/` | the host's socket and log, the next session's number, and what it takes to open the sessions again after a restart: `sessions.json` ([more](terminals.md#after-a-restart)) |
| `recent.json` | the folders sessions were started in |
| `login` | the login `mph` uses, from `mph login` |
| `device-key` | the key `mph` has for hubs on other machines |
| `hub.log` | what a hub that `mphd join` started without a service has to say |

Files of earlier versions that nothing reads stay where they are and may be
deleted; [upgrading.md](upgrading.md) says which.

## Risks

- **Detection by screen.** Modes, input areas and statuses are read from what
  agents draw, and agents change weekly. The terminal itself never depends on
  it; the fixtures in `crates/mphantd/tests` are recorded from real screens, so
  a new version is a new recording. `crates/mphantd/src/typing/record.rs` makes
  them, and `crates/mphantd/tests/record-omp.py` and `record-pi.py` those of every
  look omp and pi have.
- **Transcripts** are the agents' private formats. One that cannot be read
  leaves the terminal.
- **libghostty's embedding API** is internal to Ghostty and may change. The
  version is pinned.
- **The port is open to everybody on the same network** while a device is
  paired. What a stranger can speak to there is TLS and the first request of a
  WebSocket. Somebody who opens connections from many addresses can keep other
  devices out for as long as they go on, but not this machine's own.
- **Away from home everything hangs on Tailscale**, or on SSH. Without either, a
  device reaches the machine on its own network only.
- **A page is a program's**, and runs scripts that an agent wrote or a package brought.
  In the web view it can do no more than in a browser, and as in one it can reach other
  servers on the machine that let it. One from a file can read what is in its folder and
  not hidden, and send it to the internet.
- **While a page is on show**, other programs of the same user can go to its port as at
  the machine itself, and on an iPhone other apps, which the system does not tell apart;
  it lets none run beside the app for long.
- **A device with control is a shell** on the hub's machine. Its login is to
  be kept like an SSH key, and a code while it is open.
- **Each of the user's devices opens all their machines** and can add and remove
  others. A stolen one that is unlocked does so until it is removed, and what it did
  in a shell before stays.
