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
| Input methods | One `GtkIMMulticontext` of the app's own (`src/input.rs`), off while an agent's text field is in Normal mode and wherever the app has the keyboard. | VTE's own cannot be switched off, nor asked whether it composes. On Wayland an input method gets the keys before the app does, so Normal mode only works with it off. Keys are read on a Latin layout: one the user has, or else the US one. |
| Conversation | The app's own field for every agent (`src/desk/talk.rs`), a native text view with the desk's Vim keys over it. What the agent opens itself is its real terminal, the same VTE widget clipped to those rows (`Clip` in `src/panes.rs`), in a popup over the conversation. | One field in the app's design, whatever the agent's looks like, with nothing of the agent's lost. The terminal has the size of the popup's inside, so a popup never cuts a row. |
| Colours | The terminal's theme, from Ghostty's configuration (`src/ghostty.rs`) or the app's own; `mphant_desk::palette` makes the app's colours from it, and `src/desk/theme.rs` sets them as variables of the stylesheets. | Panels and terminals are one, with any theme (`docs/visual-design.md`). libadwaita's own colours are set to the same variables. |
| Icons | One family, `design/icons`, written into `data/icons` as outlines by `design/icons/build.py` and drawn by `src/desk/icon.rs` in the colour of the text beside them. `build.rs` puts them into the program. | The agents' marks and the lines are the same in every Miniphant app. An icon theme's icons would be others on every desktop. |
| Notifications | `GNotification` through `GApplication`: GIO sends it through the notification portal in a Flatpak, and to the desktop's notification server otherwise. | One API for both. What is on screen in the focused window is not announced. |
| Sounds | `GtkMediaFile`, for the files the configuration names. | GTK plays them through GStreamer, which the GNOME runtime and every distribution's GTK have; no sound library of our own. |
| Keyring | The logins of the machines and the key this computer is known by (credentials) go to the Secret Service through `oo7`, which uses the secret portal inside a Flatpak and GNOME Keyring or KWallet over D-Bus outside one. The list of machines and the state of the window are `app.json` beside the configuration file. | `oo7` is pure Rust, which keeps libsecret out of the build. |
| Other machines | `mphant-client` finds the way to them (`docs/relay.md`), looks for those nearby and runs the system's `ssh`; `src/app/adding.rs` carries out what the desk asks for on the way. What `ssh` needs a person for runs in a shell on this computer that ends once it is through. | No address, port or firewall rule to type, and the user's own SSH configuration, keys and agent. mDNS is spoken by the app itself, so neither Avahi nor a permission is needed. |
| Packaging | A Flatpak (`dev.miniphant.Miniphant.yml`, GNOME 51 runtime, VTE built in the manifest), without the hub, which `packaging/install.sh` installs. `mphd` of this computer runs on the host through `flatpak-spawn --host` (`src/host.rs`), to be let in and to choose its relay. | An AppImage would have to carry GTK, libadwaita and VTE and still depend on the host's GLib. |

## The window

- **Sidebar**: New session, a row like the others, then every session under
  its machine (named only when there are several), with its agent's mark in
  front, what the agent does or asks on a second line, and one sign at the
  end: the spinner while it works, the orange dot while it waits for you, a
  dot in ink when it finished unseen, and else its age. Ctrl and a click
  open a session beside the window with the keyboard. At the bottom the
  agents' usage and the settings.
- **Windows**: a session's terminal, its conversation, its steps alone
  (Execution), a folder, a file, the changes, the keys. Lines between them
  can be dragged. With several windows each has a head that names what it
  shows; the one with the keyboard has a line in the accent colour. Above
  them the tabs, or with one tab what the window with the keyboard shows.
- **Steps**: a line for each, with its icon, what it worked on, the lines it
  added and removed and how long it took. Return or a click opens what went
  in and came out below it: the lines that matter, then all of them.
- **Questions**: an agent's question or approval is a card over the text
  field, answered with a digit, Return or a click, or in your own words.
- **Status line**: the mode on its own colour, the session, what is shown or
  the branch with its changes, keys typed so far, how many sessions wait,
  and the place in a text.
- **Settings**: General (theme, colours, the configuration file and what is
  wrong in it), Machines (how each is reached, check, name, remove, and
  whether others nearby see this computer), Devices (what may reach the
  machines, on all of them), Relay (of the hub on this computer), About.
- **A phone or computer is let in** with a code to scan, or its link. Once
  it is there, the app asks whether it gets the other machines too. While there is no phone, a row in the
  sidebar opens that sheet.
- **A machine is added** in a picker: those nearby, where both screens show
  the same six digits, the hosts of `~/.ssh/config`, or a link, pasted or
  opened with the app (`miniphant mphant://pair/…`), which waits for Return.
  A machine is known by its hub's certificate, never by its name. The hub on
  this computer takes one button. A machine that wants in here is a card over everything.

Keys and commands are the desk's: `docs/keys.md`. Beside them a terminal
keeps what terminals on Linux have: Ctrl+Shift+C and Ctrl+Shift+V for the
clipboard, Shift+PageUp and Shift+PageDown for the scrollback, Ctrl and a
click on a link. When Ghostty is installed or configured, its keys for
splits work everywhere, its defaults and the user's own, and its colours and
font are the app's.

The configuration file is `~/.config/miniphant/config.toml`; it is read
again whenever it changes.

## Building and trying

```sh
cd linux
cargo build --release            # needs GTK 4.18, libadwaita 1.7, VTE 0.80 (gtk4)
target/release/miniphant
```

Debian and Ubuntu: `libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev`, and
`libgtk-4-media-gstreamer gstreamer1.0-plugins-good` to hear sounds.

Without a Linux desktop, in a container:

```sh
just linux-check                          # format, clippy, tests
linux/test/container.sh cargo build       # or any command, in linux/
linux/test/container.sh test/scene.sh     # screenshots in linux/target/scene
docker volume rm miniphant-linux-target; docker rmi miniphant-linux
```

`test/session.sh` makes a desktop session (session bus, unlocked GNOME
Keyring, accessibility bus, `test/notifications.py` as the notification
server, a silent speaker, Xvfb), `test/hub.sh` a hub with a stand-in for
Claude Code (`test/claude.py`), and `test/scene.sh` goes through the app
with the keyboard, checks what reached the agent and what the app says to a
screen reader (`test/drive.py`), and photographs it: in the light theme, or
`test/scene.sh dark`, or `test/scene.sh tokyo` with the colours of a Ghostty
configuration.
