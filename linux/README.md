# Miniphant for Linux

The desktop app for Linux: the coding agents and shells of every paired
machine in one window, worked from the keyboard, with the same keys and the
same configuration file as the Mac app. This file is the design; what was
tried is at the end.

## Decisions

| Area | Decision | Why, and what else was weighed |
| --- | --- | --- |
| Toolkit | GTK 4 with libadwaita, through gtk4-rs (`gtk4` 0.11, `libadwaita` 0.9, built against GTK 4.18 and libadwaita 1.7 as in Debian 13). | The app is Rust like the hub, so it uses the crates it shares with the Mac app directly, without UniFFI: `mphant-desk` for windows, keys, commands and pickers, `mphant-client` for the connection, `mphant-render` for formulas and SVG. GTK is the toolkit of GNOME and works on every other desktop. Qt has no maintained Rust binding of the same depth; a web view would leave the terminal without a native widget. |
| Who decides | `mphant_desk::Desk`. The app hands it every key, click and piece of news (`src/app.rs`), draws what `Desk::shown` says and carries out the effects it asks for (`src/app/effects.rs`). | Both apps behave alike, and what a key means is tested without a display. |
| Terminal | VTE 2.91 for GTK 4 (`vte4` 0.10, VTE 0.80) as a screen only: no program runs in it. It is fed what the hub sends (`src/terminal.rs`), is always as large as the hub says the terminal is, and what is typed goes back to the hub. | libghostty is what the Mac app embeds, but on Linux it is not a widget: `libghostty-vt` is the terminal engine without a renderer. Revisit when a GTK widget built on it exists. |
| Keys to a program | Written by `mphant_term::keys`, not by VTE. | VTE does not know the kitty keyboard protocol, by which agents tell Shift+Enter from Enter. |
| Input methods | One `GtkIMMulticontext` of the app's own (`src/input.rs`), off while an agent's text field is in Normal mode and wherever the app has the keyboard. | VTE's own cannot be switched off, nor asked whether it composes. On Wayland an input method gets the keys before the app does, so Normal mode only works with it off. Keys are read on a Latin layout: one the user has, or else the US one. The same goes for a command's name after `:`, up to its first space (`src/desk/picker.rs`). |
| Conversation | The app's own field for every agent (`src/desk/talk.rs`), a native text view with the desk's Vim keys over it. What the agent opens itself is its real terminal, the same VTE widget clipped to those rows (`Clip` in `src/panes.rs`), in a popup over the conversation. | One field in the app's design, whatever the agent's looks like, with nothing of the agent's lost. The terminal has the size of the popup's inside, so a popup never cuts a row. |
| Pages | WebKitGTK 6.0 (`webkit6` 0.6), made when the first page is opened (`src/page/web.rs`). The client core listens at the page's own port of this computer's loopback (`DoorWay::Ports`). What pages keep is in memory, for each machine apart. | It is the web view of GNOME, and its runtime and Debian have it. WebKitGTK could also go through the core's proxy with a password, but takes one for all addresses or none: the fonts and pictures a page has from the internet would go there as well. The browser, which *Open in the browser* leads to, has the same way at a port. |
| WebKit's sandbox | It stays on. Outside of a Flatpak the app tries bubblewrap once before the first page (`src/page/sandbox.rs`), and says what to allow where that fails. | Where bubblewrap may make no user namespaces, WebKitGTK ends the whole app. |
| Long conversations | Only the messages and steps near the window are widgets (`src/reel.rs`). How tall the others are is measured while there is nothing else to do, so the scrollbar is right and what is on show never moves. | An agent runs for days, and each message is a dozen widgets: 10,000 steps took 550 MB and four seconds to open. `GtkListView` guesses the heights of what it has not shown, and does not stay at the end of a text that grows. |
| Colours | The theme chosen in the settings, one of the app's or a file of the user's; `mphant_desk::palette` makes the app's colours from it, and `src/desk/theme.rs` sets them as variables of the stylesheets. With an opacity below 1 the ground of the window lets the desktop through; what stands on it stays legible. | Panels and terminals are one, with any theme (`docs/visual-design.md`). libadwaita's own colours are set to the same variables. GTK cannot blur what is behind a window, so the setting for it is not shown here. |
| Settings | `mphant_desk` tells every setting as data; `src/settings/pages.rs` makes rows of it and `src/form.rs` draws them and works them from the keyboard. What is changed is written into the configuration file, whose comments stay. | One source for both apps and for the file. The first start (`src/welcome.rs`) has the same rows. |
| Icons | One family, `design/icons`, written into `data/icons` as outlines by `design/icons/build.py` and drawn by `src/desk/icon.rs` in the colour of the text beside them. `build.rs` puts them into the program. | The agents' marks and the lines are the same in every Miniphant app. An icon theme's icons would be others on every desktop. |
| Notifications | `GNotification` through `GApplication`: GIO sends it through the notification portal in a Flatpak, and to the desktop's notification server otherwise. | One API for both. What is on screen in the focused window is not announced. |
| Sounds | `GtkMediaFile`, for the files the configuration names. | GTK plays them through GStreamer, which the GNOME runtime and every distribution's GTK have; no sound library of our own. |
| Logins | The logins of the machines and the key this computer is known by are files that only the user can read, in `~/.local/share/miniphant/logins` (`src/store.rs`). The list of machines and the state of the window are `app.json` beside the configuration file. | As SSH's keys and the hub's own files are. A keyring asks for its password at a moment when nobody expects it, is missing on small desktops, and any program of the user may read it once it is open. |
| Other machines | `mphant-client` connects to them (`docs/reach.md`), looks for those nearby and runs the system's `ssh`; `src/app/adding.rs` carries out what the desk asks for on the way. What `ssh` needs a person for runs in a shell on this computer that ends once it is through. | No address or port to type, and the user's own SSH configuration, keys and agent. mDNS is spoken by the app itself, so neither Avahi nor a permission is needed. |
| Updates | The app asks GitHub for the releases once a day with `curl`, which the GNOME runtime has (`src/app/updates.rs`). A Flatpak beside the installer's hub is updated by `packaging/install.sh`, run on the host; for any other the release's page opens. | Flatpak itself knows no newer version: the bundle comes from no repository. |
| Packaging | A Flatpak (`dev.miniphant.Miniphant.yml`, GNOME 51 runtime, VTE built in the manifest), without the hub, which `packaging/install.sh` installs. `mphd` of this computer runs on the host through `flatpak-spawn --host` (`src/host.rs`), to be let in and to say how it is reached. | An AppImage would have to carry GTK, libadwaita and VTE and still depend on the host's GLib. |

## The window

- **Sidebar**: New session and Earlier conversations, rows like the others,
  then every session under its machine (named only when there are several),
  with its agent's mark and its number in front, what the agent does or asks
  on a second line, and one sign at the end: the spinner while it works, the
  orange dot while it waits for you, a dot in ink when it finished unseen, and
  else its age. Under the pointer a button in the place of that sign ends the session.
  The row's menu opens the session beside the window with the keyboard, as
  Ctrl and a click do, renames or ends it, and opens again what ended last. At
  the bottom what is left of the agents' limits, of all machines together
  (`src/usage.rs`), and the settings. It stands at the left or the
  right; hidden, a button in its corner of the window brings it back, with the
  orange dot while a session waits.
- **Windows**: a session's terminal, its conversation, its steps alone
  (Execution), a folder, a file, the changes, the keys. Lines between them
  can be dragged. With several windows each has a head that names what it
  shows; the one with the keyboard has a line in the accent colour. What one
  goes to from a session has a head in any case, which begins with the way
  back: a click there does what `q` does, and the back and forward buttons of
  a mouse what `Ctrl-o` and `Ctrl-i` do. A window that was just split off has
  the picker in it. Above them the tabs, or with one tab what the window with
  the keyboard shows.
  Tabs there is no room for are counted at the bar's ends: a click goes to
  the nearest one, a right click lists them.
- **First start**: one page in place of the empty window, until a machine is
  there or it was left: agents on this computer, each agent that can be used or
  set up here with its account (`Sign in` and `Install` run the vendor's own
  command in a popup terminal, which `Ctrl-w c` closes), colours, keys,
  permissions, other devices. Nothing on it is required. The command
  `app.welcome` and Settings › About show it again.
- **New session**: a folder is chosen, and under the list stands what will
  run in it: agent, model, effort and, with several, the machine, each with
  its key.
- **Conversation**: the text field, or the message under the cursor, has a
  frame in the accent colour while it has the keyboard. Under the text field
  stand the agent, its model and its effort; a click on one lists its others. Attached files are tiles, in the text field
  and in the message that was sent; Return or a click on one opens it in a
  window beside.
- **Steps**: a line for each, with its icon, what it worked on, the lines it
  added and removed and how long it took. Return or a click opens what went
  in and came out below it: the lines that matter, then all of them.
- **Questions**: an agent's question or approval is a card over the text
  field, answered with a digit, Return or a click, or in your own words.
  Nothing in it is cut: what is too long for the window scrolls, `Ctrl-d` goes
  on in it, and a line below says how much is left.
- **Status line**: the mode on its own colour, the session, what is shown or
  the branch with its changes, keys typed so far, the keys that count now,
  each of which can be clicked, the place in a text, and how many sessions
  wait, with the key that leads to the next. The way out of a program stands
  beside its mode.
- **Screen readers**: what has the keyboard has GTK's focus, too, by its name: the
  conversation, a text, the agent's terminal, the field of a list or a search, which leads to
  the row that is chosen. A conversation is a log of articles, each of who
  wrote it, with its headings, tables and code; a text can be read whole, the changes with
  their signs. What the cursor comes to, the answer that is chosen, a card with all that it
  asks, and that a session waits or is done are said once; an answer that is still written, when
  all of it is there.
- **Settings**: General, Agents, Appearance, Keys, Notifications, Devices,
  Permissions, About, with `j` `k` between rows, `h` `l` to change a value,
  `l` or Return to go into a page, a row or its list, `h` to go back,
  Return to act and Tab between the pages and a page; `x` takes back what the
  file sets. Going through the colours paints the whole app, Return keeps
  them, Esc does not. While the file has an error nothing is written, and the
  page says so.
- **Devices**: this computer first (its hub, start at login, how it is reached), then
  one row for each phone and computer, whichever way it is connected. Its own
  page has its name, whether its sessions show here, which machines it may
  use, and Remove, which ends all of it.
- **A phone or computer is let in** with a code to scan, or its link. Once
  it is there, the app asks whether it is the user's own, and so gets all
  machines. While there is no phone, a row in the sidebar opens that sheet.
- **The user's devices** know each other (`src/app/circle.rs`): what one adds
  the others have, and what one removes is gone from all. What they know is
  kept with the logins, as it holds the key this computer signs with.
- **A machine is added** in a picker: those nearby, where both screens show
  the same six digits, the hosts of `~/.ssh/config`, or a link, pasted or
  opened with the app (`miniphant mphant://pair/…`), which waits for Return.
  A machine is known by its hub's certificate, never by its name. The hub on
  this computer takes one switch, which installs it when it is missing; when
  its login is lost it is made anew without a question. A machine that wants
  in here is a card over everything.

Keys and commands are the desk's: `docs/keys.md`. Beside them a terminal
keeps what terminals on Linux have: Ctrl+Shift+C and Ctrl+Shift+V for the
clipboard, Shift+PageUp and Shift+PageDown for the scrollback, Ctrl and a
click on a link.

The configuration file is `~/.config/miniphant/config.toml`, and themes of the
user's own are beside it in `themes`; both are read again whenever they change.
The files of other terminals are read only to import from them
(`src/import.rs`, `mphant_desk::import`).

## Building and trying

```sh
cd linux
cargo build --release            # needs GTK 4.18, libadwaita 1.7, VTE 0.80 (gtk4), WebKitGTK 6.0
target/release/miniphant
```

Debian and Ubuntu: `libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev
libwebkitgtk-6.0-dev`, and `libgtk-4-media-gstreamer gstreamer1.0-plugins-good` to
hear sounds.

Pages open in the app where programs may make user namespaces, as on Debian. Where they may
not, as on Ubuntu, the Flatpak opens them all the same. A build of your own needs
`sysctl kernel.apparmor_restrict_unprivileged_userns=0` there, which takes that protection
from every program on the computer, and `sysctl kernel.unprivileged_userns_clone=1` on a
Debian where it was turned off.

Without a Linux desktop, in a container:

```sh
just linux-check                          # format, clippy, tests
linux/test/container.sh cargo build       # or any command, in linux/
linux/test/container.sh test/scene.sh     # screenshots in linux/target/scene
linux/test/container.sh test/talk.sh      # what waits to be sent, and subagents
linux/test/container.sh test/flow.sh      # what one types by habit, and the ways back
linux/test/container.sh test/pointer.sh   # a click on whatever takes one
linux/test/container.sh test/select.sh    # selecting in a conversation, and copying it
linux/test/container.sh test/pages.sh     # a site of Vite's and slides beside a conversation
linux/test/container.sh test/heard.sh     # what a screen reader gets of it
linux/test/container.sh test/first.sh     # the first start, the settings
linux/test/container.sh test/devices.sh   # three computers whose apps know each other
linux/test/container.sh test/machines.sh  # two machines, one of them away for a while
linux/test/container.sh test/gallery.sh   # the desk's parts in every theme
docker volume rm miniphant-linux-target; docker rmi miniphant-linux
```

`test/session.sh` makes a desktop session (session bus,
accessibility bus, `test/notifications.py` as the notification server, a
silent speaker, Xvfb), `test/hub.sh` a hub with stand-ins for Claude Code
(`test/claude.py`) and Grok (`test/grok.py`), and `test/scene.sh` goes through the app
with the keyboard, checks what reached the agent and what the app says to a
screen reader (`test/drive.py`), and photographs it: in the light theme, or
`test/scene.sh dark`, or `test/scene.sh tokyo` in a theme of the user's own.
`test/first.sh`, with the same choices and `ja` for Japanese, starts without a
hub and goes through the first start and every page of the settings with the
keyboard alone; with `tokyo` it brings the theme over from Ghostty. Whether the
app reads a file of another terminal unasked is checked in both.
`test/composing.sh` types Japanese with an input method.
