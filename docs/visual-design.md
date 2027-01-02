# Miniphant visual design

How the apps look: macOS, Linux, Android, iOS. Terminals, conversations and
the sidebar are one thing: they stand on one ground, in one set of colours,
and that set is made from the terminal's theme. One family of icons and the
marks of the agents say what a thing is; colour appears only where the colour
itself is the information.

The desktop apps get every colour from `crates/mphant-desk/src/palette.rs`,
the phones from the same rules through `colorPalette` (`ui/Theme.kt`,
`Views/Theme.swift`). No colour is written anywhere else. Where this file and
the mockups disagree, the mockups are wrong and get fixed.

## Mockups

`design/app` has every screen as HTML at the size of the device:
`mac/*.html`, and `phone/*.html`, each drawn as an iPhone and as an Android
phone; `parts/` what several of them share; `styles.css` every measure below.

```
python3 design/app/build.py > all.html
node design/app/shots.mjs all.html pictures [part of a name]
```

The first makes one page of all; the keys 1, 2 and 3 change it to light, dark
and Tokyo Night, which stands for the theme of a user. `words.md` has what the
screens for starting, connecting and the settings say, in English and Japanese;
with `--ja` the page is in Japanese. The second takes a picture of every screen
in all three at twice its size, and names what is cut or leaves its frame.

## Rules

1. If removing an element loses no information and no affordance, remove it.
2. The default state is not drawn: idle, online, sent and seen have no mark.
3. State changes never move the layout: reserve the slot.
4. What the keyboard can do is written where it is done: hints, the empty
   window and menus show keys. On the desktop nothing needs the pointer.
5. Align to the text: names, second lines, card titles and field text share
   left rails. Icons stand before that rail, in a slot of their own.
6. Spacing only from 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 24, 48.
7. No animation except the spinner and the platform's own transitions. Moving
   between windows, tabs and panels is instant.
8. The system font for words and keys; the terminal's own font for commands,
   code, changes, files and terminals.
9. One ground, one kind of panel. Nothing else has a surface of its own.
10. An icon helps to find a thing again. It stands with its word, or alone
    where the word would repeat on every row or the place is a known one:
    close, back, send, more. Never as an ornament.

## One ground

The sidebar, the tab bar, the title bar, the windows, the terminals and the
status line all stand on `background` and are divided by hairlines alone. No
wash, grain, gradient or vibrancy of any part. The ground is as opaque
as `opacity` says, which may be another while it is light and while it is dark,
and what is behind it as blurred as `blur` says. Both count evenly for the whole
window; text and panels stay opaque.

Around a terminal there is room of 8 on each side on the Mac.

## One kind of panel

The picker, the offers, the hints, the composer, the question card, the popup,
menus and sheets are the same panel: radius 16, a hairline in `line`,
on `raised`. The popup holds a terminal and is on `background`, so that its cells
have no edge. Only what floats over other content
has a shadow: picker, offers, popup, menus, sheets. The hints span the windows and
meet the status line, so they have no radius and only their upper hairline.

A row in a panel or in the sidebar is 32 tall, radius 8, 10 from the text to
its sides, 6 between the row and the panel's edge. Selected, or under the
pointer: `fill`. Chosen by the keyboard: `pressed`, and on it keys and buttons
are on `raised`, quiet words `secondary`.

A page of settings, and a machine on the phones, has cards instead: radius 16,
a hairline, on `card`, their rows divided by hairlines that begin at the icon.
The row the keyboard is on has `pressed`, 4 inside the card, radius 12.

## Colours

| token | light | dark | used for |
|---|---|---|---|
| background | `#FFFFFF` | `#151517` | the ground, and terminals |
| ink | `#0F1115` | `#F5F7FA` | text, icons, the block cursor |
| secondary | `#4B4D50` | `#C4C5C8` | second lines, steps, unselected tabs, details |
| tertiary | `#656769` | `#A2A3A6` | placeholders, ages, line numbers, ghost text |
| raised | `#FFFFFF` | `#1F1F21` | panels |
| card | `#F9F9F9` | `#1B1B1D` | cards in a page: tables, settings, agents to start |
| code | `#F4F4F4` | `#262628` | code, the command a question is about |
| fill | `#F2F2F2` | `#29292B` | selected row and tab, keys, default buttons |
| pressed | `#E6E6E6` | `#373739` | pressed, the row the keyboard chose, a match of a search |
| line | `#E5E5E5` | `#303032` | dividers, outlines; a hairline |
| bubble | `#ECF1FC` | `#252D3C` | your message |
| accent | `#3663C3` | `#7AAAFF` | the primary button, focus, links; the ground of Normal |
| on accent | `#FFFFFF` | `#151517` | the label on it |
| accent soft | `#DEE7F9` | `#2D394F` | the selection in a text |
| attention | `#B26205` | `#F7AD31` | it waits for you: the dot, the shield of an approval; never text |
| program | `#9B5504` | `#F7AD31` | the ground of Program, and its name; a context that is nearly full |
| danger, removed | `#C82323` | `#F57E7E` | it failed, or it ends something; `−` in changes |
| added | `#147739` | `#4ED17E` | `+` in changes; a machine that is connected; the ground of Insert |
| magenta | `#9333C7` | `#C99BF5` | the ground of Visual |
| added line | `#E5F1EA` | `#1E3327` | behind an added line |
| removed line | `#FBE7E7` | `#382022` | behind a removed line |

All of them are opaque. Text of every colour can stand on `background`,
`raised`, `card`, `code`, `fill`, `pressed` and `accent soft`: in rows and
panels, under the cursor, as a match and when it is selected. Besides, `ink`
and `tertiary` stand on `added line` and `removed line`, `added` on its line,
`danger` and `removed` on theirs, and `ink` alone on `bubble`. A colour is dark
or light enough for the least favourable of its grounds.

### Made from a terminal's theme

The table is what comes of Miniphant's own terminal theme. With the user's
theme the same rules give other colours. `background` and `ink` are the
theme's background and foreground; the rest is mixed, so many percent of the
way from the background to another colour:

| token | to | light | dark |
|---|---|---|---|
| secondary | ink | 75 or more | 78 or more |
| tertiary | ink | 52 or more | 52 or more |
| raised | foreground | 0 | 4.5 |
| card | foreground | 2.5 | 2.5 |
| code | foreground | 4.5 | 7.5 |
| fill | foreground | 5.5 | 9 |
| pressed | foreground | 10.5 | 15 |
| line | foreground | 11 | 12 |
| bubble | blue | 10 | 16 |
| accent soft | blue | 17 | 24 |
| added line, removed line | green, red | 11 | 16 |

`accent` is the theme's blue (4), `danger` and `removed` its red (1), `added`
its green (2), `magenta` its magenta (5), `attention` its bright yellow (11),
and `program` is `attention` where that is text. The grounds above are mixed
from the hues as they can be read on `background`. What stands on one of these
colours, on the primary button and in the status line's mode, is the background
or the ink, whichever reads better, or black or white where neither reaches
4.5 : 1. Whether a theme is light or dark is told by its background.

Then what is drawn on these grounds is moved until it reads on each of its own,
and no further: a hue straight to black or white, so that it stays that hue,
`secondary` and `tertiary` closer to `ink`.

| | at least |
|---|---|
| `ink` | 7 : 1 |
| `secondary` | the middle between `tertiary` and `ink`, about 5.6 : 1 |
| `tertiary` and every hue that is text | 4.5 : 1 |
| `attention`, on all of them but `accent soft` | 3 : 1 |

On a ground that lets through what is behind it, what stands on it has to read
over a white window and over a black one. So below an opacity of 1 these two
are among the grounds of every text and mark. Where even black or white does
not reach that much, it is black or white. Fills, panels and the bubble stay as
they are.

### In a terminal

The hues of our own theme and of those that come with the app, normal and
bright (1 to 6 and 9 to 14), read on the terminal's ground at 4.5 : 1, bright
black (8), which shells use for hints, at 3 : 1. A hue that does not is moved
as above. 0, 7 and 15 stay, since programs use them as grounds. The foreground
reads at 4.5 : 1, on the selection too; a selection it cannot be read on comes
nearer to the ground. Below an opacity of 1 the hues have to read over a white
window and over a black one, and the foreground at 7 : 1.

The colours of a theme of the user's own are not touched in terminals. Only what
the app draws beside them is made from them by the rules above.

### Our own terminal theme

With `colors = "miniphant"`, which is what counts until the user chooses, and on
the phones:

| | light | dark | | light | dark |
|---|---|---|---|---|---|
| 0 black | `#0F1115` | `#303032` | 8 bright black | `#828385` | `#898B8D` |
| 1 red | `#DC2626` | `#F25A5A` | 9 | `#B91C1C` | `#FF8080` |
| 2 green | `#15803D` | `#4ED17E` | 10 | `#166534` | `#7BE0A0` |
| 3 yellow | `#A16207` | `#D9A441` | 11 | `#B26205` | `#F7AD31` |
| 4 blue | `#3D70DE` | `#7AAAFF` | 12 | `#2A56B8` | `#A3C4FF` |
| 5 magenta | `#9333C7` | `#C99BF5` | 13 | `#7426A0` | `#DDBDFA` |
| 6 cyan | `#0E7490` | `#5CC8D7` | 14 | `#155E75` | `#8BDCE7` |
| 7 white | `#5D6269` | `#C6CAD0` | 15 | `#81858C` | `#F5F7FA` |

Background and foreground are `background` and `ink`, the cursor is `ink`, the
selection `accent soft`.

The theme follows the system; `[appearance]` in the configuration file, and
Settings, choose light, dark or the system's, and whether the colours are our
own, those of a theme that comes with the app or those of a theme of the user's.

**Hairline**: one device pixel.

### The grounds of the phones

With our own colours there are two for the light theme and three for the dark
one, each with our own terminal theme and the background and foreground below. A
theme that comes with the app brings its own ground. Every other colour comes from
them by the rules above.

| ground | background | foreground |
|---|---|---|
| White | `#FFFFFF` | `#0F1115` |
| Paper | `#FAF6EE` | `#1F1B16` |
| Graphite | `#151517` | `#F5F7FA` |
| Midnight | `#0F1424` | `#DFE5F5` |
| Black | `#000000` | `#F5F7FA` |

### Type

| role | size / line | weight |
|---|---|---|
| messages, the composer, rows of the sidebar and of panels, a picker's query | 14 / 22 (phones 16 / 23) | 400; matched letters and a card's title 600 |
| buttons, steps, tabs, hints | 13 / 20 (phones: buttons 16 / 22, steps 15 / 21) | 400; selected tabs and buttons 500 |
| what is quiet: second lines, ages, details, names of sections, the row under the composer's text, the status line, window heads, keys | 12 / 16 (phones 13 / 18, second lines of sessions 14 / 19) | 400; the mode 600 |
| files, changes, code, commands, the target of a step | the terminal's font, 12 / 20 (phones 13 / 19) | 400; a file's heading 600 |
| the title of a page on the phones | 17 / 22 | 600 |
| terminals | the terminal's font at its size (phones 12 / 18) | |

Hierarchy comes from weight and text level, not size. Sentence case, no
trailing period on labels. Japanese has no space between Latin letters or digits
and Japanese ones, except around commands and paths.

### Radius

| radius | for |
|---|---|
| 4 | keys, inline code, tags |
| 8 | rows, tabs, buttons, fields, tiles, code blocks |
| 12 | on the phones, what stands in a card or beside one: buttons, fields, switches of two, tiles |
| 16 | panels, cards, your message |
| half the height | on the phones: capsules in headers, filters, the agent's chip, send |

Windows have no radius: they are divided by hairlines and fill the space.

## Icons

One family, [Lucide](https://lucide.dev), on a grid of 24 with a stroke of
1.75, round caps and joins; no SF Symbols, Material or Adwaita icon beside it.
`design/icons/*.svg` is the source, `python3 design/icons/build.py` writes
what each app has in its resources, and `--check` fails when they differ. The
names are Lucide's, and the same in all four apps. For a new one, take the
file of that name from the npm package `lucide-static`, give it the head of
the others and run the script.

| where | size | colour |
|---|---|---|
| tabs, window heads, the status line, the composer's agent | 14 | `secondary` |
| rows, lines of text, steps, files, the picker, hints | 16 (steps on the phones 18) | `secondary`; `ink` when the row is chosen |
| the composer's buttons, a question card's title, close buttons | 18 (phones 20) | `secondary` |
| the phones' rows, menus and tiles | 20 | `secondary`; a mark in a tile `ink` |
| the phones' headers | 22 | `ink` |
| chevrons and other signs that a row leads on | 14 (phones 18) | `tertiary` |

`attention`, `danger`, `added` and `accent` only where the state is the
information: the shield of an approval, a step that failed, a row that ends
something, a row that is itself the button.

| for | icons |
|---|---|
| steps | `terminal` runs, `file-text` reads, `file-pen` edits, `search` searches, `globe` web, `bot` another agent, `list-todo` plans, `plug` any other tool, `archive` compaction, `message-circle-question` asks |
| files | `folder`, `folder-open` the one above, `folder-git-2` a repository, `file`, `file-text`, `file-code`, `file-image`, `file-json`, `file-lock` locks and secrets, `file-archive` |
| machines and devices | `laptop`, `monitor`, `server`, `smartphone`, `tablet`; `wifi-off` not reachable |
| connecting | `qr-code` the code, `camera` scan, `link` a link, `clipboard-paste` paste one, `radio` visible nearby, `waypoints` how a machine is reached, and Tailscale, `globe` an address on the network |
| questions | `shield` an approval, `shield-alert` a host key, `message-circle-question` a question |
| a session's views | `square-terminal` terminal, `activity` Execution, `folder` files, `file-diff` changes, `globe` a page |
| what one does to a session | `plus` new, `pencil` rename, `pin` pin and unpin, `circle-stop` stop, `x` close |
| windows | `columns-2` split to the right, `rows-2` split below, `maximize-2` zoom, `app-window`, `panels-top-left` tabs, `panel-left` sidebar, `panel-right` when it is on the right |
| the composer | `plus`, `paperclip` attach, `camera`, `image` photos, `square-slash` commands, `zap` quick prompts, `arrow-up` send. While it stops: a square of 10, radius 3, drawn by the app |
| settings | `palette`, `a-large-small` text size, `languages`, `bot`, `text-cursor-input` Vim mode, `corner-down-left` Return, `keyboard`, `sun` screen on, `bell`, `bell-ring` waiting, `circle-check` finished, `info` notices, `send` a test, `lock`, `scan-face`, `fingerprint`, `eye-off`, `key-round`, `monitor-smartphone` devices, `power` start at login, `blend` opacity, `droplet` blur, `type` font, `timer` the time before the hints, `volume-2` sounds, `play`, `rotate-ccw` reset, `minus` and `plus` beside a number, `scale` licences, `code-xml` source, `logs` |

**Marks of the agents**: `agent-claude`, `agent-codex`, `agent-omp`,
`agent-opencode`, `agent-grok`, `agent-gemini`, `agent-copilot`,
`agent-cursor`, `agent-amp`, and `agent-shell`, a prompt, for shells. They are
filled, of even weight at 16, and always in the colour of the text beside
them, never in the brand's. An agent without one has its first two letters, 10
semibold, in the same slot. They are their owners' trademarks
(`design/icons/agents/LICENSE`).

**Our own mark**, `miniphant`, is filled too: 72 in `pressed` in the empty
window, 72 in `ink` in About. So is `key-space`, the only icon we drew
ourselves (see [Keys](#keys)). All others are stroked.

## Marks of state

- **Attention**, an 8 pt dot: the session waits for you. In its row, on its
  tab, and with a count in the status line. Never a border.
- **Working**: a small spinner. **Finished, not yet seen**: an 8 pt ink dot.
  Otherwise the row shows the age of the last activity.
- **Connected**, for a machine on the phones: an 8 pt dot in `added` before
  the word, in `tertiary` when it is not reachable.
- **Danger**: a failed step, an error sentence, the refusal among the answers
  of an approval, the button that confirms an ending.
- An offline machine: `wifi-off` at the right of its header, in words under it what the
  app does or needs, its rows at half opacity.
- No syntax colouring, tinted icons, avatars or coloured tags. Only the hints and
  the list of keys tell their parts apart by colour.

## Keys

Drawn, not spelled: `␣an`, `⌃w v` (on Linux `^w v`), `⏎`, `⇥`. A whole
sequence is one cap: 18 tall, 5 at the sides, radius 4, on `fill`, in the
system font at 12, spaced by 0.06 em. The Space of the leader is not the
font's `␣`, which reads as an underscore, but the icon `key-space`: filled,
drawn at 12 on the middle of the cap, 3 before the next key. It takes the
glyph's place wherever keys are shown, in the status line too. After a chord
there is a space. `tertiary` where the key is a reminder, `secondary` where it
is what one looks for: the empty window, the numbers of answers; `accent` in the
hints and the list of keys. A key inside of a sentence, as in *dotfiles has ended.
`␣bu` opens it again*, has its cap too.
Vim's own notation stays in the documents and the configuration file.

## The desktop window

```
┌ sidebar ┬ tabs ─────────────────────────┐
│ machine │ head              │ head      │
│  row    │ window            │ window    │
│  row    │                   ├───────────┤
│ machine │                   │ head      │
│  row    │                   │ window    │
│         ├───────────────────┴───────────┤
│         │ status line                   │
└─────────┴───────────────────────────────┘
```

**Sidebar.** 280 wide by default, on the ground, a hairline at its right. The first rows
are New session (`plus`) and Earlier conversations (`history`), rows like the others
with their keys. Then a header per machine, 36 tall (12, tertiary, `laptop` or
`server`), and its sessions, the pinned ones first. A row is 32 tall: the agent's mark,
16 in a slot of 20; 8; the session's number, tertiary at the name's size, which `:b`
takes, right-aligned in a column as wide as the longest number of the whole list, so
that all names begin at one line; 6; the name; quietly (12, tertiary) the session's
title; when it is pinned, `pin`, 14 and tertiary, at the end of the title's room; while
subagents work for it, `bot`, 14, and how many, tertiary; and one trailing slot, at
least 28 wide, with the mark or the age or, under the pointer, `x`, which ends the
session. A second line (12 / 16, secondary) under the name makes it 48, only for what
matters now: what a waiting session asks, what a working one does. A session that a
window of this tab shows has a bar at its row's left edge, 2 × 16 in `tertiary`; that of
the focused window has the fill and its mark `ink`, too. While the sidebar has the
keyboard its cursor row has `pressed`, and in place of the hairline to the windows
stands a line of 1 in `accent`. Rows that are selected are on `accent soft`.
A title of which there would be less than 36 to see is left out, here and in a window's
head. At the bottom what is left of the limits, on all machines together: a row for each
account at a provider, whoever spends it, with the mark of Claude Code or Codex, else of
the agent that read it, and the windows side by side, each with its name and what is
left (`5h · 72 %`, 12, tertiary) over a bar of that, 3 tall, `secondary` on `pressed`,
`attention` from 20 % down and `danger` from 5. The account stands above them only when
there are two of one provider. Money the provider reports beside them has a line below,
*Extra usage $12.40 of $50*, with a bar only where there is a limit; what is paid by key
has a row without any, *Anthropic API · $3.20 today · $41 this month*, or the tokens
where nothing has a price. A row whose numbers are older than two hours is at 55 % and
says how old, at the right. Under the pointer stands all of it: the plan, when each
window starts over, who read it and who else spends it. Then Settings, a row too.

`sidebar = "right"` mirrors it: the hairline at its left, the button that hides
it at its inner end, the rows as they are. While no sidebar stands at the left,
a strip of 44 over the windows has the window's own buttons. A hidden sidebar
leaves its button there, 28, always visible: 12 beside the window's buttons, or 8
from the right edge. When a session waits, the attention dot stands on its upper
right corner with a ring of 2 in the ground.

**Tabs.** A bar 36 tall, only with two tabs or more. Each 120 to 220 wide, 28
tall, radius 8; the current one on the fill, medium. The mark (14) of its
focused session stands before the name; a text has that of its session. Where two
are called the same, the session's number stands between them in `tertiary`. The
slot at the right holds the attention dot or, under the pointer, the close
button. Where not all fit, the ends of the bar say how many more there are on
each side: `chevron-left` and a number, a number and `chevron-right`, 12 in
secondary, 44 wide, with the attention dot when one of them waits. The bar moves
no further than it has to for the current tab to be in it.

**Windows.** Divided by hairlines, 8 pt wide to grab. When a tab has two or more, each
has a head of 28 with a hairline under it: 12, the mark (14), the session's number in
`tertiary`, the name in medium, and quietly (tertiary) what it shows: the branch,
`changes`, `zsh`, a path. The one that has the keyboard has mark and name in `ink`, what
it shows in `secondary`, and in place of the hairline a line of 1 in `accent`; the
others are `secondary` and `tertiary` on a hairline. Under the pointer its right end has
split right, split below and close, 24 each with icons of 14. A single window has a head
only for what one went to; else the status line names what it shows. Such a head begins
with a button, `chevron-left` and the place `q` leads to, in `secondary`, that is never
cut, and `q` in its cap where the head has 360 or more; then an upright hairline, 12
tall. Where the button names the session already, only what is shown of it follows, with
its icon: `‹ 1 miniphant` | `changes`. A single one keeps its hairline: there is nothing
to tell it from.

What has the keyboard has a line of 1 in `accent`, and nothing else has one: under the
head of the window, and in it around the composer, the question or the message under the
cursor; or at the edge of the sidebar. While a picker is open or a prompt is typed, that
has it, and there is no such line. The cursor says the same: solid where the keyboard
is, an outline in the others.

**Status line.** One line, 26 tall, under the windows, a hairline above it, in segments
14 apart. First the mode, semibold on its own ground over the full height, at least 92
wide so that a change moves nothing: Normal, Prompt, Pick and Command `accent`, Insert
`added`, Visual `magenta`, Program `program`. Then the mark and the name; `git-branch`
and the branch, or the icon and path of the text; `+18 −8` of the working tree in
`added` and `danger`. At the right the keys typed so far, those of the moment, the
attention dot with how many sessions wait and the keys that lead to the next, the place
in the text. A message takes the place of the segments, an error with `circle-alert` in
danger. A search or a new name is typed in this line. For the pointer, the branch with
what changed is one button to the changes, and at the very end stand two of 24 with
icons of 14, `tertiary`, under the pointer `ink`: `columns` splits to the right, which a
single window has no head for, and `ellipsis` lists every command.

**Keys of the moment.** Four or five in the status line, 14 apart: the key in its cap,
6, then one word for what it does, both `tertiary`. The way back is first; the one out
of a program stands right beside its mode instead. Where there is no room they go from
the end, and the way back never does. What the window is about may take three fifths of
the room before they go, a message all it needs. They are those of what has the
keyboard, so they also say what that is: `i write` over the messages, `⏎ send` in the
composer. A click does what the key does. A setting shows them only where there is a way
back, or not at all.

**Hints.** After 200 ms on a key that others can follow, a raised panel over the status line, as wide
as the windows: columns 40 apart, read downwards, 24 a row; the key in `accent`,
an icon, then what it does in ink, or a group's name and `…` in `magenta`.

**Picker.** A panel, 640 wide, its top at 14 % of the height so that it does not move
while the list grows. Its title (12 semibold, secondary); the query, 40 tall, led by
`search`; what is typed, and the likeliest completion behind it in tertiary; a hairline;
at most 12 rows of 32: an icon or a session's mark, the text, its matched letters
semibold and the others secondary, a quiet detail at the right. The chosen row has the
pressed fill. No dimming behind it; an empty window shows nothing meanwhile. Rows of
several kinds stand under names (12, tertiary): *Open* sessions and *Earlier*
conversations, machines nearby and those of the SSH configuration. The numbers of
sessions are a column of their own before the names, right aligned in `tertiary`; the
keys that do what a row does stand in their cap at the right. Of a window that was just
split it is in that window, 12 from its sides, its top at 14 % of the window's height.
Narrower than 480 it leaves out the folders of sessions, and narrower than 288 the keys.

**Command line.** The picker once more, opened by `:`, which stands in `secondary` in
the place of `search`, right before what is typed, and cannot be deleted. Both are in
the terminal's font, 13. The first row is what the line would do, or in `tertiary` why it
does nothing; under it stand the
commands that match, each with its keys in their cap at the right, or its name in the
line where it has none.

**New session.** The picker again, and it asks for a folder. The list keeps the
room of 8 rows, 268, whatever it holds, so that what stands under it does not
move: a strip of 44 after a hairline with what will be started, each on 32,
radius 8, 4 apart, 8 at its sides, led by its key: `⌃a` the agent, `⌃o` the
model, `⌃e` the effort where the model has some, `⌃r` the machine where there
are several. A key turns the list into the choices: the title says of what, the
item has the fill, and the one in force a `check` in a slot of 24 at the right.
Agents have their mark and how one is signed in as detail; models and efforts no
icon, and *Default* first with what that is. An agent that has to be signed in or
installed first is in tertiary, *Sign in* or *Install* at the right, and `⏎` in
the slot when it is chosen.

**Texts** (files, changes, folders, help, a shell's output). On a grid of
cells, wide characters taking two. Every character the text's font has is drawn with
it, at its size; only the others come from one more font, Japanese ones a tenth larger,
all on one baseline. A gutter in tertiary, right aligned, 12
beside the text. The cursor is an ink block, an outline when the window has
not the keyboard; its line in a folder has the fill; the selection accent
soft, matches the pressed fill with radius 3. A folder's lines have the
icon of the file's type before the name, size and age in tertiary at the
right. Changes begin with a line of 36: how many files, the counts, the
branch. A file's heading is 32 between hairlines: the icon, the path semibold,
its counts in `added` and `danger` at the right. A hunk's head is tertiary on
the fill, added and removed lines are on their line colours with the sign in
the text colour. Long lines are cut with a tertiary `…`, and the text
moves sideways with the cursor; a switch has them go on below instead, with an empty
gutter. The list of keys has three columns:
the keys in `accent`, what they do in ink, the command's name in `tertiary`;
over each group its name in `magenta`; the headings bold, led by the name of the
mode in its colour.

**Conversation.** One column in the middle of the window, `clamp(700, 64 %,
880)` wide, less when the window is narrower. Messages, activity, composer
and question card all have its width; 12 between them, 16 under the
last. A conversation shorter than its window stands at the bottom, right over
the composer. An agent the hub cannot read as a conversation is its terminal
instead.

- Your message at the right on the bubble colour, radius 16, at most 78 %. While it
  waits for its machine there is a quiet row under it, secondary 12: `clock` (14),
  *Sends once connected* and `undo-2`, which puts it back into the composer.
- What was sent along stands above it, 6 apart, as **tiles** 56 high, radius 8, 8
  apart, that wrap: pictures in their own proportions, 40 to 96 wide, a hairline
  inside; other files on the fill, at most 220 wide, with the icon of the type
  (20), the name 13 and `PDF · 1.2 MB` 12. A message without text has no bubble.
  `Enter` or a click opens one in a window beside the conversation.
- A reply plain on the background, as Markdown. While it is written it is a reply
  like any other, and grows. Code sits on its own surface
  with the language in tertiary and a copy button. A table is a hairline card,
  its header on the fill; columns wrap before they scroll. Formulas stand on
  the baseline and SVG as pictures, in the theme's colours; a click copies the
  source. A picture from the network is loaded only when asked for; on Linux it
  is a link.
- **Steps** that are done and follow each other are one line in secondary 13
  that says it in words, and a chevron: `Read 4 files, edited 2 files · 1 min
  12 s ›`. On the phones, where the words may need more than one line, it then
  counts: `6 steps · 1 min 12 s`. While the turn runs, what is not done and the
  latest step stand 4 below that line, so that a long turn takes as little room
  as an ended one. These, and the steps of a line that was opened, are a
  **timeline**: a hairline at the left, 8 from the column's edge, and right of it
  a row of 28, radius 8, for each: the kind's icon, what it did in ink, 8, its
  target in the terminal's font in secondary, cut at its end, and at the right in
  tertiary 12 `+7 −4`, how much it found or how long it took. A spinner takes the
  icon's place in the one that runs. One that failed has icon, words and the
  reason in danger; its target stays quiet.
- An opened step shows its input and the end of its output below it, on
  `code`, radius 8, indented to its words, 12 / 20; the last line says how
  much is not shown and the key that shows it.
- While the messages have the keyboard, the one under the cursor stands on `fill`,
  radius 12, 8 above and below it and 12 beyond the column at both sides, in the frame
  of what has the keyboard. A copied message shows the same for a moment. A step under
  the cursor has `pressed` and that frame.
- **Activity**: while the agent works, the spinner and what it says it does,
  one
  line in secondary 13, under all that was written so far.
- **Subagents**: while some are at work, a button below that, 28 tall, radius 8, in
  secondary 13: `bot`, *3 subagents at work*, `chevron-right` (14). It opens their
  list, a text: for each the icon of how it stands (`activity`, `check`, `circle-x`,
  `circle-minus`), what it is to do, two cells further in below the one that started
  it, the word for that (*working* in the accent, *failed* in danger), its kind, what it
  does now, and at the right how long. A step that started some has `bot` at its end, a
  button of 24 that leads to them. The conversation of one has no composer.
- **Notice**: when the agent shows something of its own that is not here, a line of 28
  right above the composer, in secondary 12 with its key in a cap. It opens the agent's
  screen, and so does a click on it.

**Execution.** Everything the agent ran in the session, in the conversation's
column, newest last. It begins at the top, 20 from the edge, and opens at its
end when it is longer than the window. For each turn: your message, 13 semibold and
cut at one line, with its time, the number of steps and how long it took in
tertiary at the right; under it the timeline.

**Composer.** The last thing in the column, a panel without a shadow, 14
inside. The attachments as the tiles of a message, each with `x` (12) in a
circle of 18 on `raised`, 4 from its upper right corner; the text, with the
placeholder in tertiary; then one quiet row in secondary 12: the agent with its
mark (14), its model and its effort, each a flat button of 28 with
`chevron-down` behind it that lists the others; how full its context is, `42 %`;
what else the agent says of itself, `auto mode on`; and at the right two icon
buttons of 28, attach and send. From 80 % on the context is a flat button too:
`gauge` in `attention` and, in `program`, `Context 85 % full · /compact`. Where
there is little room parts go whole, one after the other: what the agent says of
itself, the words of the warning but for `85 %`, the effort, the agent's name but
for its mark; then the `chevron-down`s, and the model is cut in its middle; before
less than eight of its letters are left the mark goes and then the figure. Attach
and send always stay. While a message waits for an agent that starts, the row says
so instead.
Send is on the accent when there is something to send, on the fill otherwise;
while the agent works and the text is empty it is a stop square. The composer
grows to two fifths of the window, then its text scrolls. In Insert mode it has
the system's caret; in Normal mode a block cursor in ink, an outline when the
window has not the keyboard; a selection in accent soft. While it has the
keyboard its hairline is a line of 1 in `accent`, in every mode alike: the status
line says which.

**Offers.** A panel with a shadow, 6 above the composer and as wide, at most 8
rows: the name in ink with its matched letters semibold, in a column of 132,
then the detail in secondary 12, cut at one line. The chosen row has
`pressed`.

**Question card.** In the composer's place, the same panel, 14 inside. A title line, 14
semibold: for an approval `shield` in attention and what it is, `Run a command`; for a
question `message-circle-question` in secondary and its title, on as many lines as it
needs; at the right the agent, quiet, where all of the title has room beside it. Then
what it asks or says about it; the command on `code`, radius 8, in the terminal's font;
the answers as rows, each led by its number as a key, the explanation on a second line
(12 / 16, secondary), the chosen one on `pressed`. Nothing on it is cut: every text
wraps, a word longer than its line between characters. The card is as tall as it needs,
up to the whole window less its margins. Where that is not enough it has three quarters
of the window, and what it is about scrolls between the title and the answers, which
stay: it has six lines at least, for which the card grows, and three where the answers
have to scroll as well. Below it, under a hairline, stands a row of 26 in secondary 12:
`⌃d` and `34 more lines`, at its end `⌃u` and `The end`; under answers that scroll
`More answers below`, at their end `More answers above`. Where the hub has only a part
of it, the first row that can be chosen stands right under the title, never scrolled
away, and is the chosen one when the card comes: *Show all of it?* with the button
*Show all* and its `⇥`, which opens the agent's own screen; the row at the bottom is
left out then. It has the
composer's frame while it has the keyboard. `Recommended` is a tag (18 tall, 12, on the
fill) when the agent says so. The refusal is in danger, an answer in your own words in
secondary. The row at the bottom is a quiet button: `⇥` for the agent's own dialog. The
answers keep the agent's words and order. While the end of what it is about was not on
show, Return does not answer but turns the page, a line of it staying, and the row under
the text says so: `⏎` and `read on · 34 more lines`.

**A sheet with answers.** *Cancel* first, then what else there is, the one that ends
something last and in danger. Return gives the one with a line of 1 in `accent` around it,
4 outside; Tab and the arrows move that. It begins on what the sheet is for, but on
*Cancel* where something ends.

**Popup.** What the agent opens itself, as its real terminal, cut to the rows that
belong to it: a panel on `background` with a shadow, as wide as the column, 12 inside,
under a quiet title row (32: the mark and the agent, 12 semibold in secondary; at the
right the keys that lead out of it). What opens in place stands at the bottom of the
column, over the composer; what takes the whole screen stands in the middle of the
window. Nothing behind it is dimmed.

**Page.** The web view fills the window under its head, square. The head is that of a
window: the way here, then `chevron-left` where the page has one to go back to, `globe`,
its title in ink and its address behind it in secondary, cut in its
middle; at the right buttons of 24: `refresh-cw`, `smartphone` for *As on a phone*, in the
accent while it is on, `message-square` for *Tell the agent*, `ellipsis` for what is
needed less, `x`. While it loads a line of 2 in `accent` grows along the top of the page.
As on a phone it stands 390 wide in the middle, a hairline at both sides. Where nothing
answers a text in the middle says so, with the button that asks the agent to start it,
and one to try again. What is served for a session is a line under the conversation like
that of the subagents, with `globe`.

**Empty window.** Our mark, 72 in `pressed`, and under it the keys that start
something, centred, in two columns: the keys right aligned, and what they do.
A session that starts says so there, and why it did not.

**First start.** In the place of the empty window, beside the sidebar: a column of
640, 24 from the top, that scrolls. Our mark (32) and *Welcome to Miniphant*, 18
semibold; then the rows of the settings in their cards: This Mac, Agents,
Appearance, Keys, Permissions, Other devices. Where another terminal is set to
something, Appearance ends with *Import from Ghostty*, its theme and font as second
line, or the names of several. There are no steps, and each row
counts at once. Until agents run on this Mac, theirs stand there in tertiary
without a state, so that nothing moves when it comes. Under the page, after a
hairline, a bar of 56 with *Start* and its key, filled as soon as there is a
machine; before that a quiet line says what is missing. A sign-in or an
installation is a popup of 640 in the middle of the window, titled *Sign in to
Grok*; it goes when the program ends, and `⌃w c` closes it.

**Add a phone or computer** is a sheet of 440 × 640 over a scrim, 24 inside, of the
same size in each of its states. In a lower window it leaves 12 above and below, and
only the code shrinks, down to 3 pixels of the screen a square: at 600 all is in sight. *Waiting*: the code, about 240 wide so
that each of its squares is a whole number of device pixels, on a white tile
with 20 around it, radius 16: black on white in every theme, since cameras
want it so. Under it what to do, 14 in the middle, and `Works once, for 10
minutes`, 12; a card with *No app on the phone yet?* and *Get the app* (`a`), and
May type | Only watch; the button that copies the link; one quiet line that says from where the code works, with *Use from anywhere*,
which opens that page of the settings. Opened from there, the sheet closes to it.
*Get the app* puts the code of the app's page in the place of the other, so that there
is never more than one to scan; *Connect the phone* (`⏎`) brings that back. *Connected*: the device's
icon at 28 in a tile of 56, its name, and a card with the machines it has.
Then the sheet asks *Is it yours?*, 14 semibold, under it which machines it
then gets, now and later, *Only studio* (`esc`) and *It is mine* (`⏎`), or
with one computer *Whose is it?*, *Somebody else's* and *Mine*; a device of an earlier version, or one that only watches, is asked about with
*Give it your other machines too?*, *Not now* and *Give them*. Nothing is given
before the user saw who came. Then each has its own row: a spinner on its way, a
check in `added`, or `wifi-off` and why; *Add another* and *Done*. *Out of date*:
the code at 8 % with *New code* over it. While no phone is connected, the sidebar
has a row *Add a phone* over Settings.

**Add a machine** is the picker with groups: Nearby, From ~/.ssh/config,
Elsewhere. A group's name is 12 in tertiary, 12 above it and 4 below. A
spinner takes the icon's place in the row that connects. What follows stands
in the same panel under its title: the six digits; *gpu-01 wants you to sign
in*, or *Install Miniphant on gpu-02?*, with what `ssh` said or the line
that installs it on `code`, and two answers with numbers.

**The six digits** are 44 semibold (phones 52), in two groups of three,
figures of one width, under the other machine's icon in a tile. The side that
asks waits with a spinner; once the other has allowed it, it confirms with
*Connect* (`⏎`) or *Stop* (`esc`). Until then there is only *Stop*. When the
other side wants to come in here too, a line in secondary says so, and
*Connect both ways* (`b`) stands between the two, plain: the filled button is
the one that opens nothing here. In these panels, and in the sheet, a key or a
click that lets somebody in counts once its button has stood for half a
second, and never from a held key. The other side has a card of 420 over a
scrim, over everything, on each connected app: who asks, the digits, *Is this
number on its screen?*, and Allow, Allow both ways, Refuse, with what each
means on a second line. On the machine itself, and when the one that asks can
be one of the user's devices, they are *It is mine*, *Only let it in*, Refuse;
the side that asks then has *It is mine: same digits* (`⏎`) and *Only open its
sessions: same digits* (`o`), one over the other, their words being long. No
answer is chosen from the start, so that a stray Enter allows nothing.

**Questions about your devices** come up by themselves, on the card that asks
what becomes of a working tree: its icon and title, 14 semibold, on as many
lines as it needs, what it means in secondary, and the answers with numbers; too long
for the window, it scrolls as a question card does, and so does a request to come in.
*Join your devices with those of MacBook Air?* names every device and machine
of both sides, and has no answer chosen; *Give studio to your other devices
too?* has the first one. *This device was removed by MacBook Air* and *Add studio
again?*, when studio lets it in no more, have *Add a machine* and *Not now*; when it is
the hub of this computer itself, *Start over*. The card stands
over a scrim and over the settings, and has no *Cancel*: a click beside it does
nothing. It waits until a picker or a sheet is closed, and takes a key only
after a pause in typing. What came by itself is one line in the status line:
*studio and mini were added by MacBook Air*. A line there that names a key also does
on a click what the key does.

**Settings** is a sheet, 840 × 660, over a scrim: at the left, 208 wide and
before a hairline, the pages as rows with icons: General, Agents, Appearance,
Keys, Notifications, Devices, Permissions, About. At the right the page's name,
18 semibold, and its cards. A section's name stands above its card, 12 in
secondary. Rows are at least 56 tall: icon, name, a second line where it needs
one, and the control at the right. A row that has one thing to do, a switch, a
list, a button, does it on a click anywhere and has `fill` under the pointer; one with segments, tiles, a slider or
a number does nothing beside its control. What can be set back has `rotate-ccw` (14,
in 24) left of the control, only while the configuration file sets it.

| kind | control |
|---|---|
| on or off | a switch, 38 × 22 |
| one of a few | segments of 28 on the fill, the chosen one on `pressed` |
| light or dark | three tiles, 64 tall, `Aa` in their own colours, the chosen one with an accent outline of 2 |
| a range | a slider with steps, 140 wide, the value at its right |
| a number | the value between `minus` and `plus`, 28 tall |
| a font, a language | a button with the value and `chevrons-up-down` that opens the list |
| a key | a button with the key; while it waits for one, *Press a key…* in accent with an outline |
| a sound | its name as second line, `play`, and *Choose…* |

*Colours* opens a panel of 304 with the themes, our own first, then the user's,
then those that come with the app: 64 × 20 of each theme's ground with six of its
colours as dots, as its terminals have them, its name, and *Dark only* where that is
so. The one the cursor is on colours the whole app; for that the scrim is away while the list is open. When the configuration file
cannot be read, a card on the removed line's colour says so on top of the page
with *Open*, and the rows are at half opacity.

**Importing** begins with a picker, *Import from*: a row for each terminal with
something set, its theme and font at the right, and *From a file…* at the end. What
comes over is a page of the settings in the place of Appearance, titled *Import from
Ghostty*. The file it was read from is the section's name; a row for each part has its
icon, its name and what it is there, and a switch, on at first. Colours show their
theme in small, the light one and the dark one. What stays is one quiet line under the
card. The last row, *Import* with `⏎`, has the cursor from the beginning. Afterwards the
settings are closed, the status line says so with the key that undoes it, and
Appearance has a row *Undo* below *Import from another terminal*.

**Agents** has two cards for each machine, *Ready* and *Supported*: every agent
Miniphant knows, with its mark, its version and what it can do here as second
line (*Conversations, resuming, changing the model*, or *As a terminal*), and at
the right how you are signed in, or *Sign in* or *Install* where the hub can do
that.

**Devices** is one page. *This Mac*: whether agents run on it, start at login, how
it is reached. *Your devices*: one row for each, whichever way it is connected:
icon, name, what it may as second line (*Its sessions show here · May use this
Mac*), and how it is connected or when it was seen, with a chevron. *Add a phone
or computer* asks which way: *It uses this Mac* or *Its sessions show here*. A
device opens in the page, its name as title behind `chevron-left`: its name, how
it is reached, whether its sessions show here, the machines it may use, each with
*Take away*, and *Remove* with a sentence that says what ends; its button asks
once more, *Remove?*, in the same place. One of your own devices has *Opens the
sessions of all your machines* as second line; its page says who added it and when
(*Added by MacBook Air*, *2 weeks ago*), and has nothing to take away, and
*Remove from everywhere*, which asks in a dialog: what ends, then with a switch
each, on, those it let in, the newest first with the date, and *Its machine,
too*. A machine all of them have is removed *from this computer* or *from all my
devices*; one only this computer has can be given to the others. *Leave your
other devices* stands with *This Mac*. *Use from anywhere* opens in the same way.
Two sentences say what Tailscale is and what it takes. Under the title, which says
from where phones reach this computer now, stand three steps, each with `circle`,
or `circle-check` once the app sees it done, and what helps: a button, or for the
phone a small code. Below, *On this network*: a row for each address, with the
machine's name and the port, and *Tailscale*, once it has one there. What keeps other machines out stands on the
removed line's colour, with where to put it right.

**Permissions** has a switch and one line why for each. Where the system has said
no, the second line says so, and *Open System Settings* takes the switch's place.

## The phones

Touch first: targets at least 44 (Android 48 dp), 16 at the sides, stacked
screens. The same ground, the same panels and cards with radius 16, and
terminals in the same colours, so they have the app's ground. Android and iOS
have the same screens, order and words. Only what belongs to the system
differs: the back arrow, switches and sliders, sheets, gestures, the keyboard.

**Headers** are 56 tall. At the left back, or the switch of the first page; in
the middle the title, 17 semibold, and what it belongs to under it, 13 in
secondary; at the right what can be done. Buttons stand on capsules of 44 on
the fill, two in one where they belong together.

**Rows** in cards are at least 52: icon (20), 14, the title, a second line (13,
secondary), and at the right a value, a chevron or a switch. Names of sections
are 13 in secondary, on the rail of the card's text, 20 over and 8 under them.
**Buttons** are 48 tall and as wide as the page: one is filled, the others on
the fill; what ends or refuses has its words in danger. **Menus** are panels
of 248 under what opened them, rows of 48 with icons, groups divided by a
hairline.

**Sessions.** A switch of two icons, Sessions and Machines, and `plus` and
`settings`. The search field, 44. Filters, 32 tall, the chosen one on the
fill, the others with a hairline: All, Waiting, Working, Finished, and the
machine when there are several. *Needs you*: the session that waits longest is
a card with its question and its answers on it, 44 tall; each other one a card
of 52 with mark, name and question, that opens by a tap. Then the sessions by
machine, on the ground, 60 each: the mark in a tile of 40, the name 16
semibold, what it does or its title, and the trailing slot. The pinned ones come
first, with `pin` (14) in tertiary after the name. A swipe or a long press offers
pin, terminal, changes, rename and close; a shell is its terminal already. Closing
asks once; where the hub made the working tree, with a button that keeps it and one
in danger that removes it. Before the trailing slot, `bot` (16) and a number in
tertiary say how many subagents are at work.

**Earlier conversations** is the last row of Sessions (`history`), and takes along what
is in the search field. Its page has a search field and the same rows on the ground:
the agent's mark, the title, the folder and, when there are several, the machine, and
the age, or *open*. From three letters on *In what was said* follows: the line with the
words, on two lines at most, the words on the pressed fill, and the title under it.

**Machines.** A card each: name, a switch that leaves it out, the dot and
words of its connection and how many sessions.
Its page has the connection check, the diagnostics (`info`), how it is reached, a
shell, the folders used last, its name, and its removal. *Diagnostics* is a text of its
own page, 13 in the terminal's font, with `copy` in the header. *Add a machine* is the
one filled button. A machine the user's other devices could have as well has a row that
gives it to them, with their names, and one that all have can be removed from all.

**Usage** stands under the machines, a card for each account at a provider, whoever
spends it: the mark, name and plan, and under them the account where there are two of
one provider. Then each window with its name and what is left, a bar of that, 4 tall,
and when it starts over; money the provider reports, with a bar only where there is a
limit; and last, 13, who read it where and how long ago, and who else spends it. A bar is
`secondary`, `attention` from 20 % down and `danger` from 5. What is paid by key has a
card without bars. Numbers older than two hours are at 55 % and say how old.

**Your devices**, in Settings: a card with the others, each with its icon, its name and
when it was last seen, and one with this phone and *Leave*. A device's page says who
added it and when, and which machine it is, and has *Remove from everywhere*. That asks
in a dialog; what came in through it stands there in a card, a switch each, on for those
that stay, and a computer's machine in one of its own. Without others the page says how
to get there, with one button that adds a machine.

**What happened without the user** is a card on top of Sessions and of Machines, until
its `x`: a machine another device added, this phone removed by one, or shut out at one
machine and what to do there. Two things are asked in a dialog over any screen: whether
the other devices get a machine just added, with *Give* filled, and whether to join the
devices of another. Where an answer lets somebody in whose name the user has not
confirmed before, neither button is filled.

**Add a machine.** A card with `qr-code` in a tile of 72, what to do on the
computer, and *Scan*, filled: the camera opens after that tap, not before.
Under it, *Without a code*: Paste a link, Connect over SSH. The camera fills
the screen, with a frame and one sentence. Then *Connected to mac-mini*: a
check, that machine in a card, and *Show sessions*. The others join the card
when they are given on the computer, and a sentence says so then. A code that was used
or belongs to something else is a page that says what to do, *Scan a new code* or
*Update Miniphant there*, with *Scan again*. Another machine that asks is a sheet over any screen, with the six digits
and three buttons; on the iPhone the questions about the user's devices have the same
sheet, with `monitor-smartphone` in the tile and two buttons.

**Over SSH.** The server and the sign-in as cards of fields with their names
above them. A host key seen for the first time is a sheet with `shield-alert`,
the fingerprint, how to see it on the machine, and *Trust and connect*. No hub
there: *Install Miniphant on studio?*, with the line that does it, *Install*, filled,
which runs it in a terminal, a terminal over SSH, and *Try again*. When the line has
run, the phone connects by itself.

**New session.** The folders in a card, the ones used last first, with a search
and a row that browses; under them a card with Agent, Model, Effort and, when
there are several, Machine: the value and `chevrons-up-down`, which opens a menu,
300 wide, the one in force with `check`. For a folder in a repository there is a
switch before Machine, *Working tree of its own* (`git-branch`); on, it has a field
for the branch under it, and what stays behind is said under the card. An agent that
has to be signed in or installed first is in tertiary, with *Sign in* or *Install*
under its name; a tap on it opens a
sheet, *Sign in to Grok* or *Install opencode*, that says on which machine the agent's
own command runs, with *Cancel* and the filled button that starts it. More than twelve
models open as a sheet with a search instead of the menu. The button says where it
starts.

**A session.** The conversation has the screen. The header has mark and name
over the agent and the folder's name, and `square-terminal` and `ellipsis`,
whose menu has Terminal, Agent's screen, Execution, Files, Changes; Search, Pin,
Rename, Stop, Close. *Terminal* is a shell in the session's folder, over the
conversation: the same one each time, as long as it runs. *Agent's screen* is
what the agent draws itself. The menu of a shell has *New shell here* in place of
the first three. Steps as on the desktop, 36 a row; a tap opens one as a sheet.
What is sent along are the desktop's tiles, in the message and in the composer. What
is sent while the machine is away stands last, with `clock`, *Sends once connected* and
`undo-2`, which puts it back into the composer. What did not work is said in a line in
danger over the composer, never on it, until the user writes on or it no longer holds;
where there is little room, the offers and the conversation give way, and over the
keyboard of a phone that is turned the bar too, as over every form there, whose last
button does the same. What is written and attached is kept as it is typed. The composer is
a panel of two rows, under them if there are any: the text; `plus`, the agent's chip (its
mark and what it says of itself), how full its context is, `42 %` in secondary, and
send or stop, 36 and round. A tap on the figure says it in tokens and offers the
command that shortens it. From 80 % on the figure is in `program`, and over the text
stands `gauge` in attention with *Context 85 % full · /compact*. The menu of
`plus` has Camera, Photos, Files, Commands, Quick prompts. A text that begins
with `/` offers the agent's commands above it, 52 a row. A dialog the agent
opens is a sheet with its live terminal and the row of keys.

**A screen reader** hears a screen's name when it comes, each thing by one name, and an
answer block by block, as what has no room on the screen is not read with the rest. It
is told what it does not come to by itself: what an agent asks, that one finished and
how its answer begins, and what was answered. A swipe and a drag are actions of the row.

**Pages.** What a program of the machine serves, and the session's HTML files. A link or an
address in a text opens one, as does the list under *Pages* in the menu (`globe`): what is
typed there, a port, an address or a path, then what is served for this session, for others,
and the files. On one column it covers the conversation. From 640 by 480 on it stands beside
it, each a half with a hairline between. Its header is thin: `x`, the title with the
address under it, *Reload* (`refresh-cw`), *Tell the agent* (`message-square`) and the menu:
back, forward, *As on a computer* (`monitor`, 1280 wide), the address to copy, a file's source.
While it loads, a line of 2 in `secondary` grows on the header's hairline. The system's back goes back
in the page, then closes it. *Tell the agent* puts its picture, what is selected in it and its
address into the composer and opens the keyboard; the page waits as a chip over the
composer, as does whatever else is served for the session: `globe` (14) and the title, 13 in
`secondary`, on the fill, 32 tall in a row of 48. On an iPhone and an iPad the swipe from the
edge goes back in the page, then closes it. From 600 points on a page on an iPad offers *As on
a phone* (`smartphone`, 390 wide with a hairline at both sides) in the place of *As on a
computer*.

**Subagents.** While some are at work, the conversation's foot has a row with `bot` and
how many, which leads to them; so does the menu, after Execution. Their page is a tree,
each under the one that started it and 16 further in, those at work first: a spinner,
`check` in tertiary or `circle-x` in danger, what it is to do, its kind and what it does
now, and how long. One opens as a conversation without a composer. The sheet of a step
that started some has a card with them.

**Approvals and questions** stand over the composer, on the first page and in
the notification alike.

- An approval: `shield` in attention and a question in plain words, 17
  semibold, `Run this command?`; what the agent says about it, 15 in
  secondary; the command on `code`; then the answers as buttons in the agent's
  words: the one that allows once filled, those that allow more on the fill, the
  refusal in danger.
- On Android nothing of it is cut: every text wraps, and what has no room in 60 % of
  the window scrolls, with *More below* and `chevron-down` in accent at its foot, while
  the answers stay on show. Where the hub has only a part, *Show all of it?* stands above
  the command, and its button *Show all* opens the agent's screen. The notification has
  answers where all of the command and of their labels shows, and *Show all* where not.
  Of a long refusal, `No, and tell Codex what to do differently`, its button says `No`.
  As it comes in over other apps it has answers only where one line holds everything;
  else it shows four lines of the question, and the answers once it is unfolded.
- The iPhone does the same in 85 % of the room over the keyboard, three quarters of
  the list on the first page. What the hub could not read whole is offered first of
  all: *Show all of it?*, 16 semibold, and *Show all*, a small button that opens the
  agent's own screen. A notification without room for all has the same words and that
  button. Answers that are long themselves scroll, too, in at least two fifths of the
  card.
- A question: `message-circle-question`, the question, and the answers as
  rows with a radio mark and their explanation. A tap chooses; the one the
  agent recommends is chosen from the start. *Answer*, filled, below them
  sends it, and is off until something is chosen. *Other…*, with `pencil`,
  turns the answers into a field with *Back to the answers* and *Answer*.
- What cannot be read so has one button, *Answer in the agent's screen*.
- Afterwards one quiet line with the icon: `Allowed once · npm install`.

**Execution.** Newest first. Filters by kind, with their icons; what runs now
as a card on top with its time; the steps under your messages, as the
timeline. A step's sheet has its kind and name, how it ended, how long it took
and when it began in one line, then command and output on `code`, each with
`copy`, and `share` in its head.

**Terminal.** Drawn from cells, the full width, sized to the phone. On Android
the icons of [Nerd Fonts](https://www.nerdfonts.com), which programs such as
`lsd` print, come from a font of the app; one takes two cells where the next is
empty. The header has text size and copy. Over the keyboard the row of keys, 40
tall, 6 apart, on fills; an arrow is an icon. Ctrl and Alt hold for the next key,
on ink while they do.

**Settings.** A page of cards that lead to: Appearance, Agents, Conversation,
Terminal; Notifications, Security; About; each with what is set as its second
line. Appearance has Theme as tiles of 64, as on the desktop; a card with
*Colours* and the name of the theme; Light background and Dark background as
tiles too, only while the colours are Miniphant's own; then text size and
language. *Colours* opens a page with one card, Miniphant first and then the
themes of the desktop: a sample of 64 × 28, radius 8, a hairline around, the
theme's ground with six of its colours as dots of 6; the name, *Dark only* under
it where that is so, and a `check` in accent on the chosen one. A tap colours the
whole app at once. Agents has the folder a new session begins with.

**Commands and paths** in the terminal's font break at spaces and after
slashes, never inside a word at its hyphen; a short one in a sentence does not
break at all.

**What a sentence says.** What can be done, not what is not. In this order: the app
does it, and says nothing or what it does (*Reconnecting…*); it offers it, as a
question or a verb with the button and the key that do it (*Start Miniphant on
gpu-02?*, *Show all*); it names the way, the step first and the reason after it and
shorter (*Sign in to Codex first*); and where nothing can be done, the fact in the
fewest words (*No changes*, *No matches*). A button or a line does what it says. What
may do harm is said plainly and first: that something ends, that work is not
committed, that a machine is not known.

**Empty and loading.** An empty list is one short line, with one button if
there is something to do. Loading is a spinner before the line it belongs to.
An error is one sentence in danger under the thing that failed, and what can be done
about it stands in it or beside it.

### Wide screens

An iPad, a tablet and a window of theirs show more than one column. Which ones follows
from the size of the app's window in points (Android: dp), never from the kind of device:

| window | columns |
| --- | --- |
| narrower than 700, or lower than 500 | one, as on a phone, whichever way that is held |
| from 700 | the list, 320, and what is open |
| from 900 | the same; while something stands beside a session, those two alone, half each |
| from 1280 | the list, and both of them, half each of the rest |

- **The list** is the first page of the phones, with its header: sessions, or machines.
  What is open has the fill, radius 12, 8 beyond the row's text at both sides; a card,
  too. A tap shows the other one at once, without a movement. A row's second line
  leaves out the agent's name, which its mark says: there is less room for it.
- **What stands beside a session** is what is opened from it: a shell, the agent's
  screen, changes, files, execution, subagents, a page. Opening another takes its place. Where
  there is no room beside, it is pushed over the conversation.
- On the ground, divided by a hairline over the whole height, as the
  [desktop's window](#the-desktop-window).
- **Headers** as on the phones, one a column. The first page of a column has no arrow.
  The middle column has `panel-left` at its left, which puts the list away and brings
  it back; where the list only made room, it comes over what is open, which then lies
  under the scrim, until something is chosen or the scrim is tapped. While the list is
  not in sight, the dot in attention on that button says that a session waits. The
  column beside a session has `x`, which closes it. What is pushed has the arrow, and goes
  back in its column alone.
- **Measures.** A conversation, its composer and its card are 700 wide at most; cards
  and forms 640; what stands alone in the middle of an empty page 480: each in the middle
  of its column. Files, changes and terminals have all of theirs. Without a machine there
  is one column of 480 in the middle of the window.
- **Nothing open**: the session that was open last; else our own mark, 72 in `pressed`,
  and *New session*, small, under it.
- **Nothing is lost** when the window gets another size: what is half written, the line
  one reads, an open step, a folder of the files, a terminal. A terminal takes the size
  of its column.
- **Sheets** have the system's size for such a screen, one with a live terminal the larger
  one. What asks before something ends points at the row or button it came from; a tap
  beside it is *Cancel*.
- **A pointer** lights a button or a row as it does the system's own. **Keys** are those of
  [the standard keyboard](keys.md#the-standard-keyboard), in the system's menus.
- **Dragged in**, a picture or a file goes into the message. While it is over the
  conversation that has a line of 2 in `accent`, radius 16, 4 inside its edge.
