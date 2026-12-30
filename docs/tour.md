# A tour

What a day with Miniphant looks like, if you know Claude Code, Codex or another agent
from a terminal. Everything here can be clicked. The keys are named beside it, for a Mac
and then for Linux; `F1` lists them all in the app, and the right end of the status line
has those that count now. If you chose Vim's keyboard, [the same way with its
keys](#the-same-with-vims-keys) is further below.

## Start an agent

**New session** (`⌘N`, `Ctrl+Shift+N`) asks for a folder. Type a few letters of its name,
or a path, and press `Enter`: the agent that ran there last starts. Below the list you
choose another one, its model and how hard it thinks. *Working tree of its own* gives it
a copy of the repository on a branch, so that several can work on one project without
getting in each other's way.

## Talk to it

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/conversation-dark.webp">
<img src="images/conversation-light.webp" width="760" alt="A conversation: your message, the agent's steps with one opened to show a load test, its reply with a formula and a table, and the text field">
</picture>
</p>

A session is a conversation with a text field below it. Write, and press `Enter`;
`Shift+Enter` begins a new line. `/` offers the agent's own commands, your skills among
them, and `@` files and other sessions. Pictures and files can be dropped on the field.

`Esc` stops the agent, as in its terminal. It never touches what you wrote.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/commands-dark.webp">
<img src="images/commands-light.webp" width="760" alt="/m in the text field lists the matching commands of the agent, here Claude Code, with what each does">
</picture>
</p>

## When it asks

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/question-dark.webp">
<img src="images/question-light.webp" width="760" alt="Claude Code asks whether it may run a command: the command, and three answers with their numbers">
</picture>
</p>

The question comes up with the whole command it is about. Click an answer, or press its
number. If you are writing just then, your text stays and keeps the keyboard, so that no
`Enter` says yes by accident; `Esc` takes you to the question.

You need not watch for it. A session that waits is marked in the sidebar and on its tab,
you get a notification, and `⌘J` (`Ctrl+Shift+J`) goes there. If you are out, it is on
your phone, and can be answered from the notification.

## See what it did

- **The steps** it took are folded into a line. A click opens them, and then what went
  into one and came out.
- **The changes** (`⇧⌘G`, `Ctrl+Shift+G`), or a click on their numbers in the status line,
  show what is different in the project. Say something to a line with `⌥⌘M`
  (`Ctrl+Alt+M`), and it is added to your next message.
- **A file** is found by its name with `⌘P` (`Ctrl+Alt+P`), text in all of them with
  `⇧⌘F` (`Ctrl+Alt+F`), and something on show with `⌘F` (`Ctrl+Shift+F`).

`Esc` goes back to the conversation. There is no editor: tell the agent, or open yours in
a terminal.

## The agent is still itself

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/popup-dark.webp">
<img src="images/popup-light.webp" width="760" alt="The model picker of Claude Code, in its own terminal, over the conversation">
</picture>
</p>

Each one runs in its own interface, in a real terminal. What only it can show, such as
the picker of its `/model`, opens over the conversation. `⌘E` (`Ctrl+Alt+E`) turns the
whole conversation into that terminal, and back.

The names below the text field change the model, or hand the work to another agent, which
gets the conversation to read.

## Several at once

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/split-dark.webp">
<img src="images/split-light.webp" width="760" alt="The Mac app: sessions of two machines in the sidebar, a conversation with Claude Code, the changes it made beside it, and a shell below those">
</picture>
</p>

`⌘D` (`Ctrl+Shift+O`) puts another window to the right and asks what comes there, `⌥⌘N`
(`Ctrl+Alt+N`) opens a terminal in the same folder. `⌥⌘` or `Alt+Shift` with an arrow
goes from one to the other. In a terminal everything you type goes to the program.

`⌘K` (`Ctrl+Shift+K`) finds any session on any of your computers, by its name or by what
was said in it. *Earlier conversations* has those from before, from outside Miniphant
too.

## Leave the desk

Close a window, quit the app: the sessions go on. The computer has to be on for that, and
stays awake by itself while an agent works or waits for you
([more](install.md#a-computer-that-sleeps)).

Restart the computer, and they are there again once you are logged in: in the same
windows, each agent with its conversation. What was at work then has stopped. A notice
names it, and you say how it goes on.

**Add a phone** in the sidebar shows a code to scan. On the same network that is all; from
anywhere else it takes [Tailscale](reach.md) on the phone and the computer, for now:
**Use from anywhere** below the code leads you through it. [On the phone](phone.md) says what it can do.

*End session* in a session's menu is what ends one, and it can be opened again where it
stood, with its conversation and what you had not sent.

## Make it yours

Settings › Appearance has a dozen themes, and brings the colours and the font over from
Ghostty, iTerm2, Alacritty, kitty [and others](keys.md#importing-from-another-terminal).
Every command can have a key of your own in [one file](keys.md#the-configuration-file).

## The same with Vim's keys

You chose them at the first start, in Settings › Keys, or with *Change keyboard* in *All
commands*. Space is the leader. Press it and wait, and a panel shows what can follow. The
status line has the mode and the keys that count now, `g?` lists those of the place you
are in, and `:` finds every command, by Vim's names too.

### Start

`Space` `a` `n` asks for a folder. Type a few letters of its name (the ones you used
last come first; the others are looked for below your home folder), or a path, which
`Tab` completes. `Enter` starts what that folder ran last. `Ctrl-a` chooses another
agent, `Ctrl-o` its model, `Ctrl-e` the effort, and `Ctrl-g` gives it a working tree
of its own, so that several can work in one repository. `Ctrl-v` starts it beside
the window you are in, `Ctrl-x` below.

### Talk to it

A session is a conversation with a text field below it. What the agent writes
appears in it as it is written.

Write, and press `Enter`. `/` offers the agent's own commands, your skills among
them, and `@` files and other sessions. `Esc` goes to Normal mode: `dw`, `ci"` and
`u` edit your draft, `Ctrl-l` goes to the window on the right. `Ctrl-c` stops the
agent.

**When it asks**, the question takes the field's place with the whole command it is
about. `1` gives the first answer. `Enter` gives the one that is marked, and reads on
first while there is more than fits.

**What only the agent can show**, such as the picker of its `/model`, opens over the
conversation as its real terminal. `Space` `a` `c` turns the whole conversation into
that terminal, and back.

**Another model, another agent**: `Space` `a` `m`, or the names below the text field,
lists the models and efforts of an agent that runs. `Ctrl-a` in that list hands the
work to another agent, which gets the conversation to read.

### Read

Replies come with Markdown, formulas and pictures drawn, and finished steps folded
into a line. From Normal mode `Ctrl-d` and `/` scroll and search, and `Ctrl-k` goes up
to the messages:

- `{` and `}` move from one of yours to the next,
- `yy` copies a message, `yc` its code,
- `c` quotes what is selected in your next message,
- `Enter` opens the steps, and then what went into one and came out,
- `i` goes back down to write.

`Space` `a` `x` shows everything the agent did in the session, step by step.

### Check

`Space` `g` `d` shows what changed. `]c` is the next hunk, `gf` opens the file, `c` says
something to a line and adds it to your message. `q` goes up a step, `Ctrl-o` back to
where you were. `Space` `f` `f` finds a file, `Space` `f` `g` text in all of them.

There is no staging and no editor: tell the agent, or open yours in a shell.

### A shell

`Space` `t` `t` opens one in the same folder, and puts it away. `Esc` at its prompt lets
you walk through the output with Vim's motions and copy; `i` goes back. `Ctrl-\`
`Ctrl-n` leads out of any program, as in Neovim.

### Side by side

`Ctrl-w` `v` splits, and asks what comes there: `Enter` puts the session you were in
before beside this one. `Ctrl-h` `Ctrl-j` `Ctrl-k` `Ctrl-l` go from window to window in
Normal mode, `Ctrl-w` `c` closes one. `Space` `Tab` `Tab` makes a tab, `H` and `L` go
through them.

### Come back

`Space` `a` `a` goes to the next session that waits for you, `Space` `f` `b` finds any
session on any machine, by its name or by what was said in it, and `Space` `b` `b` goes
to the one before. `Space` `f` `r` finds every earlier conversation of your agents, those
from outside Miniphant too.

### Close without a second thought

`:q` closes a window, and its session goes on. `Space` `b` `d` ends a session, `Space` `b`
`u` opens it again where it stood, with its conversation, its model and what you had
not sent. Quitting the app stops nothing.

### Make it yours

`:colorscheme` shows each theme on the whole app as you go through the list, and `:Import`
brings the colours, the font and the split keys over from Ghostty, iTerm2, Alacritty, kitty
[and others](keys.md#importing-from-another-terminal). `:map`, `:set` and `:command` work
while it runs; what should stay goes into [one file](keys.md#the-configuration-file):

```toml
leader = "space"

[keys.normal]
"<leader>r" = ":vs<CR>:New claude<CR>"

[keys.insert]
"jk" = "insert.leave"
```
