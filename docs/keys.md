# Keys

Everything the desktop apps do can be done with the mouse, from the menus and
from *All commands*, which finds everything by its name. Most of it has a key, too.

There are two keyboards. The first start asks which one you want, and *Settings →
Keys* changes it at any time:

- **[Standard](#the-standard-keyboard)**: letters are text, and the rest is as in
  any other app of your system. Nothing to learn.
- **[Vim](#vims-keyboard)**: Neovim's modes, motions and window commands,
  everywhere in the app.

If you used Miniphant before there was a choice, you have Vim's as ever.

## The standard keyboard

An iPad and an iPhone with a keyboard have the Mac's keys for what they can do, in the
menu bar and on the list that `⌘` shows while it is held: `⌘N`, `⌥⌘N`, `⌘K`, `⌘J`, `⌘F`,
`⌘P`, `⇧⌘G`, `⌘E`, `⌃⌘S`, `⌘[`, `⌘,`, `⌘W`, `⌥⌘←` `⌥⌘→` from column to column and `⌥⌘↑` `⌥⌘↓`
from session to session. For a [page](#in-a-page) they have `⌘O`, `⌘R`, `⌥⌘M`, `⌘[` and `⌘]`,
and `⌃⌘R`, which shows it as on a computer where there is little room. `Return` there is as
*Conversation* in Settings has it.

Letters are always text: no letter runs anything, wherever you are. What the app
does has the keys other apps use for it, and the menu and *All commands* have
everything there is. These are all the keys; `F1` lists them in the app. The last
column has the name by which a key can be [changed](#keys-of-your-own).

`Esc` goes back by one step and never touches what you wrote. The first of these
that applies is what it does: it closes the offers under the field, leaves a
selection or a search, closes the list or the text you opened, goes back to the
field, stops the agent that works. In a terminal it is the program's.

### Everywhere

In terminals, too. A terminal gets every other key, `Ctrl+C` and `Esc` among them.

| | On a Mac | On Linux | Command |
| --- | --- | --- | --- |
| New session | `⌘N` | `Ctrl+Shift+N` | `agent.new` |
| New terminal | `⌥⌘N` | `Ctrl+Alt+N` | `terminal.new` |
| Find session | `⌘K` | `Ctrl+Shift+K` | `session.find` |
| Next session that waits | `⌘J` | `Ctrl+Shift+J` | `waiting.next` |
| Open what ended last again | `⇧⌘T` | `Ctrl+Alt+Z` | `session.reopen` |
| All commands | `⇧⌘P` | `Ctrl+Shift+P` | `help.commands` |
| Search | `⌘F` | `Ctrl+Shift+F` | `read.search` |
| Find file | `⌘P` | `Ctrl+Alt+P` | `file.find` |
| Find text in files | `⇧⌘F` | `Ctrl+Alt+F` | `file.grep` |
| Changes | `⇧⌘G` | `Ctrl+Shift+G` | `diff.show` |
| Open a page | `⌘O` | `Ctrl+Alt+O` | `page.open` |
| Reload the page | `⌘R` | `Ctrl+Shift+R` | `page.reload` |
| The page as on a phone, or wide | `⌃⌘R` | `Ctrl+Alt+R` | `page.phone` |
| Conversation or terminal | `⌘E` | `Ctrl+Alt+E` | `agent.chat` |
| Show or hide sidebar | `⌃⌘S` | `Ctrl+Shift+B` | `sidebar.toggle` |
| New tab | `⌘T` | `Ctrl+Shift+T` | `tab.new` |
| Next tab | `⌘}` `⌃Tab` | `Ctrl+Tab` `Ctrl+Page Down` | `tab.next` |
| Previous tab | `⌘{` `⌃⇧Tab` | `Ctrl+Shift+Tab` `Ctrl+Page Up` | `tab.previous` |
| Close tab | `⇧⌘W` |  | `tab.close` |
| Tab 1 | `⌘1` … `⌘9` | `Alt+1` … `Alt+9` | `tab.1` … `tab.9` |
| Split right | `⌘D` | `Ctrl+Shift+O` | `window.vsplit` |
| Split below | `⇧⌘D` | `Ctrl+Shift+E` | `window.split` |
| Close window | `⌘W` | `Ctrl+Shift+W` | `window.close` |
| Go left | `⌥⌘←` | `Alt+Shift+←` `Ctrl+Alt+←` | `window.left` |
| Go right | `⌥⌘→` | `Alt+Shift+→` `Ctrl+Alt+→` | `window.right` |
| Go up | `⌥⌘↑` | `Alt+Shift+↑` `Ctrl+Alt+↑` | `window.up` |
| Go down | `⌥⌘↓` | `Alt+Shift+↓` `Ctrl+Alt+↓` | `window.down` |
| This window alone, or all | `⇧⌘↩` | `Ctrl+Shift+Enter` | `window.zoom` |
| Same size for all | `⌃⌘=` |  | `window.equal` |
| Narrower | `⌃⌘←` |  | `window.narrower` |
| Wider | `⌃⌘→` |  | `window.wider` |
| Shorter | `⌃⌘↑` |  | `window.shorter` |
| Taller | `⌃⌘↓` |  | `window.taller` |
| Back to where you were | `⌘[` |  | `jump.back` |
| Forward again | `⌘]` |  | `jump.forward` |
| All keys | `F1` | `F1` | `help.keys` |
| Settings | `⌘,` | `Ctrl+,` | `app.settings` |
| Quit Miniphant |  | `Ctrl+Shift+Q` | `app.quit` |

### While you write

| | On a Mac | On Linux | Command |
| --- | --- | --- | --- |
| Send | `Return` `⌘↩` | `Enter` `Ctrl+Enter` | `insert.send` |
| New line | `⇧↩` `⌥↩` `⌃J` | `Shift+Enter` `Alt+Enter` `Ctrl+J` | `insert.newline` |
| Close the offers, or stop the agent | `Esc` | `Esc` | `insert.leave` |
| Empty the field, or stop the agent | `⌃C` | `Ctrl+C` | `insert.clear` |
| What you sent before | `↑` `⌃P` | `↑` `Ctrl+P` | `insert.earlier` |
| What you sent after that | `↓` `⌃N` | `↓` `Ctrl+N` | `insert.later` |
| Write out the chosen offer | `Tab` | `Tab` | `insert.complete` |
| Delete the word before | `⌃W` | `Ctrl+W` | `insert.delete_word` |
| Delete to the start of the line | `⌃U` | `Ctrl+U` | `insert.delete_line` |
| The agent's next mode | `⇧Tab` | `Shift+Tab` | `agent.next_mode` |
| Page up | `Page Up` | `Page Up` | `read.page_up` |
| Page down | `Page Down` | `Page Down` | `read.page_down` |
| Next match | `F3` `⌘G` | `F3` | `read.next_match` |
| Previous match | `⇧F3` | `Shift+F3` | `read.previous_match` |

What you type in a conversation goes into the field, also when its messages have
the keyboard.

### In conversations, files and changes

An arrow with Shift selects, one without leaves the selection. In a conversation the
mouse does: from any text to any other, also over several messages. Two clicks select a
word, three a paragraph.

| | On a Mac | On Linux | Command |
| --- | --- | --- | --- |
| Left | `←` | `←` | `read.left` |
| Down | `↓` | `↓` | `read.down` |
| Up | `↑` | `↑` | `read.up` |
| Right | `→` | `→` | `read.right` |
| Select to the left | `⇧←` | `Shift+←` | `read.extend_left` |
| Select downwards | `⇧↓` | `Shift+↓` | `read.extend_down` |
| Select upwards | `⇧↑` | `Shift+↑` | `read.extend_up` |
| Select to the right | `⇧→` | `Shift+→` | `read.extend_right` |
| Next word | `⌥→` | `Ctrl+→` | `read.word` |
| Previous word | `⌥←` | `Ctrl+←` | `read.word_back` |
| Start of line | `Home` `⌘←` | `Home` | `read.line_start` |
| End of line | `End` `⌘→` | `End` | `read.line_end` |
| First line | `⌘↑` | `Ctrl+Home` | `read.top` |
| Last line | `⌘↓` | `Ctrl+End` | `read.bottom` |
| Page up | `Page Up` | `Page Up` | `read.page_up` |
| Page down | `Page Down` | `Page Down` | `read.page_down` |
| Next match | `F3` `⌘G` | `F3` | `read.next_match` |
| Previous match | `⇧F3` | `Shift+F3` | `read.previous_match` |
| Copy | `⌘C` | `Ctrl+C` `Ctrl+Shift+C` | `read.copy` |
| Quote to the agent | `⌥⌘M` | `Ctrl+Alt+M` | `read.quote` |
| Open | `Return` | `Enter` | `read.open` |
| Open to the right | `⌘↩` | `Ctrl+Enter` | `read.open_right` |
| Folder above | `⌫` | `Backspace` | `read.parent` |
| Load again | `F5` | `F5` | `read.reload` |
| Back, one step | `Esc` | `Esc` | `read.cancel` |
| Back to where you were |  | `Alt+←` | `jump.back` |
| Forward again |  | `Alt+→` | `jump.forward` |

### In a page

A [page](#pages) that is there has the keyboard: letters, arrows, `Return` and `Esc` are
its own, and so are `⌘C`, `⌘V` and `⌘A`, on Linux `Ctrl+C`, `Ctrl+V` and `Ctrl+A`. The keys
that work everywhere go on working, and so do *Quote to the agent*, *Load again*, *Next
match* and *Previous match* from the table above. On Linux `Alt+←` and `Alt+→` go back and
forward in it, on a Mac `⌘[` and `⌘]`. While nothing answers, `Return` asks the agent to
start the server and `Esc` goes back.

### In the sidebar

The arrows, `Enter` and `Esc` work as in a text, and a letter looks for a session
by its name.

| | On a Mac | On Linux | Command |
| --- | --- | --- | --- |
| Rename session | `F2` | `F2` | `session.rename` |
| End session | `⌦` `⌘⌫` | `Delete` | `session.close` |

### Lists to choose from

| | On a Mac | On Linux | Command |
| --- | --- | --- | --- |
| Next row | `↓` `⌃N` | `↓` `Ctrl+N` | `pick.next` |
| Previous row | `↑` `⌃P` | `↑` `Ctrl+P` | `pick.previous` |
| Half a page down | `Page Down` | `Page Down` | `pick.half_down` |
| Half a page up | `Page Up` | `Page Up` | `pick.half_up` |
| Take it | `Return` | `Enter` | `pick.open` |
| Open to the right | `⌘↩` | `Ctrl+Enter` | `pick.open_right` |
| Write it out | `Tab` | `Tab` | `pick.complete` |
| Delete the last word or folder | `⌃W` | `Ctrl+W` | `pick.delete_word` |
| Choose the agent | `⌃A` | `Alt+A` | `pick.agent` |
| Choose the model | `⌃O` | `Alt+M` | `pick.model` |
| Choose the effort | `⌃E` | `Alt+E` | `pick.effort` |
| Choose the machine | `⌃R` | `Alt+C` | `pick.machine` |
| A working tree of its own, or not | `⌃G` | `Alt+W` | `pick.worktree` |
| Name its branch | `⌃B` | `Alt+B` | `pick.branch` |
| Close | `Esc` `⌃C` | `Esc` | `pick.close` |

### When something is asked

A letter begins an answer in your own words, in the field. The four letters below
count only while the app itself asks about one of your devices.

| | On a Mac | On Linux | Command |
| --- | --- | --- | --- |
| Answer 1 | `1` … `9` | `1` … `9` | `card.1` … `card.9` |
| Next answer | `↓` | `↓` | `card.next` |
| Previous answer | `↑` | `↑` | `card.previous` |
| Half a page down, in a long one | `Page Down` | `Page Down` | `card.half_down` |
| Half a page up, in a long one | `Page Up` | `Page Up` | `card.half_up` |
| Give the chosen answer | `Return` | `Enter` | `card.answer` |
| The agent's own dialog | `Tab` | `Tab` | `card.dialog` |
| Yes, to what concerns your devices | `y` | `y` | `card.yes` |
| No, to what concerns your devices | `n` | `n` | `card.no` |
| Yes, both ways | `b` | `b` | `card.both` |
| It is one of mine | `m` | `m` | `card.own` |
| To the text field, or back to the question | `Esc` | `Esc` | `card.leave` |

## Vim's keyboard

The keys are those of Neovim wherever there is something like it here, and can be
changed the way Neovim lets one: in the [configuration file](#the-configuration-file),
by mode, or with `:map` while the app runs. The rest of this page has all of them
as they are before you change any.

The status line shows the four or five keys that count now, Space and a moment's
wait show what can follow, `g?` is a short page of the place you are in,
`<leader>?` all there are, and `:` finds every command by any of its names.

Keys are written as Vim writes them: `<C-w>v` is `Ctrl-w`, then `v`; `<leader>`
is Space unless you choose another; `<D-k>` is Command-k on a Mac and Super-k on
Linux. Numbers count as in Vim: `5j`, `<C-w>10>`, `3gt`.

## Whose keys are they

The status line says which mode the focused window is in, on a ground of the
mode's own colour. After it come the session, its branch and the lines changed
in its working tree; at the right the keys of the moment, those typed so far, how
many sessions wait for you with the key that leads to them, and the place in a
text.

| Mode | When | Who gets the keys |
| --- | --- | --- |
| `INSERT` | You write in the composer, in an agent's own text field, or at a shell's prompt | Whoever you write to, but for the [composer's own](#insert-mode) |
| `NORMAL` | The composer or an agent's text field is in Normal mode; an agent asks something; you left a terminal; or the window shows a text, messages or the sidebar | The app. In an agent's own text field only what starts with `<leader>` or `<C-w>`; the rest is the agent's |
| `VISUAL` | You select in a text, a list or the composer | The app |
| `COMMAND` | You typed `:` | The [line](#the-command-line) |
| `PROGRAM` | A program has the whole screen: an editor, a pager; an agent's own screen is open over its conversation; or you gave the keys to a page | The program, all of them but `<C-\><C-n>`; over a conversation `<C-w>` is the app's, too |

- **Agents** open as conversations, with a text field of the app's own below
  the messages, the same for each of them: the composer. `<leader>ac`
  changes to the agent's terminal and back.
- **In its terminal** an agent has the Vim mode of its own text field on (omp,
  Claude Code and Codex have one), so `Esc` leaves Insert and `i` returns. In
  Normal mode `dw`, `cc`, `p` and the rest are the agent's own. Your settings
  of the agent are not changed: it is on for that start only, and never with the
  standard keyboard. A command under way is the agent's to its end: after
  `d`, `f` or `3`, a Space or `Ctrl-w` still goes to the agent.
- **Out of any terminal**, whatever runs in it, leads `<C-\><C-n>`, as in
  Neovim: its text stops, scrollback included, the app's keys work, and `i`
  goes back. The first of the two waits for the second; if another key follows,
  the program gets both. An agent without a Vim mode gets every other key.
- **At a shell's prompt** `Esc` does the same. `Enter` then runs nothing; `i`, `a` or
  `q` return to the live shell. If your shell has a Vi mode you want to keep, set
  `esc = "program"`.
- **You find a terminal in the mode in which you left it**, however you come back to
  it: from a list with `q`, with `<C-o>`, from another window or tab. While its machine
  is away, may only be watched, or it is still starting, it is in Normal mode.
- **Japanese and other input methods**: in Normal mode a key counts as the
  Latin letter on it, whether or not the input method is on, and so do the name
  of a command after `:` and its numbers; what follows its first space can be
  written in Japanese. While it composes, its keys are its own.

**No reflex does harm.** `Esc` in Normal mode takes back what is begun and
nothing else: it stops no agent and closes nothing. `:q` and `:w` in Normal mode do
what you meant or say why there is nothing to do; in Insert mode they are text, as in Vim. A key that means nothing here
does nothing, and is never sent on to the agent. Whoever hesitates sees what can
follow, and nothing runs by itself.

**To close is not to end.** A window closes and its session goes on; a session
ends only when you say so, and `u` in the sidebar or `<leader>bu` brings it back.

## Normal mode

These work in the composer's Normal mode, in texts and messages, in the sidebar
and the overview, and in an empty window. Where a place has a key of its own for
something, that one counts there.

### The way back

| Keys | Command | |
| --- | --- | --- |
| `<C-o>` `<A-Left>` | `jump.back` | Back to the place this window showed before, at the line you left; with a number, that many |
| `<C-i>` `<Tab>` `<A-Right>` | `jump.forward` | Forward again |
| `<leader>bb` `<C-^>` `<C-6>` | `session.alternate` | The session you were in before this one, and back; with a count the one of that number |
| `m` | `mark.set` | And a letter: marks this session and place |
| `'` `` ` `` | `mark.go` | And that letter: goes there; `''` goes back |

`q` leads up from whatever you went to, and the head of the window says where to:
`‹ 1 miniphant`. From a file that is the changes or the folder you opened it from; from
those, the steps and the subagents it is the conversation of their session, whatever
you looked at in between. `<C-o>` goes back in time: every window has its own list of
places, with the cursor and the scroll of each: conversations, files, changes, the
overview. Going somewhere new drops what was ahead. A jump that lands in another window
or tab counts, too, so `<C-o>` comes back from the next session that waits. A mouse's
back and forward buttons do the same. Two clicks on a file, a folder or a session
listed there open it, as `Enter` does.

### While a machine is away

Changes and files load as soon as their machine is connected again. A new session, a
terminal, the end of a session or its undoing wait for it, too: the status line says
what waits for which machine, and `Esc` drops it. It is done where you asked for it, or
beside the window you are in by then, without taking the keyboard; the status line names
the key that leads there. A list, which needs the keyboard, comes when you are back in the
window you asked for it in, or press its key again.

What you start is on the machine of the window you are in, and in an empty one on the
machine you were on last, connected or not; never on another one because that is there.
*New session* offers the others by name.

### Windows

After `<C-w>` as in Vim; `Ctrl` may still be held for the letter. Each also works
after `<leader>w`.

| Keys | Command | |
| --- | --- | --- |
| `<C-w>h` `<C-h>` `<C-w>j` `<C-j>` `<C-w>k` `<C-k>` `<C-w>l` `<C-l>` | `window.left` `.down` `.up` `.right` | Go to the window there; from the outermost to the sidebar on that side; in a conversation, between the messages and the composer |
| `<C-w>w` `<C-w>W` | `window.next` `.previous` | The next one, the previous one; `<C-w>3w` the third |
| `<C-w>p` | `window.last` | The one you were in before |
| `<C-w>t` `<C-w>b` | `window.top` `.bottom` | The first, the last |
| `<C-w>s` `<leader>-` `<C-w>v` `<leader>\|` | `window.split` `.vsplit` | Split below, to the right, and choose what comes there ([below](#splitting)) |
| `<C-w>^` | `window.split_alternate` | Split, with the session you were in before, or the one of a count |
| `<C-w>n` | `window.new` | An empty window |
| `<C-w>c` `<C-w>q` `<leader>wd` | `window.close` | Close it; the session goes on |
| `ZZ` `ZQ` | `window.quit` | Back from a screen you went to, else close the window |
| `<C-w>o` | `window.only` | Close all others |
| `<C-w>x` | `window.exchange` | Swap with the next one |
| `<C-w>r` `<C-w>R` | `window.rotate_down` `.rotate_up` | All go one place on, or back |
| `<C-w>H` `<C-w>J` `<C-w>K` `<C-w>L` | `window.move_left` `.move_down` `.move_up` `.move_right` | Move it to that edge |
| `<C-w>>` `<C-Right>` `<C-w><lt>` `<C-Left>` `<C-w>+` `<C-Up>` `<C-w>-` `<C-Down>` | `window.wider` `.narrower` `.taller` `.shorter` | Resize; after one of those with `<C-w>`, `>` `<` `+` `-` alone go on |
| `<C-w>\|` `<C-w>_` | `window.widest` `.tallest` | As wide, as tall as can be |
| `<C-w>=` | `window.equal` | Even sizes |
| `<C-w>z` | `window.zoom` | This one alone for a while |
| `<C-w>T` | `window.to_tab` | Move it to a tab of its own |

With two windows or more in a tab, each has a line on top that says which
session it is, what it shows and the branch; with more than one machine it names that
first, and so does the status line. Closing the last one leaves the app
open and says so: `:qa` quits it.

### Tabs

| Keys | Command | |
| --- | --- | --- |
| `<C-w>gt` `<leader><Tab>]` `L` `gt` `]t` `<C-w>gT` `<leader><Tab>[` `H` `gT` `[t` | `tab.next` `.previous` | `3gt` goes to the third |
| `<leader><Tab><Tab>` `<leader><Tab>d` | `tab.new` `.close` |  |
| `<leader><Tab>f` `<leader><Tab>l` | `tab.first` `.last` |  |
| `<leader><Tab>o` | `tab.only` | Close all others |
| `<leader><Tab>r` | `tab.rename` | Give it a name of its own |
|  | `tab.move` | Move it to the end; `:tabmove 0` to the beginning |
| `<leader>1` `<leader>2` `<leader>3` `<leader>4` `<leader>5` `<leader>6` `<leader>7` `<leader>8` `<leader>9` | `tab.1` `.2` `.3` `.4` `.5` `.6` `.7` `.8` `.9` |  |

There may be as many tabs as you like. The bar shows as many as can be read
beside each other, the current one among them, and at its ends how many more
there are; a click there goes to the nearest, a secondary click lists them all.
Only the eight you were in last keep their terminals in the app: going to
another one attaches it again, which takes a moment and loses nothing.

### Sessions and shells

What Vim calls a buffer is a session here, so they are after `<leader>b`.

| Keys | Command | |
| --- | --- | --- |
| `<leader>fb` | `session.find` | Find a session on any machine, or an earlier conversation |
| `<leader>bl` | `session.overview` | All sessions of all machines, in groups by what they do ([below](#the-overview)) |
| `<leader>b]` `]b` `<leader>b[` `[b` | `session.next` `.previous` | The neighbours in the sidebar |
| `<leader>aa` `]q` `[q` | `waiting.next` `.previous` | The sessions that wait for you |
| `<leader>br` | `session.rename` |  |
| `<leader>bp` | `session.pin` | Pin it, or unpin it: a pinned session stands before the others of its machine, on every device |
| `<leader>bd` | `session.close` | End it, with every program in it ([below](#ending-and-going-on)) |
| `<leader>bw` | `session.close_tree` | End it and remove its working tree |
| `<leader>bo` | `session.close_others` | End the others of this machine that are at rest, after asking |
| `<leader>bu` | `session.reopen` | Open what ended last again, where it stood |
| `<leader>fr` | `session.resume` | Earlier conversations alone |
| `<leader>tn` | `terminal.new` | A new shell in the same folder, below |
| `<leader>tt` | `terminal.toggle` | Show or hide the session's shell |
| `<leader>tk` | `terminal.kill` | End the shell |

While the sidebar or the overview has the keyboard, `session.*` and `terminal.kill`
are about the session under its cursor.

Every session has a number, which stands beside its name and is what `:b 3` takes, as
does `3<leader>bb`. No two have the same, whichever machine they are on: a new one gets
the lowest that is free, and keeps it as long as it lives, also when you undo its end.
`mph` on a machine counts that machine's own sessions, so its numbers can be others.

### The agent

| Keys | Command | |
| --- | --- | --- |
| `<leader>an` `<leader>bn` | `agent.new` | Start a session ([below](#starting-a-session)) |
| `<C-c>` | `agent.interrupt` | Stop the agent, or take back what is begun; your draft stays |
| `<leader>as` | `agent.stop` | Stop what the agent does |
| `<S-Tab>` | `agent.next_mode` | What `Shift-Tab` does in the agent itself: its next mode |
| `<leader>ac` | `agent.chat` | Conversation or terminal, remembered for the session |
| `<leader>a/` | `agent.commands` | Offer the agent's commands in the composer |
| `<leader>af` | `agent.attach` | Choose files to send along |
| `<leader>ap` | `agent.dialog` | The agent's own screen, over the conversation |
| `<leader>ax` | `agent.steps` | Everything the agent did in this session |
| `<leader>at` | `agent.subagents` | The subagents of this session, and what each does ([below](#subagents)) |
| `<leader>ae` | `agent.take_back` | Put the last message that waits for its machine back into the composer |
| `<leader>am` | `agent.model` | Another model, effort or agent ([below](#another-model-or-another-agent)) |
| `<leader>az` | `agent.compact` | Write the command that shortens the agent's context ([below](#how-full-the-context-is)) |

### Files and changes

| Keys | Command | |
| --- | --- | --- |
| `<leader>ff` `<leader><Space>` | `file.find` | Find a file of the session's folder by name |
| `<leader>fg` `<leader>/` | `file.grep` | Find text in its files |
| `<leader>e` | `file.tree` | Its folder |
| `<leader>gd` | `diff.show` | What changed ([below](#going-through-changes)) |

They open in the window you are in; `q` goes back to the session.

### Pages

What the agent makes for a browser, to look at and to say what is wrong with it: a page
that a program serves on the session's machine, such as `http://localhost:5173`, or an HTML
file of its folder.

| Keys | Command | |
| --- | --- | --- |
| `<leader>o` | `page.open` | The pages of this session, those of the others on its machine, and the HTML files; or type a port, an address or a path |
|  | `page.reload` | Load the page here again, or the one beside; `r` in the page |
|  | `page.back` `.forward` | Back and forward in it, as `<C-o>` and `<C-i>` do first when you are in it |

A page opens beside the conversation when there is room, and in the window that has a page
of that session already. `Enter`, `gf` and `gx` on a message or a line that names one open it,
as does a click on the link. In the page the keys are the app's at first:

- `j` `k` `<C-d>` `<C-u>` `gg` `G` scroll, `/` `n` `N` search, `yy` copies the address, and `q`
  closes it;
- `i` gives the page the keys, to fill in a form or to turn slides, and `<C-\><C-n>` takes them
  back. A click into one of its text fields gives them, too;
- `c` tells the agent: a picture of the page and its address stand in your message, with what is
  selected in the page as a quote, and you write on in the field;
- `p` makes it as wide as a phone, and wide again; `gx` opens it in the browser; `Enter` shows
  the source of an HTML file.

While nothing answers there, `Enter` writes to the agent to start the server again, `r` tries
again, and the page comes by itself when there is one. A page from a file loads again when the
agent has changed files.

### The app

| Keys | Command | |
| --- | --- | --- |
| `:` | `line.open` | The [command line](#the-command-line) |
| `<leader>fc` | `help.commands` | All commands, by their titles; `Enter` takes the first |
| `g?` | `help.here` | The keys of the place you are in |
| `<leader>?` | `help.keys` | All keys |
| `<leader>s` | `sidebar.focus` | Go to the sidebar |
| `<leader>ub` | `sidebar.toggle` | Show or hide it |
|  | `sidebar.side` | Move it to the other side of the window |
| `<leader>uh` | `hints.toggle` | The keys of the moment in the status line, always or never |
| `<leader>uw` `<leader>ul` | `text.wrap` `.numbers` | Wrap long lines; line numbers |
| `<leader>ut` | `app.theme` | Light, dark or as the system |
| `<leader>,` | `app.settings` | Settings |
| – | `app.keyboard` | Change to the standard keyboard, or back |
|  | `app.config` | Open the configuration file in your editor |
|  | `app.import` | Bring the look and the keys of another terminal here |
|  | `app.welcome` | The page of the first start again |
| `<leader>md` | `device.add` | Let a phone or computer in ([below](#letting-one-in)) |
| `<leader>ma` | `machine.add` | Add a machine to this app ([below](#adding-a-machine)) |
| `<leader>mi` | `machine.doctor` | What may be wrong with the machine of this window ([below](#diagnostics)) |
| `<leader>qq` | `app.quit` | Quit; sessions go on |

`<leader>u` has the switches. Each is a setting and stays as you leave it.

### In the composer

In its Normal mode the composer is edited as a text in Vim. `d`, `c` and `y` take a
motion, themselves (`dd`), or `i` and `a` before `w`, `W`, `p`, a quote or a bracket:
`ciw`, `da"`.

| Keys | Command | |
| --- | --- | --- |
| `<CR>` `<C-CR>` `<D-CR>` | `insert.send` | Send |
| `h` `<Left>` `<BS>` `j` `<Down>` `k` `<Up>` `l` `<Right>` `<Space>` | `edit.left` `.down` `.up` `.right` | `k` past the first line and `j` past the last go through what you sent before |
| `w` `b` `e` | `edit.word` `.word_back` `.word_end` |  |
| `W` `B` `E` | `edit.big_word` `.big_word_back` `.big_word_end` | The same, by spaces |
| `0` `<Home>` `^` `$` `<End>` | `edit.line_start` `.line_text` `.line_end` |  |
| `gg` `G` | `edit.top` `.bottom` |  |
| `}` `{` | `edit.next_paragraph` `.previous_paragraph` |  |
| `f` `F` `t` `T` | `edit.find` `.find_back` `.till` `.till_back` | And a letter of the line |
| `;` `,` | `edit.find_again` `.find_reverse` |  |
| `d` `c` `y` | `edit.delete` `.change` `.copy` | And a motion |
| `D` `C` `Y` | `edit.delete_end` `.change_end` `.copy_line` |  |
| `x` `<Del>` `X` | `edit.delete_char` `.delete_before` |  |
| `s` `S` | `edit.substitute` `.substitute_line` |  |
| `r` | `edit.replace` | And a letter |
| `~` `J` | `edit.case` `.join` |  |
| `p` `P` | `edit.put` `.put_before` | What `y` and `d` took; `y` copies it to the clipboard, too |
| `u` `<C-r>` `.` | `edit.undo` `.redo` `.again` |  |
| `v` `V` | `edit.select` `.select_lines` |  |
| `i` `a` | `edit.insert` `.append` | To Insert mode |
| `I` `A` | `edit.insert_line` `.append_line` |  |
| `o` `O` | `edit.open_below` `.open_above` |  |
| `<Esc>` | `read.cancel` | Take back a number, an operator, the marks of a search |
| `<C-d>` `<C-u>` | `read.half_down` `.half_up` | Scroll the messages above |
| `<C-f>` `<PageDown>` `<C-b>` `<PageUp>` | `read.page_down` `.page_up` |  |
| `/` `?` `n` `N` | `read.search` `.search_back` `.next_match` `.previous_match` | Search them |

## Insert mode

The composer, the field under a conversation. Every other key writes.

| Keys | Command | |
| --- | --- | --- |
| `<CR>` `<C-CR>` `<D-CR>` | `insert.send` | Send |
| `<S-CR>` `<A-CR>` `<C-j>` | `insert.newline` |  |
| `<Esc>` | `insert.leave` | Normal mode |
| `<C-w>` `<C-u>` | `insert.delete_word` `.delete_line` | The word, the line up to the cursor |
| `<C-c>` | `insert.clear` | Empty the field; `u` in Normal mode brings it back. When it is empty, stop the agent |
| `<C-p>` `<Up>` `<C-n>` `<Down>` | `insert.earlier` `.later` | What you sent before, from the first and the last line; with offers open, choose |
| `<Tab>` | `insert.complete` | Write the chosen offer out |
| `<S-Tab>` | `agent.next_mode` | The agent's next mode |

`Ctrl` and `Alt` with letters a text field does not use, such as `Ctrl-o`, `Ctrl-t`
and `Ctrl-r`, go to the agent, for its own shortcuts.

What you write stays with its session until you send it, also when you go
elsewhere or quit. You can write to an agent while it starts: `Enter` then sends
the message as soon as it is there, wherever you are. When it does not start,
the message waits in the composer of the next one, for you to send.

It sends without a connection, too. The message then stands at the end of the
conversation and says *Sends once connected*; `<leader>ae` or the button beside it
puts it back into the composer, the last one first. One that waited for an hour, or
that the agent did not take, comes back there with the reason. What waits when you
quit is in the composer the next time.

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

## Visual mode

While something is selected, motions extend it and operators take it. In a conversation
the mouse selects, from any text to any other: `y` copies that as plain text, as `⌘C` and
on Linux `Ctrl+Shift+C` do, `c` quotes it and `Esc` drops it. Besides those:

| Keys | Command | |
| --- | --- | --- |
| `i` `a` | `edit.inside` `.around` | And `w`, `W`, `p`, a quote or a bracket: select that, in the composer |
| `o` | `edit.other_end` | To the other end of the selection |
| `d` | `session.close` | End the selected sessions, in the sidebar and the overview |

## In every terminal

| Keys | Command | |
| --- | --- | --- |
| `<C-\><C-n>` | `terminal.leave` | To the app's Normal mode, out of whatever runs there |

What you add to `[keys.terminal]` works in every mode, in an agent's text and in an
editor too. Such a key must start with Ctrl, Alt, Command or Super, or a function
key, and is best one no program wants. The keys another terminal works its splits
with come here with [an import](#importing-from-another-terminal), so the hands that
know them find the same in Miniphant.

`window_keys = true` under `[terminal]` lets `<C-h>`, `<C-j>`, `<C-k>` and `<C-l>` move
between windows from terminals, too. A program then no longer gets them: a shell
clears its screen with `<C-l>`.

**On a Mac** these are there as well:

| Keys | Command | |
| --- | --- | --- |
| `<D-n>` | `agent.new` |  |
| `<D-A-n>` | `terminal.new` |  |
| `<D-k>` | `session.find` |  |
| `<D-S-t>` | `session.reopen` |  |
| `<D-A-Up>` `<D-A-Down>` | `session.previous` `.next` |  |
| `<D-j>` | `waiting.next` |  |
| `<D-e>` | `agent.chat` |  |
| `<D-d>` `<D-S-d>` | `window.vsplit` `.split` |  |
| `<D-w>` | `window.close` |  |
| `<D-A-Left>` `<D-A-Right>` | `window.left` `.right` |  |
| `<D-S-CR>` `<D-C-=>` | `window.zoom` `.equal` |  |
| `<D-C-Left>` `<D-C-Right>` | `window.narrower` `.wider` |  |
| `<D-C-Up>` `<D-C-Down>` | `window.shorter` `.taller` |  |
| `<D-t>` `<D-S-w>` | `tab.new` `.close` |  |
| `<D-{>` `<D-}>` | `tab.previous` `.next` |  |
| `<D-[>` `<D-]>` | `jump.back` `.forward` |  |
| `<D-p>` `<D-S-f>` | `file.find` `.grep` |  |
| `<D-S-g>` | `diff.show` |  |
| `<D-o>` `<D-r>` | `page.open` `.reload` |  |
| `<D-C-r>` | `page.phone` |  |
| `<D-C-s>` | `sidebar.toggle` |  |
| `<D-S-p>` | `help.commands` |  |
| `<D-,>` | `app.settings` |  |

## Texts and conversations

Files, changes, a shell's text, the list of keys and conversations are read
with Vim's motions. Nothing can be edited: ask the agent, or open your editor
in a shell. To read a conversation, go to its messages with `<C-k>`; `i` returns to
the composer. The message the keyboard is on is marked.

| Keys | Command | |
| --- | --- | --- |
| `h` `<Left>` `j` `<Down>` `k` `<Up>` `l` `<Right>` | `read.left` `.down` `.up` `.right` | A character, a line. In a list of files `h` goes to the folder above and `l` opens. In a conversation `j` and `k` go from step to step where steps are open, else scroll; `l` unfolds, `h` folds |
| `w` `b` `e` | `read.word` `.word_back` `.word_end` | Words; Japanese by its scripts |
| `0` `<Home>` `^` `$` `<End>` | `read.line_start` `.line_text` `.line_end` |  |
| `gg` `G` | `read.top` `.bottom` | First and last line, or the line of that number; the first message, the end |
| `<C-d>` `<C-u>` | `read.half_down` `.half_up` |  |
| `<C-f>` `<PageDown>` `<C-b>` `<PageUp>` | `read.page_down` `.page_up` |  |
| `}` `{` | `read.next_paragraph` `.previous_paragraph` | Empty lines; in a conversation what you said |
| `]]` `[[` | `read.next_message` `.previous_message` | Messages, or the files of the changes |
| `]c` `[c` | `read.next_change` `.previous_change` | The hunks |
| `/` `?` `n` `N` | `read.search` `.search_back` `.next_match` `.previous_match` | Any case, unless you type a capital |
| `*` | `read.search_word` | The word under the cursor |
| `v` `V` | `read.select` `.select_lines` |  |
| – | `read.extend_left` `.extend_down` `.extend_up` `.extend_right` | Select in one direction: the standard keyboard's arrows with Shift |
| `y` | `read.copy` | The selection, or what a motion passes: `yw`, `y3j` |
| `yy` `Y` | `read.copy_line` | Lines; the message or the step |
| `yc` | `read.copy_code` | A message's code, with a number that block; what went into a step |
| `C` | `read.copy_all` | The whole text |
| `c` | `read.quote` | Say something to the selection, the line or the message, for the agent; in a page [show it to him](#pages) |
| `za` `zo` `zc` `zR` `zM` | `read.toggle_fold` `.unfold` `.fold` `.unfold_all` `.fold_all` | A turn's steps, or a step's input and output; all steps |
| `<CR>` `gf` | `read.open` | What the line names; the same as `za` on steps; a message's files or the page it names, with a number that one |
| `p` | `page.phone` | In a page: as on a phone, and wide again |
| `<C-v>` `<C-x>` `<C-t>` | `read.open_right` `.open_below` `.open_tab` | The same, elsewhere; from a step the file it read or changed, or the subagents it started |
| `gd` | `read.follow` | The same in this window |
| `gx` | `read.link` | The link under the cursor, or the next in the line; in a message with a number that one. From a page the browser opens it |
| `K` | `read.peek` | What stands under the cursor: a step's input and output, what changed in a file, a session's facts |
| `-` | `read.parent` | The folder above |
| `r` | `read.reload` | Load it again |
| `q` | `read.close` | Up to what this belongs to ([above](#the-way-back)) |
| `i` `a` | `read.type` | Back to the live shell; to the composer |

What an agent did, its steps, folds into one line as soon as it is done:
`Read 2 files, ran 3 commands · 18 s`; what it does now stands below that.
`Enter` opens the line into one for each step, and `Enter` on a step shows what
went in and what came out. `<leader>ax` shows the steps of the whole session without
the talk, the newest last; `q` goes back.

### Going through changes

`c` asks what you have to say to the lines that are selected, or to the line the
cursor is on, and adds both to your message to the agent, with the file and the line
numbers. You stay where you are, so one can go through a whole diff that way; then
`q`, and send the message: an agent that showed its terminal shows the conversation
then. It works in files, in a folder's list, in the messages and in a shell's text
too: from a shell it goes to the agent whose shell it is, or to the one in the same
folder you were with last.

## The sidebar and the overview

Vim's motions move in them, `/` lists only what matches in the sidebar and searches
in the overview, and `<C-v>`, `<C-x>` and `<C-t>` open to the right, below and in a tab.

| Keys | Command | |
| --- | --- | --- |
| `<CR>` `l` `<Right>` `o` | `read.open` | Open the session |
| `a` | `agent.new` | Start one |
| `r` | `session.rename` |  |
| `p` | `session.pin` |  |
| `dd` `x` | `session.close` | End it; `3dd` ends three, and `V`, a motion and `d` those selected |
| `u` | `session.reopen` | Open what ended last again |
| `g1` `g2` `g3` `g4` `g5` | `group.1` `.2` `.3` `.4` `.5` | In the overview, only this group; the same again, or `Esc`, shows all |
| `f` | `group.next` | The next group that has sessions, then all |
| `q` | `read.close` | Back |

`Esc` in the sidebar goes back to the window, and `q` hides it as well. In a window left
empty `u` opens the session again that ended there, `a` starts another, and `q` goes back or
closes it.

### The overview

`<leader>bl` lists the sessions of all machines in groups: those that wait for
you, those at work, those with subagents at work, those that finished since you
looked, and those at rest; last the machines that are not connected. A line has
the session's name and number, its agent, machine and branch, the lines it
changed, how full its context is, how many subagents work for it, since when it
is so, and what it asks, does or is about; a narrow window leaves out what
matters least. It changes by itself, and the cursor stays on its session. `]]` and
`[[` go from group to group.

When it is open already, in whichever tab, `<leader>bl` goes there.

## Lists with a field

What finds sessions, files, text and commands, chooses a folder, a model or a machine,
and the command line, too. Every other key writes.

| Keys | Command | |
| --- | --- | --- |
| `<C-n>` `<C-j>` `<Down>` `<C-p>` `<C-k>` `<Up>` | `pick.next` `.previous` |  |
| `<C-d>` `<C-u>` | `pick.half_down` `.half_up` | Scroll |
| `<CR>` | `pick.open` | Take it, in this window |
| `<C-v>` `<C-s>` `<C-x>` `<C-t>` | `pick.open_right` `.open_below` `.open_tab` | To the right, below, in a new tab |
| `<C-x>` | `pick.end` | Among sessions: end the one chosen, and the list stays |
| `<Tab>` | `pick.complete` | Write it out; a path one folder at a time |
| `<C-w>` | `pick.delete_word` | The last word, or the last folder of a path |
| `<C-a>` `<C-o>` `<C-e>` `<C-r>` | `pick.agent` `.model` `.effort` `.machine` | When starting a session or changing its model: choose one of these |
| `<C-g>` `<C-b>` | `pick.worktree` `.branch` | When starting one: a working tree of its own, and the name of its branch |
| `<Esc>` `<C-c>` | `pick.close` | Never mind |

Among sessions `<C-x>` ends and only `<C-s>` opens below; in all others both open
below.

## When something is asked

The question stands in the composer's place, or over it while you write, with the agent's own answers and
what it says of each. When the agent asks whether it may do something, the
card shows the command or the change, and the refusal is red. Where the whole
of it stands on the agent's own screen alone, the card begins with the offer to
show it, which is chosen first.

| Keys | Command | |
| --- | --- | --- |
| `1` `2` `3` `4` `5` `6` `7` `8` `9` | `card.1` `.2` `.3` `.4` `.5` `.6` `.7` `.8` `.9` | Give that answer |
| `j` `<Down>` `<C-n>` `k` `<Up>` `<C-p>` | `card.next` `.previous` | Choose one |
| `<C-d>` `<PageDown>` `<C-u>` `<PageUp>` | `card.half_down` `.half_up` | Half a page down or up, where the command or the text is too long to be on show at once |
| `<CR>` | `card.answer` | Give the one chosen; before all of what is asked was on show, read on by a page |
| `<Tab>` | `card.dialog` | The agent's own dialog instead |
| `y` `n` | `card.yes` `.no` | Where it is about your devices |
| `b` `m` | `card.both` `.own` | Where that is offered: let both in; it is one of mine |
| `<Esc>` `<C-c>` | `card.leave` | Leave it without an answer, where that is possible |

It takes only these keys, `:`, and what starts with `<leader>` or `Ctrl`. For half a
second after you typed anything else it takes none at all, so a `:q` out of habit
answers nothing.

While you write, it leaves you the keys: the card stands over the field, which
stays where it is as long as there is text in it. `Esc` goes to the card, and from
there back to the text. `Enter` in the field sends the message as soon as the
question is answered. In the agent's own terminal and on its own screen the
machine itself keeps such keys from a question; `Esc` and `<C-c>` always go
through. A question that has just come up, also one after another,
takes an answer only after half a second without a key, and a click after half a
second.

An answer that takes your own words opens a field of one line for them:
`Enter` gives them, `Esc` goes back to the answers. When the agent asks several
things at once, they come one after another. Where several answers may be
picked, each has a box, `☐` or `☑`: giving one ticks it, and the last row sends
them.

### What the agent opens itself

A picker, settings, a question the hub cannot read: a line over the composer says
that the agent shows something of its own, and `Tab` or a click on it opens the
agent's real terminal over the conversation. Until then no key goes to the agent.
After a command you send, such as `/model`, its picker comes up by itself. It goes
when the agent closes it. Every key is the agent's then, except `<C-w>`, which begins
the app's window commands, and [those of every terminal](#in-every-terminal). A
click beside it puts it away. `<leader>ap` opens the agent's screen at any time;
`<C-\><C-n>`, or `Esc` twice in a row, leaves it.

What you type right after the `Esc` or `Enter` that closes it waits for a
moment until the agent has done so, and then goes to the composer.

## The command line

`:` opens it wherever the app has the keys, on a question, in the sidebar and in an
empty window too. The commands that match stand below it, found by Vim's names, by
their own (`session.rename`), by their titles, and by what people call them:
*kill*, *back*, *dark*. Each row has the command's keys, so they are learnt by the way.
`Tab` completes, arguments as well; `<C-n>` and `<C-p>` choose, and go through what
you ran before while the line is empty; `Esc`, or `Backspace` in the empty line,
closes it.

`Enter` runs the line when it begins with a command: one of the names below, a
command's own or yours. It runs a row under it only when you went there with `<C-n>`, an
arrow or the pointer. Whatever else it is, and when a session, a file, an agent, a model
or a setting of that name is not there, nothing happens: the line stays, and says what is
wrong and what is called nearly so.

| Line | |
| --- | --- |
| `:q[uit]` `:clo[se]` `:wq` `:x[it]` `:exi[t]` `:hid[e]` | Back from a screen you went to, else close the window |
| `:qa[ll]` `:quita[ll]` `:wqa[ll]` `:xa[ll]` | Quit; sessions go on |
| `:w[rite]` `:wa[ll]` `:up[date]` | Says that nothing has to be saved |
| `:bd[elete]` | End the session, or those named: `:bd 3 api`; `:bd!` also while it works |
| `:bw[ipeout]` | The same, and remove its working tree. `:%bd` and `:%bw` are about every session of this machine, and ask |
| `:b[uffer]` | `:b 3`, `:b api`: go to that session; `:b#` the one before; alone, find one |
| `:bn[ext]` `:bp[revious]` `:bN[ext]` `:bf[irst]` `:br[ewind]` `:bl[ast]` | The neighbours, the first, the last |
| `:ls` `:buffers` `:files` | The overview |
| `:e[dit]` | `:e src/main.rs` opens a file, `:e#` the session before; alone, load this again |
| `:fin[d]` | Find files by name |
| `:gr[ep]` `:vim[grep]` | Find text in files |
| `:vs[plit]` `:vne[w]` `:sp[lit]` `:new` `:sv[iew]` | Split, and choose what comes there, or name it: `:vs 3`, `:sp README.md` |
| `:vert[ical]` | Before one of these or `:resize`: to the right, the width |
| `:res[ize]` | `:res 20` lines high, `:res +5`, `:res -5`; alone, as high as can be |
| `:winc[md]` | `:winc h` is `<C-w>h` |
| `:on[ly]` | Close the other windows |
| `:tabnew` `:tabe[dit]` | A new tab, with a session or a file if you name one |
| `:tabn[ext]` `:tabp[revious]` `:tabN[ext]` `:tabfir[st]` `:tabr[ewind]` `:tabl[ast]` | |
| `:tabc[lose]` `:tabo[nly]` `:tabm[ove]` `:tabrename` | `:tabm 0` moves it to the beginning, `:tabrename api` names it |
| `:te[rminal]` | A shell; `:te cargo test` and `:!cargo test` run that in one |
| `:cope[n]` `:cn[ext]` `:cp[revious]` `:cN[ext]` | The sessions that wait: all, the next, the one before |
| `:h[elp]` | All keys; `:h split` at that word, `:h :q` at that name of the line |
| `:marks` `:ju[mps]` `:his[tory]` `:reg[isters]` | Your marks, the places this window showed, the lines you ran, what you copied last |
| `:mes[sages]` | What the machines said when something went wrong, in their words |
| `:noh[lsearch]` | Take the marks of the search away |
| `:se[t]` | `:se` lists the settings, `:se theme=dark` changes one, `:se wrap`, `:se nowrap`, `:se wrap!` switch, `:se theme?` tells |
| `:colo[rscheme]` | `:colo nord`: the app's colours |
| `:map` `:nm[ap]` `:vm[ap]` `:xm[ap]` `:im[ap]` `:tma[p]` | [Keys](#while-it-runs) for as long as the app runs; alone, the list of all with where each comes from |
| `:no[remap]` `:nn[oremap]` `:vn[oremap]` `:xn[oremap]` `:ino[remap]` `:tno[remap]` | The same: what keys stand for is never mapped again |
| `:unm[ap]` `:nun[map]` `:vu[nmap]` `:xu[nmap]` `:iu[nmap]` `:tunma[p]` | Take one away |
| `:com[mand]` `:delc[ommand]` | A command of your own: `:com Review :vs<CR>:New claude<CR>`; take it away |
| `:u[ndo]` | Open what ended last again, or take back what was just imported |
| `:checkh[ealth]` | [Diagnostics](#diagnostics) |
| `:New` `:Model` | A session with `:New claude`; `:Model opus` changes the model |
| `:Import` | Bring the look and the keys of another terminal here, or of a file; alone: what there is |
| `:Stop` `:Compact` `:Chat` `:Steps` `:Subagents` `:Diff` `:Files` `:Settings` `:Config` | As the commands of these names |
| `:Attach` | `:Attach shot.png` sends that file along |
| `:Rename` `:Pin` | `:Rename api` names the session |

`:12` goes to that line of a text and `:$` to the last. A command's own name works,
too, with a number before it: `:3 tab.next`.

## More about

### Starting a session

One line asks for a folder. Empty, it lists the one you are in and those you
used last; words search those, the ones of `zoxide` and `ghq`, and what is below your
home folder ([terminals.md](terminals.md#starting-a-session));
a path (`~/src/`, `/srv/`, `../`) is completed a folder at a time. Below the
list stands what will be started, each part with its key: the agent, its
model, the effort and, when you have several, the machine; and in a git
repository whether the session gets a working tree of its own.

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

An agent that has to be installed or signed in to first stays in the list, with
*Install* or *Sign in* beside it: `Enter` opens a terminal that does it.

### Splitting

A split asks what comes into it, in the new window itself: first the session you were
in before, then the others, a new session, a shell and earlier conversations. `Enter`
fills the window, `Esc` takes the split back, and so do the keys that lead to another
window, such as `<C-w>h` and `<C-h>`, which go there. So `<C-w>v` and `Enter` put the last two
sessions side by side. Beside a text the split shows the same text once more.

`Enter` on a session in any list fills the window you are in when that is empty, also
when the session was on show elsewhere: it moves here. From a window with something in
it, `Enter` goes to where the session is on show, and `<C-o>` comes back.

### Ending and going on

Nothing is lost when you end an agent: it keeps its conversation.

- `<leader>bd` and `:bd` end the session here, `dd` the one under the cursor of the
  sidebar or the overview, `Ctrl-x` the one chosen in the list that finds sessions,
  and the button on a row of the sidebar that one. The window stays and shows the
  session that was there before. While it works, the first press says so and the
  second, for the same session, ends it.
- A session that got a working tree of its own asks what becomes of that: `1` ends
  it and keeps the tree, `2` ends it and removes the tree, `j` and `k` choose. `Esc`,
  and `Enter` alone, let it go on. A tree with changes that are not committed, or
  where another session works, is not removed; the status line says why, and the
  session goes on. The branch stays when it has commits of its own.
- `<leader>bu`, `u` in the sidebar and the overview, and `:u` open what ended last again,
  then the one before it, up to 25; in a window that says what has ended there, that one.
  It comes back into the window, split and tab where it stood, with its number and its
  working tree. An agent goes on with its conversation, with the model it had, as long as
  its harness lists it, and what you had written and not sent; a shell starts anew in its
  folder. A shell you left with `exit` stays away. What ended while the app was closed
  comes back too.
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
and after one with several efforts those. `Enter` takes the model, then its effort; only
then does it change. `Ctrl-o`, `Ctrl-e` and `Ctrl-a` list the models, the efforts of
this one and the other agents.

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

### Letting one in

`<leader>md` shows a code. `c` copies its link, `w` changes
between typing and only watching, `n` makes a new code, `r` opens the settings
at how this machine is reached, and `Esc` closes it and takes the code back. Once
a device has come, it says which, and asks whether it is yours, and so gets all
your machines: `Enter` says yes, `Esc` or `n` leaves it at this one.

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

### Adding a machine

`<leader>ma` lists those nearby, the hosts of
`~/.ssh/config` and *Paste a link*; a link can be pasted into the line as well.
`Enter` chooses one, and then says yes to what is asked: that both screens show
the same digits, that a terminal may open, that Miniphant should be installed
there. If the other machine wants to come in here too, `Enter` connects one way
only and `b` both ways. If its user said that this computer is theirs, `Enter`
says so here, too, and `o` only opens its sessions. While macOS keeps Miniphant from the local network,
`Enter` opens the settings that allow it. `Esc` gives up. A host that is not in
the list can be typed, such as `ann@build-01`.

### Diagnostics

`<leader>mi` shows what may be wrong with a machine and the way to it, also of
one that is not connected: the versions on both sides, how they are connected and
since when, why it was lost before, and what the hub says of its terminals, its
network and its sessions. It is of the machine of the window, or of the
sidebar's cursor; the settings lead to that of each device. It is a text as any
other, and is asked for again every five seconds while it is on show, but does
not change under a selection. `C`, or its button *Copy*, copies all of it. Its
first line says what is in it, so read that before you send it to somebody.

## The configuration file

`~/.config/miniphant/config.toml` (or under `$XDG_CONFIG_HOME`), the same on
macOS and Linux. `app.config` opens it, and writes one with every setting
commented out when there is none. A change counts as soon as the file is
saved. Everything in it is optional; what is wrong is said in the app
(below).

The app's settings (`<leader>,`) and `:se` change the same file, one line at a time: your
order, your comments and everything else stay. A setting that stands there
commented out is uncommented in its place, and taking it back makes it a
comment again. While the file has a mistake that keeps it from being read,
nothing is written.

What is wrong in the file stays as it was before, and the rest counts. The status line
has the first mistake, its line and how many more there are; a click on it, or `:Config`,
opens the file there in your `$VISUAL` or `$EDITOR`, in a shell on this computer; without
either, in the first editor there is. `code`, `cursor`, `windsurf`, `zed`, `subl`, `mate` and
`idea` get the line in their own way.

```toml
keyboard = "vim"          # or "standard"
leader = "space"          # any key, or a chord such as "ctrl+a"
hint_ms = 200             # how long to hesitate before the keys that can follow show
hints = "always"          # the keys of the moment; or "away", only where q leads back, or "off"

[agents]
view = "chat"             # or "terminal": how an agent opens

[appearance]
colors = "miniphant"      # or a theme, by its name
theme = "system"          # or "light", "dark"
opacity = 1.0             # how solid the window is, from 0 to 1, or { light = 1.0, dark = 0.85 }
blur = 0                  # how far what is behind it is blurred, on a Mac; 20 is a good deal
font = "Menlo"            # of terminals, code and texts; or several, "Menlo, IBM Plex Mono"
font_size = 13            # in points
sidebar = "left"          # or "right"

[shell]
esc = "normal"            # or "program": Esc at a shell's prompt goes to the shell

[text]
wrap = false              # whether long lines go on below
numbers = true            # line numbers

[terminal]
window_keys = false       # true: <C-h> <C-j> <C-k> <C-l> move between windows from terminals too
cursor = "block"          # or "bar", "underline"; a program may ask for another
cursor_blink = true
option_as_alt = "auto"    # on a Mac: "left", "right", "both" or "off"
line_height = 1.0         # times what the font has
font_features = []        # such as ["-calt"] for a font without ligatures
scrollback = 10000        # how many lines above the screen are kept

[sound]                   # played when a session waits or is done; none by default
waiting = "~/sounds/request.mp3"
done = "~/sounds/done.mp3"

[keys.normal]             # a section for each mode of this page
"<leader>wl" = "window.right"
"<leader>r" = ":vs<CR>:New claude<CR>"
"<C-w>x" = ""             # takes a default away

[keys.insert]
"jk" = "insert.leave"

[keys.terminal]           # everywhere, in an agent's text and in an editor too
"cmd+l" = "window.right"

[keys.text]
"J" = "read.next_message"

[commands]                # for the line, with a capital
Review = ":vs<CR>:New claude<CR>"
```

### Keys of your own

Every key of the tables above can be moved or taken away. The section is that of the
mode: `[keys.normal]`, `[keys.insert]`, `[keys.visual]`, `[keys.terminal]`, `[keys.text]`,
`[keys.list]` for the sidebar and the overview, `[keys.picker]` for lists with a field, and
`[keys.card]`. What stands in `[keys.normal]` counts in texts, lists and Visual mode too,
where their own section says nothing else.

A key is written `<C-w>v` or `ctrl+w`; `cmd` is Command on a Mac and Super on Linux.
What it does is one of three:

- a **command**, by its name: `"window.right"`. `""` takes a default away.
- **lines**, begun with `:` and ended with `<CR>`: `":vs api<CR>"`.
- other **keys**, with the meaning they have before you change any: `"<C-w>v<CR>"`.

Five keep their key, however the file has it, because nothing else leads out: `Esc` in
Normal, Insert, lists and cards, and `<C-\><C-n>` in terminals. The app says so when a line
would take one. `[keys.always]` and `[keys.reading]`, the names of `[keys.terminal]` and
`[keys.text]` until 0.1.12, go on working. The keys on the sheet that lets somebody in and
in the panel that adds a machine stand on their buttons and cannot be moved.

### While it runs

`:map`, `:nmap`, `:imap`, `:vmap` and `:tmap` take a key and what it does, as the file has
it, until you quit: `:nmap <leader>x session.close`. Alone they list what there is and say of
each whether it is a default, from the file or from a `:map`. `:se` writes to the file instead.

### Keys of before

These were the defaults until 0.1.12. They go on where you have not given them another
meaning, are in no list, and once a day the status line says the new one.

| Before | Now |
| --- | --- |
| `<leader>ak` | `<leader>bd` |
| `<leader>ar` | `<leader>br` |
| `<leader>aP` | `<leader>bp` |
| `<leader>au` | `<leader>bu` |
| `<leader>al` | `<leader>bb` |
| `<leader>ao` | `<leader>bl` |
| `<leader>]` | `<leader>b]` |
| `<leader>[` | `<leader>b[` |

A lone `<leader>b` showed and hid the sidebar; that is `<leader>ub`. `<C-d>` in the list of
sessions scrolls now, and `<C-x>` ends the one chosen. `Esc` no longer stops the agent; `<C-c>`
does.

### Colours

The whole app, not only its terminals, takes the colours of a theme. `"miniphant"` is
its own. Others come with it: `Tokyo Night`, `Catppuccin`, `Gruvbox`, `Rosé Pine`,
`Everforest`, `Solarized`, `GitHub`, `One`, `Ayu`, `Kanagawa`, `Nord` and `Dracula`.
`theme` then chooses between its light and its dark colours; Nord and Dracula have only
dark ones. `:colorscheme` and a space list them all, and the whole app wears each while
you go through them: `Enter` keeps one, `Esc` goes back.

Hues of these themes that cannot be read on their ground, in terminals too, are made
darker or lighter until they can. When the window lets something through, the colours of
the text are made stronger, so that it can be read over a white window and over a black one.

**A theme of your own** is a file in `~/.config/miniphant/themes`, called as the theme is:
`Night Owl.toml` is `Night Owl`. It counts as soon as it is saved, and stands in the list
before those of the app. In terminals its colours stay as they are.

```toml
[dark]                    # and [light]; one of the two is enough, and then counts for both
background = "#1a1b26"
foreground = "#c0caf5"
cursor = "#c0caf5"        # this and the next three may be left out
cursor_text = "#1a1b26"   # the character under the cursor
selection = "#283457"
selection_text = "#c0caf5"
colors = [                # the sixteen of a terminal, first the normal, then the bright ones
  "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
  "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
]
```

### Importing from another terminal

`:Import`, or *Import from another terminal* in Settings › Appearance, lists the terminals of
this computer that are set to something, each with its theme and font: Ghostty, iTerm2,
Terminal, Alacritty, kitty, WezTerm, Ptyxis, GNOME Terminal, Konsole and foot. `Enter` shows
what comes over, with a switch for each part, and what stays there because Miniphant has
nothing like it. `Enter` once more brings it. `:Import kitty` goes there directly.

*From a file…*, or `:Import ~/Downloads/Nord.itermcolors`, takes a theme or a configuration:
`.itermcolors`, `.terminal`, base16 and base24, and those of Ghostty, Alacritty and kitty.

| What | Becomes |
| --- | --- |
| The colours, light and dark | A theme of your own, such as `Ghostty Tokyo Night`, and `colors` |
| Font and size, opacity, blur | `font`, `font_size`, `opacity`, `blur` |
| Cursor, line height, font features, Option key, scrollback | The same under `[terminal]` |
| The keys that work splits | The same in `[keys.terminal]` |

All of it is yours from then on: lines of the file, each with `# from Ghostty` behind it, and
a file in `themes`. What you change in the other terminal later changes nothing here until you
import again. `:undo`, or *Undo* in the settings, takes the last import back as long as you
have not changed the file since. Nothing in a configuration is run: of WezTerm's, which is a
program, only what stands there plainly is read.

Miniphant reads none of those files by itself, but on its first page, where it says what
there is to import. Until 0.1.12 it wore what Ghostty was set to; whoever used it then finds
that written into this file.
