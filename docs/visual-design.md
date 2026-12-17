# Miniphant visual design

This is the whole visual design of the apps (macOS, Linux, Android). An
older direction in the code or in older notes (Tokyo Night, Ghostty colours,
monospace everywhere, coloured state dots, key caps, status lines, avatar
tiles, bundled fonts, pill buttons, two-line session rows, "Open terminal
beside") is void.

The look is black and white, laid out like DeepSeek Harness (dsh): its
structure and geometry are borrowed, its colour is not. Where this file and
the mockups disagree, the mockups are wrong and get fixed.

## Mockups

- Sources: `design/app/styles.css` (every value below), `mac.html`,
  `android.html`, and `diffs/*.diff` (the example diffs).
- Build: `cd design/app && python3 build.py > all.html`, then open
  `all.html`. The Light / Dark buttons at the top switch every frame; `#dark`
  in the address or the D key does the same.
- Frames: macOS chat with the right pane on Diff, a new session, a bot chat
  with folded steps and an approval, the Settings sheet, the inbox, a call;
  Android sessions, session chat, the session's pane on Diff, bots, bot chat,
  inbox, call; a notes frame with the tokens.

## Rules

1. If removing an element loses no information and no affordance, remove it.
2. The default state is not drawn: idle, online, sent, finished and seen
   have no mark.
3. State changes never move the layout: reserve the slot.
4. Align to the text: names, second lines, card titles and field text share
   left rails.
5. Spacing only from 2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 48.
6. No animation except the spinner, the call level bars, and the platform's
   own transitions (sheet, split view, sidebar collapse).
7. Colour only where the colour itself is the information (below).
8. The system font everywhere; the platform monospace only for code, JSON,
   diffs, commands and terminal text.

## Tokens

Every value per theme; anything not listed is the ink at an opacity. No
colour literal exists outside the theme definition.

| token | light | dark | used for |
|---|---|---|---|
| background | `#FFFFFF` | `#151517` | window, panes, bars |
| ink | `#0D0D0D` | `#F5F5F5` | text, icons, the primary button, switches that are on |
| text secondary | ink 56 % | ink 60 % | second lines, header details, steps, unselected tabs, composer controls |
| text tertiary | ink 36 % | ink 40 % | placeholders, ages, section headers, step targets, line numbers, disabled |
| sidebar | ink 2.5 % over background (≈ `#F9F9F9`) | ink 2.5 % over background (≈ `#1B1B1D`) | the sidebar's surface |
| fill | ink 5 % | ink 9 % | selected row and tab, your message, default buttons, selects, wells |
| fill pressed | ink 9 % | ink 15 % | hover and pressed of the above, a selected tile, switch track off |
| line | ink 10 % | ink 15 % | dividers, pane edges, groups, cards; a hairline |
| raised | `#FFFFFF` | `#222224` (ink 6 % over background) | the composer, sheets |
| lift | 0.5 px black 10 %, 0 2 6 black 3 %, 0 10 28 black 3 % | 0.5 px white 12 %, 0 8 24 black 30 % | the composer's shadow |
| scrim | black 20 % | black 50 % | behind a sheet |
| attention | `#FF9500` | `#FF9F0A` | it waits for you |
| danger | `#FF3B30` | `#FF453A` | it failed, or it ends something |
| diff added | text `#1A7F37`, line `rgb(230,244,231)` | text `#3FB950`, line `rgb(31,49,36)` | inside the diff view only |
| diff removed | text `#CF222E`, line `rgb(252,230,226)` | text `#F85149`, line `rgb(60,31,27)` | inside the diff view only |

The theme follows the system by default; Settings offers Light / Dark /
System.

**Hairline.** Lines are one device pixel: 0.5 pt on a Retina Mac, 1 px on a
1× screen, the thinnest pixel on Android and GTK. Card outlines that must
hold up next to a fill (approval cards) are 1 px.

### Type

| role | size / line | weight |
|---|---|---|
| content: messages, row names, settings rows | 14 / 22 (Android 16 / 23) | 400 |
| controls, buttons, steps, header details | 13 / 20 (Android 14 / 21) | 400; button labels and selected tabs 500 |
| second lines, captions, ages, section headers | 12 / 16 (Android 13 / 19) | 400 |
| header name, card title, settings section label | 14 or 13 | 600 |
| page title in Settings | 18 / 24 | 600 |
| code, diffs | platform monospace 12 / 20 (code in text 12.5) | 400 |

Hierarchy comes from weight and text level, not size. Sentence case, no
trailing period on labels, no upper case.

### Radius

One scale, chosen by the height of the thing:

| radius | for |
|---|---|
| 4 | under 20 tall: inline code, key caps |
| 8 | 20–31 tall: tabs, icon buttons |
| 12 | 32–44 tall: buttons, selects, rows, wells, composer controls |
| 16 | grouped content: theme tiles |
| 20 | cards, settings groups, your message |
| 28 | composer (Android 24), sheets |

The send button is round. Nothing else is a pill.

### Layout (macOS and Linux)

| piece | size |
|---|---|
| sidebar | 280 default, drag 264–420, remembered; collapses from the icon at its top right; below a 1024 window it collapses on its own |
| title bar / pane header | 52 tall |
| centre | at least 400 |
| reading column | `clamp(680, 64 % of the centre, 880)`, never wider than the centre minus 48 |
| composer | the column + 32 wide, centred under it, 16 from the bottom |
| right pane | opens at 45 % of the window, drag 300 to 70 %, never leaving the centre under 400; remembered per session |
| Settings sheet | 840 × 660, centred over the window |

Android keeps its own structure: bottom tabs, stacked screens, full-width
content with 16 side margins, the composer at the bottom above the keyboard.

## Colour and marks

- **Attention**, an 8 pt orange dot: a bot with a pending approval, a
  blocked session, and the Inbox tab while anything waits. Only ever a dot;
  never text, fills, borders or icons.
- **Danger**, red: the End-call button, the confirm button of a destructive
  confirmation, a failed step's text, an inline error sentence. A destructive
  action on a page (Remove, Delete) is a default button; red appears only in
  its confirmation.
- **Diff**: added lines on a green line fill with a green `+`, removed lines
  on a red fill with a red `−`, and the `+N −N` counts in green and red, all
  only inside the diff view (the right pane's Diff tab and Android's Diff
  screen). The same counts anywhere else (a step line, a folded summary) are
  tertiary text.
- **Working**: a small ink spinner. **Finished, not yet seen**: an 8 pt ink
  dot.
- An offline machine: its section header reads `name · offline` and its rows
  are at 50 % opacity.
- Nothing else is coloured: no syntax colouring, no tinted icons, no
  coloured tags, avatars, identity colours, gradients or tinted surfaces.
- Shadows: the composer's lift, and the shadow the platform gives menus,
  popovers and sheets. No other shadow inside the window.
- The embedded terminal is the user's terminal and keeps its own colours.

## Pieces

One implementation of each, used everywhere.

### Sidebar (macOS, Linux)

Top to bottom:

1. The title bar row (traffic lights on macOS), with the collapse icon
   button at the right.
2. A full-width outline button, 36 tall: **New session** on the Sessions
   tab, **New bot** on the Bots tab. Outline = background colour plus a
   hairline; it is the only outline button.
3. The tabs Sessions / Bots / Inbox, sharing the width equally.
4. The list: a section header per machine (tertiary 12, shown only when
   more than one machine is paired), then its rows.
5. At the bottom, a **Settings** row in secondary text.

The sidebar sits on the sidebar fill with a hairline on its right edge. No
brand, no leading icons, no account row.

### Row

One line: the name (14) and **one trailing slot**, 28 wide, right aligned.
The slot holds the first that applies: spinner, attention dot, ink dot, or
the age of the last activity (`4m`, `3h`, `2d`, `3w`) in tertiary 12. 32 tall,
padding 0 12, radius 12; selected = fill. The same height in every state. No
leading icon, dot or avatar. Bots and inbox rows follow the same rule.

Android: 52 dp rows, the same slot.

### Header

The name in semibold, then on the same line in secondary the details that
used to be a row's second line: `engine · path · machine` for a session,
`engine · model · machine` for a bot. They cut with an ellipsis from the
end. Icon buttons at the right; for a session the last one toggles the right
pane (on = fill). Android: two lines (name, details) in the top bar, and the
pane icon pushes the pane screen.

### Tabs

Text; the selected one on a fill, radius 8, medium weight. 28 tall on the
desktop, 36 dp on Android.

### Buttons

Rounded rectangles: 32 tall (Android 44 dp), radius 12, label 13 medium.

- Default: fill.
- Primary: ink background, background-coloured label; **at most one per
  view**.
- Danger: red background, white label.
- Outline: background plus hairline; only the sidebar's New button.
- Plain: secondary text, no background.
- Disabled: 50 % opacity, never another colour.

**Icon button**: 28 square, radius 8 (Android 44–48 dp, radius 12), icon in
secondary (macOS) or ink (Android top bars); fill when hovered, pressed or
on. Each has an accessibility label and, on the desktop, a tooltip. An icon
stands alone; labels do not get icons beside them.

### Messages

- **Your message**: right aligned, fill, radius 20, padding 10 / 16, at most
  78 % of the column (Android 84 %).
- **Reply**: plain on the background, Markdown rendered, inline code on a
  fill with radius 4, blocks in a well.
- **Copy**: one icon button under a reply, drawn only while the pointer is
  over that reply (and while it has keyboard focus). It copies the reply as
  Markdown. Nothing else sits under messages: no time, no thumbs, no share.
  Android has no hover: a long press on the reply offers Copy.
  (The mockups draw the button under one reply as if hovered.)

### Steps

- **While a turn runs**, its steps show one per line, secondary 13: the verb
  or tool (`Edit`, `mail: search`), then its target in tertiary, then
  `+N −N` in tertiary at the right when the step changed a file. A spinner
  leads the step that is running. A failed step's text is red.
- **When the turn ends**, its steps fold into one line above the reply:
  `Worked · N steps · T ›` in secondary, with a hairline under it. A click
  (tap) opens it in place: the summary gets a `⌄`, the steps follow, the
  hairline moves under the last step. The summary of a turn with a failed
  step reads `Failed · N steps · T ›`. The layout above does not jump.

### Approval card

Hairline 1 px, radius 20, padding 16: the title in semibold, one secondary
line saying who asks, a **well** (fill, radius 12, monospace 12) with the
exact input, then the buttons: right aligned on the desktop, equal halves on
Android. An approval is Deny (default) / Allow (primary). No colour band.

### Composer

One raised card with radius 28 (Android 24) and the lift shadow; no outline
of its own beyond the shadow's hairline. Two rows:

1. The field: 14 / 24 text, padding 14 / 18, placeholder `Message <name>` in
   tertiary. It grows with its text up to 10 lines, then scrolls. In an empty
   new session it starts four lines tall.
2. The control row, all controls 32 tall with radius 12, text in secondary
   with a `⌄`, a fill on hover:
   - `+` at the left: attach a file, commands, voice.
   - The **permission switch**, only for an engine that can change its
     permission mode during a session (its own names, e.g. claude's
     Default / Accept edits / Plan; codex's Read only / Auto / Full access).
     Absent otherwise, with nothing reserved in its place.
   - At the right: Model, then Effort where the engine has one.
   - The send button, 32 round (Android 36): ink with a background-coloured
     arrow; fill with a tertiary arrow while the field is empty; a square to
     stop while a turn runs, in the same place and size.

Nothing under the composer. During a call the card holds one row: level
bars, "Speaking", the time, Mute (default) and End (danger).

### New session (macOS, Linux)

A session with nothing said yet shows the composer in the middle of the
centre, a little above half height, with two selects above it: where
(`machine · folder ⌄`) and which engine (`claude ⌄`). Nothing else: no logo,
title or hint. After the first send the composer moves to the bottom and
the selects go away (the header now says the same). Android keeps the
composer at the bottom.

### Right pane (macOS, Linux)

One pane at the right of a session, replacing "Open terminal beside". It is
opened and closed with the header's pane button.

- Header (52): the tabs **Terminal · Files · Diff**, then icon buttons to
  make the pane fill the window and to close it. A hairline under it and on
  its left edge.
- **Terminal**: the session's live terminal, as the session pane showed it
  before.
- **Files**: the session's working folder as a list, the path as a
  breadcrumb above it.
- **Diff**: a bar with a select of what to show (`Turn 1 · 2 files ⌄`, or
  all changes since the session began) and the total `+N −N`; then per file a
  40-tall header (path in medium 13, its counts, a fold chevron) and a
  unified diff: old and new line numbers in tertiary, the `+` / `−` marker,
  the code in monospace 12 / 20. Hunk headers on a fill in tertiary. Long
  lines cut with an ellipsis; the pane scrolls.

Android: the pane is a screen pushed from the session's top bar, with the
same three tabs under the top bar (36 dp, radius 12) and the same content.

### Settings (macOS, Linux)

A sheet over the window (scrim behind it), radius 28, on the raised
surface:

- Header (60): "Settings" in 15 semibold, a close button at the right.
- A left list, 208 wide: General, Voice, Devices. Rows 36 tall, radius 12,
  selected = fill and medium weight.
- The page: its title (18 semibold), then sections: a label in 13 semibold
  above a **group**, a hairline card with radius 20 whose rows (at least 56
  tall, padding 10 / 16) are split by hairlines. A row is a label (optionally
  a secondary line) with one control at the right: a select (fill, radius 12,
  32 tall), a switch (ink when on), or a default button.
- **Appearance** is three tiles, Light / Dark / System, each with a small
  preview of the window in that theme; the selected tile has the pressed
  fill and a 1 px ink outline.

Esc and the close button dismiss it; changes apply at once. Android keeps
Settings as a pushed screen with the same groups, tiles and selects.

### Empty and loading

An empty list is one short line of secondary text ("No bots yet"),
optionally one default button. Loading is a spinner leading the line it
belongs to. An error is one direct sentence in red under the thing that
failed.

## What was taken from dsh, and what was not

Taken: three columns with one tabbed right pane; a resizable sidebar on its
own surface; one-line rows with ages; the two-row composer with a soft
shadow; finished steps folded into one line; the adaptive reading column;
the centred composer of a new session; rounded-rectangle buttons; the radius
scale; hairlines; 14 / 13 / 12 type; a settings sheet with a left list,
grouped cards, filled selects and theme tiles; the near-black dark
background.

Not taken: the blue accent (send, links, focus, active tab, bubble tint),
the blue-grey neutrals, coloured states and icons, syntax highlighting,
branding and the hero title, leading icons on rows, the amber approval band,
the row of actions under every message, the turn meter under the composer,
underlined tabs, hover fades and the thinking shimmer.
