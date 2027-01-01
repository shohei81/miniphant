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
| The host | A small process of its own that holds the PTYs | a minute after its last terminal ended and the last hub left, or with the computer: then the hub [opens the sessions again](#after-a-restart) |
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

`mphd terminals stop` ends every session and the host, and none of them comes
back by itself. Do it before removing Miniphant.

### What a program finds

`TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=miniphant`, and

| Variable | |
| --- | --- |
| `MPHANT_SESSION` | The session's number. `mph notify` uses it to say which session a notice is about. |
| `MPHANT_TERMINAL_SOCKET` | Where `mph hook` reports to: which conversation an agent has, and what it is writing ([session-view.md](session-view.md#while-an-answer-is-written)). |

The marks of the terminal the hub itself was started from (`TMUX`,
`CLAUDECODE` and the like) are taken out.

## After a restart

A restart of the computer, a crash, an empty battery, or logging out where the
system ends a user's processes then, ends the host and every program in it. The
hub opens the sessions again that were open (`crates/mphantd/src/terminals/returns.rs`):
as it starts, and at once when the host ends while it runs. They have their
numbers, names, pins and folders, and each agent goes on with
[its conversation](#starting-a-session).

**What it goes by** is one file, `<home>/terminals/sessions.json`: for each open
session its number, its agent and the id of its conversation, its folder, its
name, whether it is pinned, the model and the effort it uses, Vim mode, dark or
light, when it was used last, and whether it was at work, waited for you or was
done. Nothing that was said is in it, and nothing of a screen. It is written
within half a second of a change, whole or not at all, and not while sessions
rest. What was said is in the agents' own files. They leave it to the system when
those reach the disk, up to half a minute later, so the hub asks for that whenever
an agent pauses (`fsync`): else a power cut leaves an empty file of a conversation
that just began.

The file also says which host it is about: its process, when that started, and
which start of the computer it was. As long as that host lives, it is what counts,
and a session it has not got any more is over, whoever saw it end. Closing a
session takes it out of the file before its programs are ended, and so does
`mphd terminals stop` with all of them. An agent that ends, and a session that ends
because its programs did, are written down as gone only after two seconds, as a
computer that shuts down ends programs, too, and maybe before the hub.

| | |
| --- | --- |
| On the list | From the first moment: no device hears a list without those on their way back. They count as `starting` until their agent runs. What you do to one meanwhile works at once, such as naming or closing it, or waits for it, such as a message |
| Order | Two at a time: those a message waits for, then pinned ones, then those used last |
| An agent | With its conversation, model, effort and Vim mode. One in which nothing was said, or whose conversations the hub cannot [go on with](#starting-a-session), starts anew |
| A shell | Anew in its folder. What ran in it does not come back |
| Work that was cut off | Is not gone on with: the hub says nothing to an agent by itself. The session is `done`, so that you look at it |

Its folder may be on a disk that comes later than the hub: it is waited for, for
half a minute. A session whose folder, agent or conversation is gone does not come
back, and keeps no other waiting. What was said in it is among *Earlier
conversations*. A conversation that is not found is looked for again for ten seconds.
Where opening one fails for a reason that is not its own, as with too many files
open, it is tried again for ten seconds; when the host ended meanwhile, it comes back
with the next one.

**One notice** says what became of them, with the names of those that were at work
or had a question open, and of those that are not back, with the reason. There is
none when nothing was cut off and all are back. It leads to the first of them. As
devices connect only later, each hears it once as it does so (it has heard it once it
answers the ping that goes with it, on any of its connections), until each session it
names was looked at or ended, it was opened somewhere, a day is over, or a later one
takes its place.
`ServerMessage::Notice` has the same in `returned`, for the apps to say in their own
language.

**A session that ends the host**, or the computer with it, must not do so for ever.
When the next host ends within two minutes, all are opened once more, one at a time.
The one that is being opened when it ends again is left out, and the others come
back. After that none does by itself. A hub that is told to end, as when the computer
is shut down, forgets that count.

## Starting a session

A shell is the user's login shell. An agent runs in that shell, so it has the
`PATH` your own terminal has, and leaves the shell behind when it exits.

With [Vim's keyboard](keys.md#vims-keyboard), agents with a Vim mode for their text
field start with it on, for that start only; your own settings files are not
changed, and the standard keyboard, or `mph new --no-vim`, leaves it as you have
it:

| Agent | How |
| --- | --- |
| omp | `--config <file>` with `tui: {vimMode: true}` |
| Claude Code | `--settings` with `"editorMode": "vim"` |
| Codex | `-c tui.vim_mode_default=true` |
| Antigravity | `--settings <file>` with `"editorMode": "vim"`, `"vimInsertFirst": true` |

Antigravity gets that file with or without Vim mode, for one more setting of
that start: `"sharedServer": "off"`. With a shared server one process keeps the
conversations of all of them, and none could be told to be this terminal's.

The first message, when you give one, is typed into the agent's own field
once it is ready. If the agent asks something first (whether to trust the
folder, say), it is not typed, and the app says so.

Until the agent takes input, and as long as it has printed nothing or still
draws, its terminal is `starting`: the apps say that it starts, and what you
write meanwhile waits in their field. What your shell's profile prints before
does not count. A question, a screen that has come to rest without a field the
hub can read, or 15 seconds end that, so that you see what the agent wants, and
so does a shell that is left because the agent did not start.

**Going on with an earlier conversation** (`NewSession::resume`, `mph new
--resume`). `Command::Conversations` lists what Claude Code, Codex, omp, pi,
opencode, Grok Build and Antigravity kept, whoever started them, the one used last first
([where from](session-view.md#earlier-conversations)). While a session has an
agent with something of yours in its conversation, `Session::conversation` is
its id there. The session may end: the agent keeps the conversation.

| Agent | Goes on with | Model and effort |
| --- | --- | --- |
| Claude Code | `claude --resume <id>` | as at any start |
| Codex | `codex resume <id>` | as at any start |
| omp | `omp --resume <id>` | as at any start |
| pi | `pi --session <id>` | as at any start |
| opencode | `opencode --session <id>` | the conversation's, whatever it is started with; the hub changes them once it runs, before the first message |
| Grok Build | `grok --resume <id>` | the model as at any start; the effort stays the conversation's, and another one is refused |
| Antigravity | `agy --resume <id>` | as at any start |

The conversation keeps its id. It goes on in the folder it was begun in,
whatever folder the device names, because some agents find it only from there.
The hub refuses when that folder is gone, when the agent has no such
conversation, and when a session has it open already. That a program outside
Miniphant has it open the hub does not see.

**A working tree of its own** (`NewSession::worktree`, `mph new --worktree`).
Two agents in one folder change files under each other's hands. In a git
repository the hub can make a working tree for a session instead, with git's
own `worktree add`, your hooks and filters included:

| | |
| --- | --- |
| Where | beside the main checkout: `~/src/web.worktrees/fix-it` for the branch `fix/it` of `~/src/web`, with a number behind it when that folder is taken. A session asked for in a folder below the top starts in the same folder of the new tree |
| Branch | the one you name: yours, when it is checked out nowhere, or the one a remote has; else a new one from the commit your folder has checked out. Without a name the hub makes one up, such as `claude-7f3a` |
| What comes along | what is committed. Your changes that are not, and what git ignores, stay where they are, and so does everything about your checkout |

It is refused for a repository without a commit, in a submodule, and together
with `--resume`. When the session cannot start, the tree and its branch go
again.

Such a session says so (`Session::worktree`), also after the hub or the computer
was restarted and for another session you open there. The hub knows its trees by a file
`miniphant` in git's own folder of each.

Ending a session leaves the tree, unless you have it removed too
(`CloseSession::remove_worktree`, `mph close --remove-worktree`). That is
refused, with the reason, and the session goes on, while

- something there is not committed, files that git does not know included,
- it has commits that are on no branch,
- another session works there,
- it is locked, was moved, or has submodules checked out,
- the hub did not make it.

Files that git ignores, such as `node_modules`, do not count and go with it.
The branch stays, unless the hub made it and it has no commit that is not on
another branch of yours. Then the programs of the session end, and git removes
the tree, without force.

The hub remembers the last hundred it removed: the folder, the branch and the
commit it was at. Asked for a session in such a folder again
(`NewWorktree::again`), it makes the tree once more in the same place, on its
branch or, where that went too, on a new one of that name from that commit.
So a conversation goes on where it was. What git ignored there stays gone. It
is refused while the branch is checked out elsewhere, or when something else is
in that place.

An agent may ask whether you trust the new folder. Claude Code and Codex take
the answer you gave for the repository; pi asks once for each tree, when the
repository brings settings for pi, and offers to trust the folder that has all
of them.

The folders the hub proposes are the ones you started sessions in, the latest
first, then those `zoxide` and `ghq` know, when they are installed. When you type
letters of a name, the hub also looks below your home folder itself
(`Command::FindFolders`, `crates/mphantd/src/folders.rs`): it answers within a
tenth of a second with what is nearest to it, and with the rest as it is asked
again. What the letters stand together in comes first, and of that the folders of
the home folder, then projects (a `.git`, or a file such as `package.json` or
`Cargo.toml`), then others. It looks only while somebody searches, four seconds and
eight folders deep at most, and not into hidden folders, `node_modules` and what
else programs build, other volumes or links.

**On a Mac** the search stays out of `Documents`, `Desktop`, `Downloads`, `Movies`,
`Music`, `Pictures`, `Library` and the folders of clouds, as macOS would ask you
about them while you type. Folders there in which you started a session are found all
the same, as the hub remembers their paths. The others are found once you typed the path of
one, such as `~/Documents/`: macOS asks then if it has to, and the search goes
there too until the hub starts again. When no folder is called as you typed, the
list names those it left out.

## What the hub makes out

The hub keeps a copy of each screen and reads from it.

**Which agent runs** is told by the command in the foreground, so one you
started by hand in a shell counts too, and when it exits the session is a
shell again, which remembers that an agent was there.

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

pi 1.11.0 has no Vim mode of its own: its field is always `Plain`. It has the
same look on the main screen and on its own one (`tuiMode`), in every theme and
with any padding. The field is what stands between the last two rules across the
screen, with the `/` menu below; the upper rule says what pi does. pi keeps the
terminal's cursor in the field, hidden, and draws one itself. Its lists and
questions stand between the same rules, in the place of the field. An editor
that an extension puts there is read only if it keeps the rules.

Antigravity 1.6.4 (`agy`) draws on the main screen or on its own one, with the
field between two rules and the `/` menu below. In Vim mode the cursor is a bar
in Insert, with `-- INSERT --` in the row below, and a block in Normal. Without
Vim mode the cursor is the terminal's own. That row has the model and its effort
at the right. A `statusLine` command of your own takes the row's place; then the
model comes from the conversation alone. How full the context is stands on the
screen only when you have set it so. Its
questions take the field's place, its lists stand below it, and what it shows of
your changes (`/diff`) has the whole screen, as has the page of a subagent. On a
low one a list or a question leaves no room for the rest: then the keys it names
tell it. Its first pages, for the colours and the terms, read as questions without
choices: answer them in the terminal.

**The input area** (`InputArea`) is the rows where the agent takes input, with
whatever menu, picker or question is open there. It is `open` with any of
them, and a `dialog` when that stands in place of the text field: then a
[conversation](session-view.md#in-the-apps) shows those rows over itself.
When the hub cannot tell, it says none, as with Grok Build's dashboard and
opencode's `/diff`, which have the whole screen: then they show all of the terminal.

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
| `working` | the agent works on a turn, or one that it started still works for it, or the shell runs a command |
| `blocked` | the agent asks something; `Command::Question` has the choices |
| `done` | it stopped working and nobody has looked since |
| `idle` | it waits to be told what to do |

A change must hold for a moment before it counts, so a redraw does not make
the list flicker. A new version of an agent may draw differently: then a
status or an input area may be wrong until the hub learns it, but the
terminal itself always works.

An agent whose turn is over may have left others at work, which most say on
their screen in passing, and which the hub reads from what they write down
([session-view.md](session-view.md#subagents)), once a second. The session stays
`working` until they are done, and only then is `done`, though it has taken
prompts all the while; `Session.subagents` says how many there are. What one of
them asks stands on the same screen, so the session is `blocked`. When a turn
ends, it is told a moment later than the screen has it, once the hub has looked
for them, and after the last of them ended the hub waits a second and a half, as
the agent mostly goes on then with what it was brought. `Command::Stop` stops
the agent's own turn and none of them.

pi asks nothing before it runs a tool. What it asks is whether to trust a folder
that brings settings or extensions for pi, before it starts, and what
extensions ask with `ctx.ui.select`, `confirm` and `input`; those read as
questions, also while pi has nothing to do. A text of several lines (`editor`)
and whatever an extension draws itself (`custom`) are answered in the terminal.
While a list that you opened hides what pi says it does, its status stays as it
was.

**Sending** (`Command::Prompt`) replaces what stands in the agent's field,
whatever its Vim mode, and is refused while it asks something or has a dialog
open. A command such as `/model` is typed, so that the agent knows it for one;
other text is pasted.

What is typed for an agent reaches that agent or nobody, as a shell would run it.
A request says for whom it is meant (`Request.meant_for`): the harness, its
conversation, and which run of it (`Session.run`) where no conversation is known.
Each time the hub types a piece of it, it asks the system whether that agent has
the keyboard at that moment. If it ended, if it is stopped with `Ctrl-Z`, or if an
editor, another agent or another conversation is there instead, the hub refuses
and types nothing (`crates/mphantd/src/terminals/meant.rs`). What was written
within half a minute before `/clear` still counts for the same agent.

A device before protocol 22 does not say that. Its prompt goes to the agent there
is. A shell takes it as a command only if no agent was in that terminal before:
a label on the terminal says so, also to the next hub. For the same reason
`mph prompt` runs nothing in a shell that an agent left; type into its terminal
there.

**Stopping** (`Command::Stop`) presses what that agent
wants, and only while it does something. For Antigravity that is `Esc`, once more
where it only left Insert mode or a question; what you had sent during the turn
is then in its field again.

**The model** (`Session.model`, `Session.effort`). What an agent uses is known
from its command line, else from what its harness begins with. After that the
source that changed what it says last is right:

| Agent | On its screen | In its files |
| --- | --- | --- |
| Claude Code | above the text field what `/model` and `/effort` said, and `◐ medium · /effort`; the banner until anything else was heard, and when it changes | in each answer; `/model` and `/effort` as they are used at rest |
| Codex | the row below the text field | `turn_context`, at the start of each turn |
| omp | the status line, unless the user left the model out | `model_change` and `thinking_level_change`, once the file is there (with the first answer) |
| pi | the last row, unless an extension draws another one: the model's id, its provider where there are several and room | `model_change` and `thinking_level_change`, once the file is there (with the first prompt) |
| opencode | the row below the text | each prompt in its database |
| Grok Build | the lower edge of the text field | `grok-session-model` and `grok-session-effort` beside its store |
| Antigravity | the row below the text field, unless a `statusLine` of yours stands there | each answer in the conversation's database |

A name is matched to the harness's list, so `Opus 5.6` is told as `opus`. What
several providers call the same is told by that name until a file says which it
is. The files are looked at about once a second, and only when the session printed
something since; they are read when they changed. Where omp chooses the effort
itself (`auto`), none is told.

**How full the context is** (`Session.context`) comes from the same files, read at
the same time: what the model read and wrote for its last answer, which is what the
next one goes on from. So a conversation that was gone on with has its number before
its first new answer. An agent's subagents do not count. What each harness writes
down is in [session-view.md](session-view.md#how-full-the-context-is).

- **Of how much**: what the transcript says for the model in use, else what the
  harness's own list says of it. The hub has no sizes of its own: where neither
  tells, the devices hear the tokens alone. Another model changes the size at once.
- **When it is told**: when the percentage is another one, or without a size when the
  tokens are by a twentieth; for a session that works for an hour a few dozen times.
  After a compaction, a `/clear` or a rewind it is what the harness says is left, or
  absent until the next answer, never the number from before.
- **What shortens it** is told along: `/compact`, which all of these agents have.
- **What the screen says of the same** stays in `AgentField`, and nothing is made of
  it here: a percentage without tokens, which some round, some count from another
  start and some count down. An app leaves it out where the session has a percentage
  of its own (`mphant_client::context::about`), and shows it where it has none.

**Another model** (`Command::SetModel`, `mph model`) is told to the agent as a
person would, also while it works:

| Agent | What is typed | Beyond this session |
| --- | --- | --- |
| Claude Code | `/model <model>`, then `/effort <effort>` | its default for new sessions too |
| Codex | `/model <model> --reasoning=<effort>` | no |
| omp | `/switch <model>:<effort>`, `/effort <effort>` | no |
| pi | `/model <provider>/<model>`, then `/thinking <effort>` | no |
| opencode | `/models` and `/variants`, whose lists are searched | it remembers the model used last and the effort of each |
| Grok Build | `/model <model> <effort>`, `/effort <effort>` | its default for new sessions too |
| Antigravity | `/model <model>-<effort>`, `/effort <effort>` | its default for new sessions too |

The hub presses Enter in a list of opencode's only when that very entry is
marked; else the list stays open and the device hears so. pi opens its list,
too, for a model that the user's `enabledModels` leave out: the device hears
that. In a conversation under way Claude Code asks whether to change the model:
that question stands in the session like any other, and an effort chosen along
with the model is then not set. Models and efforts the harness does not list are
refused.

A change is made as a whole: a message sent meanwhile goes out after it, a
second change waits for the first, and it goes on when the device that asked
for it is gone. What stood in the agent's text field is there again afterwards,
in the Vim mode it was in; where the agent asks something back, after the
answer. What the hub cannot put back, a picture, a pasted text that shows only
as a sign or a text too long to show whole, makes it refuse the change instead.

**Handing over** (`Command::WriteConversation`) writes the whole conversation as
Markdown beside the uploads, where it is deleted after a week like them: what
was said in full, what was done a line for each step, nothing of what tools
printed. Of one that is longer than 200 KiB the first message and the end stay.

**Naming a session.** `@session:3` in a prompt, or in the first message of a new
session, hands over what session 3 of the same machine has come to. The hub
writes a file beside the uploads, with what changed in that session's folder
since the last commit, as a patch of at most 384 KiB, and then its conversation as
above, and types the path in the place of the word (`crates/mphantd/src/terminals/mention.rs`).
It counts at the start or after white space, several times in one message and
behind a command such as `/review`. In code between backticks it stays, and so
do the number of no session, that of the session itself, and a shell's command
line. Read back from the transcript the path is `@session:3` again, until the file
is deleted after a week.

**Questions** (`Command::Question`) are read from the screen, by rules for each
agent. There are two kinds: an **approval**, whether the agent may do
something, with the command or change in `code`; and any other **question**.
A long command has no room on the screen, so all of it comes from the agent's
transcript ([session-view.md](session-view.md#the-step-it-asks-about)). Where that
does not tell for certain, the hub gives the terminal more rows for a moment and
has the agent show all of it, of which the devices see nothing. Only where that
does not help either `code` is what the screen has, and `cut` is set: a device
then offers to show the agent's own screen.
Each choice has its label, what the agent says it means (`detail`), the keys
that pick it, and what picking it does: allow once, allow more, refuse, or
simply answer. A choice that `writes` takes words of your own. Where there is no
list but a row of keys that says what each does, as in Claude Code 2.1.358 when it
asks whether to stay in an auto mode that cannot check anything, those are the
choices.

What a subagent of Antigravity's asks stands beside a bar above the text field,
which keeps the keyboard: `Approve` allows it, and `Manage` opens the page of that
subagent, where the same question can be refused, too. An answer given there leads
back. As with any question, no prompt can be sent before it is answered, and
stopping stops only a turn of the agent's own.

A dialog with several questions is answered one after another: each reads as a
question of its own, and so does the sending at the end. In a list of which
several can be picked the labels begin with `☐` or `☑`; each answer ticks or
unticks one, and the last choice sends them. Own words for such a list, and a
question the hub cannot read, which has no choices, are answered in the
terminal.

**Keys typed into a terminal** (`View::write`) answer no question that nobody can
have seen (`crates/mphantd/src/terminals/guard.rs`): `Enter`, a digit, a letter or
Space goes to the agent only once the question has stood for half a second and
no key came for as long, arrows and Tab after the first half second. This begins
anew with every other question, and after an answer. `Esc` and Ctrl-C always go
through, and so does what is written into an answer in words.

**Answering** (`Command::Answer`) presses the keys only if the terminal still
shows the question that was answered; when it changed, nothing is pressed and
the device hears what is asked now. What is compared (`Question.seen`) is all of
the question, `code` included, and its number: two that look the same on the
screen are two questions, and an approval is answered once. With words of your own
the hub then waits until the agent takes them, types them on one line and sends
them. A device asks again after each answer: the next question may stand there
already.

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
