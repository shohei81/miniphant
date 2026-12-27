# Keys

Everything the desktop apps do has a name, and every name can have keys. This
page has all of them, how the keys are shared with the agents, and the
configuration file. In the app, `<leader>?` shows the keys as they are now and
`<leader>fc` finds a command by its name.

Keys are written as Vim writes them: `<C-w>v` is `Ctrl-w`, then `v`;
`<leader>` is Space unless you choose another; `<D-l>` is Command-l on a Mac
and Super-l on Linux. Press the first key and wait, and a panel shows what can
follow. Numbers count as in Vim: `5j`, `<C-w>10>`.

## Whose keys are they

The status line says which mode the focused window is in, on a ground of the
mode's own colour. After it come the session, its branch and the lines changed
in its working tree; at the right the keys typed so far, how many sessions
wait for you, and the place in a text.

| Mode | When | Who gets the keys |
| --- | --- | --- |
| `INSERT` | You write in the composer, in an agent's own text field, or at a shell's prompt | Whoever you write to, but for the keys that send, delete and choose in the [composer](#the-composer) |
| `NORMAL` | The composer or an agent's text field is in Normal mode; an agent asks something; you left a shell with `Esc`; or the window shows a text, messages or the sidebar | The app takes what starts with `<leader>` or `<C-w>`. The rest edits the composer, or goes to the agent whose field it is |
| `VISUAL` | You select in a text or the composer | The app |
| `PROGRAM` | A program has the whole screen: an editor, a pager; or an agent's own screen is open over its conversation | The program, all of them; over a conversation all but `<C-w>` |

- **Agents** open as conversations, with a text field of the app's own below
  the messages, the same for each of them: the composer. `<leader>ac`
  changes to the agent's terminal and back.
- **In its terminal** an agent has the Vim mode of its own text field on (omp,
  Claude Code and Codex have one), so `Esc` leaves Insert and `i` returns. In
  Normal mode `dw`, `cc`, `p` and the rest are the agent's own. Your settings
  of the agent are not changed: it is on for that start only, and `vim =
  false` turns it off. A command under way is the agent's to its end: after
  `d`, `f` or `3`, a Space or `Ctrl-w` still goes to the agent.
- **An agent without a Vim mode** gets every key in its terminal. Use the
  [keys that work everywhere](#keys-that-work-everywhere).
- **Shells** have no such mode, so `Esc` at the prompt gives the keyboard to
  the app: the text stops, a cursor moves through it, scrollback included, and
  `y` copies. `i`, `a`, `q` or going to another window return to the live
  shell. If your shell has a Vi mode you want
  to keep, set `esc = "program"`.
- **Japanese and other input methods**: in Normal mode a key counts as the
  Latin letter on it, whether or not the input method is on. While it
  composes, its keys are its own.

## Windows and tabs

As in Vim, after `<C-w>`; `Ctrl` may still be held for the letter. Each also
works after `<leader>w`.

| Keys | Command | |
| --- | --- | --- |
| `<C-w>h` `j` `k` `l` | `window.left` `.down` `.up` `.right` | Go to the window there; from the outermost to the sidebar on that side; in a conversation, between the messages and the composer |
| `<C-w>w`, `<C-w>W` | `window.next`, `window.previous` | The next one, the previous one; `<C-w>3w` the third |
| `<C-w>p` | `window.last` | The one you were in before |
| `<C-w>s`, `<C-w>v` | `window.split`, `window.vsplit` | Split below, to the right: an empty window beside a session, the same text once more beside a text |
| `<C-w>c` or `<C-w>q` | `window.close` | Close it; the session goes on |
| `<C-w>o` | `window.only` | Close all others |
| `<C-w>H` `J` `K` `L` | `window.move_left` `_down` `_up` `_right` | Move it to that edge |
| `<C-w>>` `<` `+` `-` | `window.wider` `.narrower` `.taller` `.shorter` | Resize |
| `<C-w>=`, `<C-w>z` | `window.equal`, `window.zoom` | Even sizes; this one alone for a while |
| `<C-w>T` | `window.to_tab` | Move it to a tab of its own |
| `<leader><Tab><Tab>`, `<leader><Tab>d` | `tab.new`, `tab.close` | |
| `L`, `<C-w>gt` or `<leader><Tab>]` | `tab.next` | `L` where nothing else reads letters: in a text, the messages, the sidebar and the composer's Normal mode |
| `H`, `<C-w>gT` or `<leader><Tab>[` | `tab.previous` | `H` in the same places |
| `<leader>1` … `<leader>9` | `tab.1` … `tab.9` | |

With two windows or more in a tab, each has a line on top that says which
session it is, what it shows and the branch.

There may be as many tabs as you like. The bar shows as many as can be read
beside each other, the current one among them, and at its ends how many more
there are; a click there goes to the nearest, a secondary click lists them all.
Only the eight you were in last keep their terminals in the app: going to
another one attaches it again, which takes a moment and loses nothing.

## Agents, sessions and shells

| Keys | Command | |
| --- | --- | --- |
| `<leader>an` | `agent.new` | Start a session ([below](#starting-a-session)) |
| `<leader>aa` | `agent.waiting` | Go to the next session that waits for you |
| `<leader>ac` | `agent.chat` | Conversation or terminal, remembered for the session |
| `<leader>as` | `agent.stop` | Stop what the agent does |
| `<leader>a/` | `agent.commands` | Offer the agent's commands in the composer |
| `<leader>af` | `agent.attach` | Choose files to send along |
| `<leader>ap` | `agent.dialog` | The agent's own screen, over the conversation |
| `<leader>ax` | `agent.steps` | Execution: everything the agent did in this session |
| `<leader>at` | `agent.subagents` | The subagents of this session, and what each does ([below](#subagents)) |
| `<leader>ae` | `agent.take_back` | Put the last message that waits for its machine back into the composer |
| `<leader>am` | `agent.model` | Another model, effort or agent ([below](#another-model-or-another-agent)) |
| `<leader>az` | `agent.compact` | Write the command that shortens the agent's context ([below](#how-full-the-context-is)) |
| `<leader>ao` | `session.overview` | All sessions of all machines, in groups by what they do ([below](#the-overview)) |
| `<leader>fb` | `session.find` | Find a session on any machine, or an earlier conversation |
| `<leader>fr` | `session.resume` | Earlier conversations alone ([below](#ending-and-going-on)) |
| `<leader>au` | `session.reopen` | Open what ended last again |
| `<leader>al` | `session.last` | The session you were in before |
| `<leader>]`, `<leader>[` | `session.next`, `session.previous` | |
| `<leader>ar` | `session.rename` | |
| `<leader>aP` | `session.pin` | Pin it, or unpin it: a pinned session stands before the others of its machine, on every device |
| `<leader>ak` | `session.close` | End it, with every program in it; while it works, press it again to confirm; with a working tree of its own it asks what becomes of that ([below](#ending-and-going-on)) |
| `<leader>tn` | `terminal.new` | A new shell in the same folder, below |
| `<leader>tt` | `terminal.toggle` | Show or hide the session's shell |
| `<leader>tk` | `terminal.kill` | End the shell |

While the sidebar or the overview has the keyboard, `session.*` and
`terminal.kill` are about the session under its cursor. Sessions of the same name and agent on one
machine show their number beside the name.

### Starting a session

One line asks for a folder. Empty, it lists the one you are in and those you
used last; words search all known ones, those of `zoxide` and `ghq` included;
a path (`~/src/`, `/srv/`, `../`) is completed a folder at a time. Below the
list stands what will be started, each part with its key: the agent, its
model, the effort and, when you have several, the machine; and in a git
repository whether the session gets a working tree of its own.

| Key | |
| --- | --- |
| `Tab` | Take the completion |
| `Ctrl-w` | Take the last folder of the path away |
| `Ctrl-j`, `Ctrl-k`, `Ctrl-n`, `Ctrl-p`, `↓`, `↑` | Move in the list |
| `Enter` | Start it in this window |
| `Ctrl-v`, `Ctrl-x`, `Ctrl-t` | Start it to the right, below, in a new tab |
| `Ctrl-a` | Choose the agent |
| `Ctrl-o` | Choose the model |
| `Ctrl-e` | Choose the effort, when the model has some |
| `Ctrl-r` | Choose the machine, when there are several |
| `Ctrl-g` | A working tree of its own, on or off |
| `Ctrl-b` | Name its branch, while that is on |
| `Esc` | Never mind |

`Ctrl-a`, `Ctrl-o`, `Ctrl-e` and `Ctrl-r` list the choices in place of the
folders, the one in force ticked. The same key again goes to the next one,
typing searches them, `Enter` takes one and `Esc` none; both lead back to the
folder you were typing. A click on a part does the same. `Default` leaves the
choice to the agent.

`Enter` alone is mostly enough: a folder starts with what it ran last, a new
one with what you started last, and each agent keeps its model and effort. What
you choose in the panel holds for whatever folder you pick then. The machine is
that of the session you are in.

**A working tree of its own** (`Ctrl-g`) keeps the session apart from others at
work in the same repository: it starts on a branch of its own from the last
commit, in a folder beside the repository, `<repository>.worktrees/<branch>`.
What is not committed stays behind. `Ctrl-b` names the branch, a new one or one
that is checked out nowhere; without a name one is made up. It is off for each
new session. The part shows only for a folder known to be in a repository: one
of the list, one a path was completed to, a folder below either, or one where a
session works. When a start is refused, the next panel has the tree and its
branch as you chose them.

An agent that is not installed or not signed in stays in the list and says so:
`Enter` on it opens a terminal that installs it or signs you in.

`Ctrl-j`, `Ctrl-k`, `Ctrl-n`, `Ctrl-p`, `Enter`, `Ctrl-v`, `Ctrl-x` and `Ctrl-t`
do the same when you find a session, a file or text.

### Ending and going on

Nothing is lost when you end an agent: it keeps its conversation.

- `<leader>ak` ends the session here, `x` the one under the sidebar's cursor,
  `Ctrl-d` the one chosen among the sessions, and the button on a row of the
  sidebar that one. Its window goes too; the last one of all shows the session
  you were in before.
- A session that got a working tree of its own asks what becomes of that: `1` or
  `Enter` ends it and keeps the tree, `2` ends it and removes the tree, `j` and
  `k` choose, `Esc` ends nothing. A tree with changes that are not committed, or
  where another session works, is not removed; the status line says why, and the
  session goes on. The branch stays when it has commits of its own. What ended
  with its tree does not open again.
- `<leader>au` opens what ended last again, then the one before it, up to 25; in
  a window that says what has ended there, that one. An agent goes on with its
  conversation, with the model it had, as long as its harness lists it, and what
  you had written and not sent; a shell starts anew in its folder. A shell you
  left with `exit` stays away. What ended while the app was closed comes back
  too.
- `<leader>fr` lists the earlier conversations of Claude Code, Codex, omp, pi,
  opencode, Grok Build and Antigravity on your machines, also those you had
  outside of Miniphant, the one used last first. Type what it was about, the folder or the
  agent. One that a session has open leads there. `<leader>fb` has them below
  the sessions.
- Both also find what was said. From three letters on, a moment after the last key,
  every machine searches in what you and the agents said, and what it finds stands
  below the others under *In what was said*, each with the line and who said it. The
  words are taken as you type them, spaces too, in any case unless you type a
  capital. *There may be more* means that a machine did not get through all of it.

### The overview

`<leader>ao` lists the sessions of all machines in groups: those that wait for
you, those at work, those with subagents at work, those that finished since you
looked, and those at rest; last the machines that are not connected. A line has
the session's name and number, its agent, machine and branch, the lines it
changed, how full its context is, how many subagents work for it, since when it
is so, and what it asks, does or is about; a narrow window leaves out what
matters least. It changes by itself, and the cursor stays on its session.

It is a text, read with Vim's motions and searched with `/`, and has the keys of
the sidebar: `Enter`, `l`, `<C-v>`, `<C-x>` and `<C-t>` open the session, `x` ends
it, `r` renames it, `p` pins it, `a` starts one.

| Key | |
| --- | --- |
| `1` … `5` | Only this group; the same again, or `Esc`, shows all |
| `f` | The next group that has sessions, then all |
| `]]`, `[[` | The next group, the previous one |
| `q` | Back to the session it was opened over |

When it is open already, in whichever tab, `<leader>ao` goes there.

### Subagents

While agents work that a session's agent started, its row in the sidebar has their
number, and a line at the end of the conversation says how many there are. Click that
or press `<leader>at` for the list of all it started: each below the one that started
it, those at work first, with what it is to do, how it stands, its kind, what it does
now, and how long it has taken. It changes by itself, and is a text like the overview.

`Enter` opens the conversation of the one under the cursor, to read: you cannot write to
a subagent. In a conversation `gd` or the button at the end of the step leads to the one
that the step started, or to the list when it started several. `q` goes back to where
you came from.

The agent may rest while they work. `<leader>as` stops only the agent, never them. The
machine needs a Miniphant that tells of them; the status line says when it is too old.

### Another model or another agent

The row under the composer's text says which agent this is, its model and its
effort; a click on one of them lists the others. `<leader>am` lists the models,
and after one with several efforts those:

| Key | |
| --- | --- |
| `Enter` | Take the model, then its effort; only then does it change |
| `Ctrl-o`, `Ctrl-e`, `Ctrl-a` | The models, the efforts of this one, the other agents |
| `Esc` | Back, then never mind |

It counts for this session. Claude Code, Grok Build and Antigravity also take it
for their new ones, as they do when you type `/model` yourself.

Another agent takes the work over: it starts in the same folder, gets the
conversation so far as a file, and a message to go on with it stands in the
composer, for you to change and send. Before anything was said it just starts.
The agent that was here stays as it is, in the sidebar.

### How full the context is

After model and effort the row says how full the agent's context is: `42 %`, or
only its tokens, `84k`, when nothing tells how many the model takes. Pointing at
it shows both. From 80 % on it stands out and names the command that shortens
the context, `Context 85 % full · /compact`; in a narrow window only the
percentage stands there. A click on it, or `<leader>az` at any time, writes that
command into the composer, for you to send. When you are writing something, send
or clear it first.

## The composer

The field under a conversation. These keys are not in the configuration file.
What you write stays with its session until you send it, also when you go
elsewhere or quit. You can write to an agent while it starts: `Enter` then sends
the message as soon as it is there, wherever you are. When it does not start,
the message waits in the composer of the next one, for you to send.

It sends without a connection, too. The message then stands at the end of the
conversation and says *Sends once connected*; `<leader>ae` or the button beside it
puts it back into the composer, the last one first. One that waited for an hour, or
that the agent did not take, comes back there with the reason. What waits when you
quit is in the composer the next time.

**Insert**, where it starts:

| Key | |
| --- | --- |
| `Enter`, also with `Ctrl` or `Cmd` | Send |
| `Shift-Enter`, `Alt-Enter`, `Ctrl-j` | A new line |
| `Esc` | Normal mode |
| `Ctrl-w`, `Ctrl-u` | Delete the word, the line up to the cursor |
| `Ctrl-c` | Empty the field; when it is empty, stop the agent |
| `Ctrl-p` or `↑` in the first line, `Ctrl-n` or `↓` in the last | What you sent before |
| `Shift-Tab`, and `Ctrl` and `Alt` with letters a text field does not use, such as `Ctrl-o`, `Ctrl-t` and `Ctrl-r` | Go to the agent, for its own shortcuts |

**Offers.** `/` in the empty field lists the agent's own commands, yours and
those of its skills included; `@` finds another session of the same machine, by its
number, name, agent or title, or a file of the session's folder.
`Ctrl-j`, `Ctrl-k`, `Ctrl-n`, `Ctrl-p` and the arrows choose, `Tab` writes the
chosen one out, `Enter` runs a command or writes the other out. The hub reads
the commands from the agent's menu while it is at rest, so the first time there
may be none while it works; type the command and send it as always.

**Another session.** `@session:3` in a message has the agent read what session 3 of
that machine has changed since the last commit, and what was said in it: to review
it, or to go on from it. It works in commands such as `/review @session:3` and in
the first message of a new session, too; between backticks it is only a word.

**Files.** Paste or drop one, or `<leader>af`: it is brought to the session's
machine and sent with the message. `Backspace` in the empty field takes the last
one back. A click opens one in a window beside the conversation.

**Normal and Visual:**

| | |
| --- | --- |
| Motions | `h j k l`, `w b e W B E`, `0 ^ $`, `gg G`, `f F t T` with `;` `,`, `{ }`, with numbers |
| Operators | `d c y` with a motion, doubled, or with `i` and `a` before `w W p`, a quote or a bracket |
| Changes | `x X s S r ~ J D C Y p P`, `u`, `<C-r>`, `.` |
| Selecting | `v V`, `o` |
| To Insert | `i a I A o O` |
| `Enter` | Send |
| `k` past the first line, `j` past the last | What you sent before |
| `<C-d> <C-u> <C-f> <C-b>`, `/ ? n N` | Scroll and search the messages |
| `<C-w>k` | Go to the messages; `i` comes back |
| `Esc` with nothing under way | Stop the agent |

What `y` and `d` take is there for `p`; `y` also copies it to the clipboard.

With `vim = false` it is a plain text field without a Normal mode. `Esc` then
closes the offers, stops a working agent, or goes to the messages, where the
app's keys work and `i` comes back.

### When the agent asks

The question stands in the composer's place, with the agent's own answers and
what it says of each. When the agent asks whether it may do something, the
card shows the command or the change, and the refusal is red.

| Key | |
| --- | --- |
| `1` … `9` | Give that answer |
| `j` `k`, arrows, then `Enter` | Choose one, give it |
| `Tab` | The agent's own dialog instead |
| `<C-d> <C-u>` | Scroll the messages |

An answer that takes your own words opens a field of one line for them:
`Enter` gives them, `Esc` goes back to the answers. When the agent asks several
things at once, they come one after another. Where several answers may be
picked, each has a box, `☐` or `☑`: giving one ticks it, and the last row sends
them.

For half a second after you typed it takes no key, so a sentence you were
writing answers nothing.

### What the agent opens itself

A picker such as that of `/model`, settings, a question the hub cannot read:
the agent's real terminal appears over the conversation, and goes when the
agent closes it. Every key is the agent's then, except `<C-w>`, which begins
the app's window commands, and the
[keys that work everywhere](#keys-that-work-everywhere). A click beside it
puts it away. `<leader>ap` opens the agent's screen at any time; press `Esc`
twice in a row to leave it.

What you type right after the `Esc` or `Enter` that closes it waits for a
moment until the agent has done so, and then goes to the composer.

## Files, changes and texts

| Keys | Command | |
| --- | --- | --- |
| `<leader>ff` | `file.find` | Find a file of the session's folder by name |
| `<leader>fg` | `file.grep` | Find text in its files |
| `<leader>e` | `file.tree` | Its folder |
| `<leader>gd` | `diff.show` | What changed |

They open in the window you are in; `q` goes back to the session.

**Going through changes.** `c` asks what you have to say to the lines that are
selected, or to the line the cursor is on, and adds both to your message to the
agent, with the file and the line numbers. You stay where you are, so one can go
through a whole diff that way; then `q`, and send the message: an agent that
showed its terminal shows the conversation then. It works in files, in a
folder's list, in the messages and in a shell's text too: from a shell it goes
to the agent whose shell it is, or to the one in the same folder you were with
last.

Files, changes, a shell's text, the list of keys and conversations are read
with Vim's motions. Nothing can be edited: ask the agent, or open your editor
in a shell. To read a conversation, go to its messages with `Esc` and
`<C-w>k`; `i` returns to the composer. The message you went to with a key is
marked, and so is one you copy, for a moment.

What an agent did, its steps, folds into one line as soon as it is done:
`Read 2 files, ran 3 commands · 18 s`; what it does now stands below that.
`Enter` opens the line into one for each step, and `Enter` on a step shows what
went in and what came out.
`<leader>ax` shows the steps of the whole session without the talk, the newest
last; `q` goes back.

| Keys | Command | In a text | In a conversation |
| --- | --- | --- | --- |
| `h` `j` `k` `l`, arrows | `read.left` `.down` `.up` `.right` | A character, a line; in a list of files `h` goes to the folder above and `l` opens | `j` `k` go from step to step where steps are open, else scroll; `l` unfolds, `h` folds |
| `w` `b` `e` | `read.word` `.word_back` `.word_end` | Words; Japanese by its scripts | |
| `0` `^` `$` | `read.line_start` `.line_text` `.line_end` | In the line | |
| `gg` `G` | `read.top` `.bottom` | First and last line, or the line of that number | First message, end |
| `<C-d>` `<C-u>` | `read.half_down` `.half_up` | Half a page | The same |
| `<C-f>` `<C-b>` | `read.page_down` `.page_up` | A page | The same |
| `}` `{` | `read.next_paragraph` `.previous_paragraph` | Empty lines | Your next and previous message |
| `]]` `[[` | `read.next_message` `.previous_message` | The files of the changes | Messages |
| `]c` `[c` | `read.next_change` `.previous_change` | The hunks | |
| `/` `?`, `n` `N` | `read.search` `.search_back` `.next_match` `.previous_match` | Any case, unless you type a capital | The same |
| `*` | `read.search_word` | The word under the cursor | |
| `v` `V` | `read.select` `.select_lines` | Select | |
| `y` | `read.copy` | The selection, or what a motion passes: `yw`, `y3j` | The message |
| `yy`, `Y` | `read.copy_line` | Lines | The message or the step |
| `C` | `read.copy_all` | The whole text | |
| `yc` | `read.copy_code` | | Its code, with a number that block; what went into a step |
| `c` | `read.quote` | Say something to the selection or the line, for the agent | The same to the message or the step |
| `za` `zo` `zc`, `zR` `zM` | `read.toggle_fold` `.unfold` `.fold` `.unfold_all` `.fold_all` | | A turn's steps, or a step's input and output; all steps |
| `Enter`, `gf` | `read.open` | What the line names | The same as `za`; on a message with files, opens them beside it, with a number that one |
| `<C-v>` `<C-x>` `<C-t>` | `read.open_right` `.open_below` `.open_tab` | The same, elsewhere | The file a step read or changed, or the subagents it started |
| `gd` | `read.follow` | | The same in this window |
| `-` | `read.parent` | The folder above | |
| `f` | `read.group` | In the overview, the next group | |
| `r` | `read.reload` | Load it again | |
| `q` | `read.close` | Close it, or go back to the session | |
| `i` `a` | `read.type` | Back to the live shell | To the composer |

## Sidebar and app

| Keys | Command | |
| --- | --- | --- |
| `<leader>b` | `sidebar.toggle` | Show or hide the sidebar |
| `<leader>s` | `sidebar.focus` | Go to it: `j` `k` move, `/` lists only what matches, `l`, `Enter`, `<C-v>`, `<C-x>` and `<C-t>` open, `x` ends, `u` opens what ended last again, `r` renames, `p` pins or unpins, `a` starts one, `q` hides it, `Esc` goes back |
| | `sidebar.side` | Move it to the other side of the window |
| `<leader>fc` | `help.commands` | Find a command |
| `<leader>?` | `help.keys` | All keys |
| `<leader>,` | `app.settings` | Settings |
| | `app.config` | Open the configuration file in your editor |
| | `app.welcome` | The page of the first start again |
| `<leader>md` | `device.add` | Let a phone or computer in |
| `<leader>ma` | `machine.add` | Add a machine to this app |
| `<leader>mi` | `machine.doctor` | What may be wrong with the machine of this window ([below](#diagnostics)) |
| | `app.quit` | Quit; sessions go on |

**Letting one in** (`<leader>md`) shows a code. `c` copies its link, `w` changes
between typing and only watching, `n` makes a new code, `r` opens the settings
at how this machine is reached, and `Esc` closes it and takes the code back. Once
a device has come, it says which, and asks whether it is yours, and so gets all
your machines: `Enter` says yes, `Esc` or `n` leaves it at this one.

**Adding a machine** (`<leader>ma`) lists those nearby, the hosts of
`~/.ssh/config` and *Paste a link*; a link can be pasted into the line as well.
`Enter` chooses one, and then says yes to what is asked: that both screens show
the same digits, that a terminal may open, that Miniphant should be installed
there. If the other machine wants to come in here too, `Enter` connects one way
only and `b` both ways. If its user said that this computer is theirs, `Enter`
says so here, too, and `o` only opens its sessions. While macOS keeps Miniphant from the local network,
`Enter` opens the settings that allow it. `Esc` gives up. A host that is not in
the list can be typed, such as `ann@build-01`.

**When another machine asks to be let in**, a card says so over everything. Look
whether its screen shows the same digits: `y` allows it, `b` allows both ways
and `m` says that it is yours where that is offered, `n` refuses. It takes no key
until you have typed nothing for half a second.

**What you are asked about your devices**, whether to join those of another or to
give them a machine you added, comes up the same way and waits for the same
pause: `1` and `2` answer, `j` `k` and `Enter` do, `y` is the first answer, and
`n` and `Esc` are the last, which gives nothing away. `Enter` alone answers only
where one is marked.

Wherever a key or a click lets somebody in, it counts only once its button has
been on show for half a second.

### Diagnostics

`<leader>mi` shows what may be wrong with a machine and the way to it, also of
one that is not connected: the versions on both sides, how they are connected and
since when, why it was lost before, and what the hub says of its terminals, its
network and its sessions. It is of the machine of the window, or of the
sidebar's cursor; the settings lead to that of each device. It is a text as any
other, and is asked for again every five seconds while it is on show, but does
not change under a selection. `C`, or its button *Copy*, copies all of it. Its
first line says what is in it, so read that before you send it to somebody.

## Keys that work everywhere

Those of `[keys.always]` work in every mode, in an agent's text and in an
editor too. They must start with Ctrl, Alt, Command or Super, or a function
key, and are best ones no program wants. The apps start with the keys you
bound to Ghostty's splits
(`goto_split`, `new_split` and the like in its configuration), so the hands
that know them find the same in Miniphant. Yours in this file win.

## The configuration file

`~/.config/miniphant/config.toml` (or under `$XDG_CONFIG_HOME`), the same on
macOS and Linux. `app.config` opens it, and writes one with every setting
commented out when there is none. A change counts as soon as the file is
saved. Everything in it is optional; what is wrong is said in the app and
keeps its default, and the rest counts.

The app's settings (`<leader>,`) change the same file, one line at a time: your
order, your comments and everything else stay. A setting that stands there
commented out is uncommented in its place, and taking it back makes it a
comment again. While the file has a mistake that keeps it from being read,
nothing is written.

```toml
leader = "space"          # any key, or a chord such as "ctrl+a"
hint_ms = 400             # how long to hesitate before the hints show

[agents]
vim = true                # Vim's modes in the composer and in the agents' own text fields
view = "chat"             # or "terminal": how an agent opens

[appearance]
colors = "terminal"       # as your Ghostty configuration, "miniphant", or a theme
theme = "system"          # or "light", "dark"
opacity = 1.0             # how solid the window is, from 0 to 1
blur = 0                  # how far what is behind it is blurred; 20 is a good deal
font = "Menlo"            # of terminals, code and texts
font_size = 13            # in points
sidebar = "left"          # or "right"

[shell]
esc = "normal"            # or "program": Esc at a shell's prompt goes to the shell

[sound]                   # played when a session waits or is done; none by default
waiting = "~/sounds/request.mp3"
done = "~/sounds/done.mp3"

[keys.normal]             # while the app's keys work
"<leader>wl" = "window.right"
"<C-w>x" = ""             # takes a default away

[keys.always]             # everywhere, in an agent's text and in an editor too
"cmd+l" = "window.right"

[keys.reading]            # in a text, a conversation or the sidebar
"J" = "read.next_message"
```

A key is written `<C-w>v` or `ctrl+w`; `cmd` is Command on a Mac and Super on
Linux. The names are those of the tables above.

With `colors = "terminal"` the whole app, not only its terminals, takes the
colours of your Ghostty configuration and its theme. Without one, or with
`"miniphant"`, it has its own. A theme's name gives it that theme: `Tokyo
Night`, `Catppuccin`, `Gruvbox`, `Rosé Pine`, `Everforest`, `Solarized`,
`GitHub`, `One`, `Ayu`, `Kanagawa`, `Nord` or `Dracula`. `theme` then chooses
between its light and its dark colours; Nord and Dracula have only dark ones.
Hues of these themes that cannot be read on their ground, in terminals too, are
made darker or lighter until they can. The colours of your own Ghostty
configuration stay as they are in terminals.

`opacity`, `blur`, `font` and `font_size` are those of your Ghostty
configuration while the file does not set them. Its opacity counts only while
the app is light or dark as your Ghostty is: with a dark Ghostty that lets
something through, a light theme here is solid. An `opacity` in this file always
counts. When the window lets something through, the colours of the text, in
terminals too, are made stronger, so that it can be read over a white window and
over a black one.
