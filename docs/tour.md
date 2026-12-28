# A tour by keyboard

Space is the leader. Press it and wait, and a panel shows what can follow. The
right end of the status line always has the keys that count now, `g?` the keys of
the place you are in, and `:` finds every command, by Vim's names too. So nothing
here has to be learnt by heart. [keys.md](keys.md) has all of it.

The mouse reaches everything as well, and `vim = false` in the
[configuration file](keys.md#the-configuration-file) makes the text field a plain
one.

## Start

`Space` `a` `n` asks for a folder. Type a few letters of its name (the ones you used
last come first; the others are looked for below your home folder), or a path, which
`Tab` completes. `Enter` starts what that folder ran last. `Ctrl-a` chooses another
agent, `Ctrl-o` its model, `Ctrl-e` the effort, and `Ctrl-g` gives it a working tree
of its own, so that several can work in one repository. `Ctrl-v` starts it beside
the window you are in, `Ctrl-x` below.

## Talk to it

A session is a conversation with a text field below it. What the agent writes
appears in it as it is written.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/conversation-dark.webp">
<img src="images/conversation-light.webp" width="760" alt="A conversation: your message, the agent's steps with one opened to show a load test, its reply with a formula and a table, and the text field">
</picture>
</p>

Write, and press `Enter`. `/` offers the agent's own commands, your skills among
them, and `@` files and other sessions. `Esc` goes to Normal mode: `dw`, `ci"` and
`u` edit your draft, `Ctrl-l` goes to the window on the right. `Ctrl-c` stops the
agent.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/commands-dark.webp">
<img src="images/commands-light.webp" width="760" alt="/m in the text field lists the matching commands of the agent, here Claude Code, with what each does">
</picture>
</p>

**When it asks**, the question takes the field's place with the whole command it is
about. `1` gives the first answer. `Enter` gives the one that is marked, and reads on
first while there is more than fits.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/question-dark.webp">
<img src="images/question-light.webp" width="760" alt="Claude Code asks whether it may run a command: the command, and three answers with their numbers">
</picture>
</p>

**What only the agent can show**, such as the picker of its `/model`, opens over the
conversation as its real terminal. `Space` `a` `c` turns the whole conversation into
that terminal, and back.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/popup-dark.webp">
<img src="images/popup-light.webp" width="760" alt="The model picker of Claude Code, in its own terminal, over the conversation">
</picture>
</p>

**Another model, another agent**: `Space` `a` `m`, or the names below the text field,
lists the models and efforts of an agent that runs. `Ctrl-a` in that list hands the
work to another agent, which gets the conversation to read.

## Read

Replies come with Markdown, formulas and pictures drawn, and finished steps folded
into a line. From Normal mode `Ctrl-d` and `/` scroll and search, and `Ctrl-k` goes up
to the messages:

- `{` and `}` move from one of yours to the next,
- `yy` copies a message, `yc` its code,
- `c` quotes what is selected in your next message,
- `Enter` opens the steps, and then what went into one and came out,
- `i` goes back down to write.

`Space` `a` `x` shows everything the agent did in the session, step by step.

## Check

`Space` `g` `d` shows what changed. `]c` is the next hunk, `gf` opens the file, `c` says
something to a line and adds it to your message. `q` goes up a step, `Ctrl-o` back to
where you were. `Space` `f` `f` finds a file, `Space` `f` `g` text in all of them.

There is no staging and no editor: tell the agent, or open yours in a shell.

## A shell

`Space` `t` `t` opens one in the same folder, and puts it away. `Esc` at its prompt lets
you walk through the output with Vim's motions and copy; `i` goes back. `Ctrl-\`
`Ctrl-n` leads out of any program, as in Neovim.

## Side by side

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/split-dark.webp">
<img src="images/split-light.webp" width="760" alt="The Mac app: sessions of two machines in the sidebar, a conversation with Claude Code, the changes it made beside it, and a shell below those">
</picture>
</p>

`Ctrl-w` `v` splits, and asks what comes there: `Enter` puts the session you were in
before beside this one. `Ctrl-h` `Ctrl-j` `Ctrl-k` `Ctrl-l` go from window to window in
Normal mode, `Ctrl-w` `c` closes one. `Space` `Tab` `Tab` makes a tab, `H` and `L` go
through them.

## Come back

`Space` `a` `a` goes to the next session that waits for you, `Space` `f` `b` finds any
session on any machine, by its name or by what was said in it, and `Space` `b` `b` goes
to the one before. `Space` `f` `r` finds every earlier conversation of your agents, those
from outside Miniphant too.

## Close without a second thought

`:q` closes a window, and its session goes on. `Space` `b` `d` ends a session, `Space` `b`
`u` opens it again where it stood, with its conversation, its model and what you had
not sent. Quitting the app stops nothing.

## Make it yours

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
