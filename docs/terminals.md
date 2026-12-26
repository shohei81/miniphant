# Terminals

Every session is a terminal on the machine it works on. Three parts share
the work, so that an agent goes on whatever happens to the rest:

```
agent ── PTY ── host ── socket ── hub ── TLS ── apps, mph   (on any machine)
                │                 │              └ draw it, type into it
                │                 └ knows what it shows, who runs in it, what it waits for
                └ holds it, and nothing else
```

| Part | What it is | Ends when |
| --- | --- | --- |
| The host | A small process of its own that holds the PTYs | a minute after its last terminal ended and the last hub left |
| The hub, `mphd` | One per machine; everything devices talk to | it is stopped, restarted or updated: sessions go on |
| A device | An app or `mph attach` | whenever it likes |

The code is `crates/mphant-term` (host, the hub's link to it, what a terminal
shows, keys), `crates/mphantd` (sessions) and
`crates/mphant-protocol/src/stream.rs` (what goes to devices).

## The host

The hub starts the host when none answers, in a session of its own
(`setsid`), and connects to it at `<home>/terminals/host.sock`, which only
the user can open; `<home>` is `~/.mphant` or `MPHANT_HOME`. (Where that
path is too long for a socket, a short one stands in.) The host does as
little as possible, because it can be updated only when no session runs: it
opens a PTY, passes bytes, tells which process is in the foreground, and
keeps a few labels per terminal for the hub, such as its name. It knows
nothing of what terminals show.

- **Output is kept** for a hub that is away: the last checkpoint the hub made
  (what the terminal showed, after each megabyte) and everything after it, at
  most 8 MB. A hub that is gone never stops a program. A hub that is slow
  does: the program waits, as at any terminal.
- **Numbers** count up from 1 and are never used again, also after a reboot.
  They are what you type: `mph attach 3`.
- **Closing** a session sends `SIGHUP` to everything in it, and `SIGKILL` to
  what is left after three seconds.
- **Service managers** leave it alone. launchd ends only the process group of
  the hub, which the host is not in. systemd would end everything the unit
  started, so the unit says `KillMode=process`.
- **A host of another version** goes on with its sessions. When the hub cannot
  talk to it, the hub says so rather than end them.

`mphd terminals stop` ends every session and the host. Do it before removing
Miniphant. A reboot, or logging out where the system ends a user's processes
then, ends sessions too.

### What a program finds

`TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=miniphant`, and

| Variable | |
| --- | --- |
| `MPHANT_SESSION` | The session's number. `mph notify` uses it to say which session a notice is about. |
| `MPHANT_TERMINAL_SOCKET` | Where `mph hook` reports to: which conversation an agent has, and what it is writing ([session-view.md](session-view.md#while-an-answer-is-written)). |

The marks of the terminal the hub itself was started from (`TMUX`,
`CLAUDECODE` and the like) are taken out.

## Starting a session

A shell is the user's login shell. An agent runs in that shell, so it has the
`PATH` your own terminal has, and leaves the shell behind when it exits.

Agents with a Vim mode for their text field start with it on, for that start
only; your own settings files are not changed, and `vim = false` in the
[configuration](keys.md#the-configuration-file), or `mph new --no-vim`,
leaves it as you have it:

| Agent | How |
| --- | --- |
| omp | `--config <file>` with `tui: {vimMode: true}` |
| Claude Code | `--settings` with `"editorMode": "vim"` |
| Codex | `-c tui.vim_mode_default=true` |

The first message, when you give one, is typed into the agent's own field
once it is ready. If the agent asks something first (whether to trust the
folder, say), it is not typed, and the app says so.

The folders the hub proposes are the ones you started sessions in, the latest
first, then those `zoxide` and `ghq` know, when they are installed.

## What the hub makes out

The hub keeps a copy of each screen and reads from it.

**Which agent runs** is told by the command in the foreground, so one you
started by hand in a shell counts too, and when it exits the session is a
shell again.

**Who reads what is typed** decides whose the keys are ([keys.md](keys.md)):

| `Typing` | |
| --- | --- |
| `Shell` | a shell at its prompt, or a program that goes line by line |
| `Plain` | an agent's text field without Vim's modes |
| `Insert`, `Normal` | an agent's text field in that mode |
| `Program` | a program with the whole screen, such as an editor |

What the agents show, as seen on 2026-12-25 with default settings (omp 19.8,
Claude Code 2.1.354, Codex 0.178):

| | omp | Claude Code | Codex |
| --- | --- | --- | --- |
| Insert | bar cursor | `-- INSERT --` in the last rows | bar cursor, `INSERT` at the bottom right |
| Normal | block cursor | that text gone, cursor unchanged | default cursor, `NORMAL` at the bottom right |
| Screen | the main one; `/settings` the alternate | alternate from the start | alternate from the start |
| `/` menu | below the input | above the input | above the input |

omp looks as its user wants it: eight shapes around the text field
(`composer.shape`), any status line, three sets of symbols, the main screen or
the alternate one. The hub reads all of them. It finds the field from the
cursor and by what a shape puts beside the text. The status line only adds the
model and how full the context is, where it has them. An extension of omp's
may draw the field in a shape of its own: then the hub knows that omp takes
input and not what is written there, so a draft that stands in the field goes
out with the next message.

**The input area** (`InputArea`) is the rows where the agent takes input, with
whatever menu, picker or question is open there. It is `open` with any of
them, and a `dialog` when that stands in place of the text field: then a
[conversation](session-view.md#in-the-apps) shows those rows over itself.
When the hub cannot tell, it says none.

**What stands around the field** (`AgentField`): the text written there and
not sent, what the agent says of itself (its model, its mode, how full its
context is), and what it says it does while it works. A placeholder, or a prompt
the agent proposes, is no text.

**A screen that broke.** A program that draws only what changed can lose track
of what its terminal shows. When the text field of an agent cannot be read for
0.7 s although nothing is printed, and no dialog or question that the hub knows
stands there, the hub has the program draw everything anew: it gives it one row
less for a moment and then its size again. Devices keep their size. Only when
the field is still not there do they hear that it is gone. This happens at most
every ten seconds, and not twice for the same screen.

**The agent's commands** (`Command::AgentCommands`). The hub opens the agent's
own `/` menu, goes through it and closes it again, which shows in the terminal
for a moment. It does so only while the agent is at rest with an empty field;
what somebody types meanwhile is held back and typed after it, and ends the
reading. The list is remembered for the agent and the folder, and read again
at rest when it is older than a minute.

**The status**:

| Status | |
| --- | --- |
| `working` | the agent works on a turn, or the shell runs a command |
| `blocked` | the agent asks something; `Command::Question` has the choices |
| `done` | it stopped working and nobody has looked since |
| `idle` | it waits to be told what to do |

A change must hold for a moment before it counts, so a redraw does not make
the list flicker. A new version of an agent may draw differently: then a
status or an input area may be wrong until the hub learns it, but the
terminal itself always works.

**Sending** (`Command::Prompt`) replaces what stands in the agent's field,
whatever its Vim mode, and is refused while it asks something or has a dialog
open. A command such as `/model` is typed, so that the agent knows it for one;
other text is pasted. **Stopping** (`Command::Stop`) presses what that agent
wants, and only while it does something.

**Questions** (`Command::Question`) are read from the screen, by rules for each
agent. There are two kinds: an **approval**, whether the agent may do
something, with the command or change in `code`; and any other **question**.
Each choice has its label, what the agent says it means (`detail`), the keys
that pick it, and what picking it does: allow once, allow more, refuse, or
simply answer. A choice that `writes` takes words of your own.

A dialog with several questions is answered one after another: each reads as a
question of its own, and so does the sending at the end. In a list of which
several can be picked the labels begin with `☐` or `☑`; each answer ticks or
unticks one, and the last choice sends them. Own words for such a list, and a
question the hub cannot read, which has no choices, are answered in the
terminal.

**Answering** (`Command::Answer`) presses the keys only if the terminal still
shows the question that was answered; when it changed, nothing is pressed and
the device hears what is asked now. With words of your own the hub then waits
until the agent takes them, types them on one line and sends them. A device
asks again after each answer: the next question may stand there already.

## The stream to a device

`Command::Attach` shows a session on a connection as a channel. The hub sends
the terminal's state, then a full redraw, then what it prints, as binary
messages: a kind byte, the channel, the bytes. Each device has an emulator of
its own and reads its own scrollback.

- **Credit.** The hub sends 256 KiB ahead and then as much as the device
  says it took in. A terminal that prints faster than that is not queued: the
  hub skips what does not fit and draws the terminal anew when there is room.
  So a flood reaches a phone on a train as the screen it ends in, and
  `Ctrl-C` works during it, because what you type never waits behind output.
- **One size.** A program can draw for one size only. The device that
  attached, resized or typed last decides it; the others are told the size and
  show it as it is. Type on one to take the size back.
- **A size counts once it stands still**, for 25 ms, or after 60 ms while a
  window is dragged. A size that is back where it was by then never reaches the
  program, and the device is sent the screen anew. What is typed meanwhile
  comes after the size.
- **Queries** a program sends its terminal (colours, cursor position,
  capabilities) are answered by the hub and taken out of the stream, so that
  three devices do not answer three times.
- A **read-only** device watches and can neither type nor change the size.

The desktop apps draw with real terminal emulators: libghostty on the Mac,
VTE on Linux. libghostty runs a command in each surface, so there `mph attach
--pipe` joins the surface to the app's own connection over a private socket.
The phone apps draw rows the shared client core keeps for them.
