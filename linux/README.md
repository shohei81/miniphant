# Miniphant for Linux

The desktop app for Linux: the same screens and behaviour as the Mac app,
in the same black-and-white design, on GTK. This file is the design; what
was built and tried is at the end.

## Decisions

| Area | Decision | Why, and what else was weighed |
| --- | --- | --- |
| Toolkit | GTK 4 with libadwaita, through gtk4-rs (`gtk4` 0.11, `libadwaita` 0.9, built against GTK 4.18 and libadwaita 1.7 as in Debian 13). | The app is Rust like the hub, so it uses `crates/mphant-client` directly: no UniFFI layer, the same `Client` and `Observer` the FFI wraps. GTK is the toolkit of GNOME and works on every other desktop; libadwaita brings the adaptive dialogs, the colour scheme switch and a CSS variable for every colour it draws, which this app sets to its own two inks. Qt has no maintained Rust binding of the same depth; a web view would leave the terminal without a native widget. |
| Look | One stylesheet (`src/style.css`) over every piece, and two short ones for the colours of each theme (`light.css`, `dark.css`). The pieces are the Mac app's: rows, tabs on a fill pill, pill buttons (one primary per view), cards, wells, the composer pill, the attention dot, the spinner. | Black on white or white on black; orange only as the attention dot, red only for what failed or what ends something. libadwaita's accent, selection, focus and card colours are set to the ink and its fills, so no blue appears anywhere. The font is the desktop's (`gtk-font-name`); the sizes and line heights are the Mac app's. |
| Terminal | VTE 2.91 for GTK 4 (`vte4` 0.10, VTE 0.80), running `herdr agent attach <pane>` for a session on this machine, with herdr's socket from the hub. Its own search covers the scrollback. | libghostty is what the Mac app embeds, but on Linux it is not a widget today: `libghostty-vt` 1.0 (November 2026) is the terminal engine without a renderer, and Ghostty's GTK surface is part of the Ghostty application, not a library. A widget on top of `libghostty-vt` would mean writing the rendering, input, selection and accessibility that VTE has. Revisit when a GTK widget built on it exists. |
| Sessions elsewhere | The hub's view, as on the Mac: the terminal's text read once a second, a composer and the answer keys. | The same as the Mac app does for a machine that is not this one. |
| Notifications | `GNotification` through `GApplication`: GIO sends it through the notification portal in a Flatpak, and to the desktop's notification server otherwise. An approval's notification carries Allow and Deny. | One API for both; no libnotify. A notification that names something on screen in the focused window is not sent. |
| Keyring | Pairing links (credentials) go to the Secret Service through `oo7`, which uses the secret portal inside a Flatpak and GNOME Keyring or KWallet over D-Bus outside one. The list of machines and the settings are a JSON file in `$XDG_CONFIG_HOME/miniphant`. | The Mac app keeps links in the Keychain for the same reason. `oo7` is pure Rust, which keeps libsecret out of the build. |
| Calls | PulseAudio's simple API (`libpulse-simple`): one stream records and one plays raw audio at 24 kHz, mono, 16-bit little-endian, the hub's format, so neither side resamples; the sound server does it. PipeWire serves that API through `pipewire-pulse`, which every current desktop runs. | A sound server converts rates and devices itself. ALSA directly would need resampling here; the PipeWire API would tie the app to PipeWire. |
| Packaging | A Flatpak (`dev.miniphant.Miniphant.yml`, GNOME 51 runtime, VTE built in the manifest), without the hub: the hub runs the agents of its machine as a service of its own and is installed by `packaging/install.sh`. Inside the sandbox herdr and `mphd` run on the host through `flatpak-spawn --host` (`src/host.rs`), so the terminal of a local session is the host's and the app pairs with the host's hub. | Flatpak is how GTK apps reach every distribution, with the portals for notifications and secrets. An AppImage would have to carry GTK, libadwaita and VTE and still depend on the host's GLib. |

## Layout and behaviour

As the Mac app (`macos/`, `design/app/mac.html`):

- **Sidebar**: the `+` menu (New bot, Add machine), the tabs Sessions, Bots
  and Inbox (with the dot when something waits), the chosen tab's list
  grouped by machine when there are several, and Settings at the bottom.
  A row has a name, a second line and one mark: the spinner while working,
  the dot while waiting for you, a dot in ink for a finished session not
  yet seen.
- **Session**: the real terminal for a session on this machine; the hub's
  view, a composer and the answer keys for any other. Ctrl+F searches.
  When the hub reads the session's conversation (`Session.chat`, protocol
  2), Chat and Terminal switch between that view and the conversation,
  drawn as a bot's chat is (Terminal first, as on the Mac). While the agent
  waits for an answer, the end of its terminal and the answer keys stand
  over the composer (#28).
- **New bot** (#35): what do you want help with (the hub's roles, then
  Something else in a few words, and Blank last for the form), the role's
  connectors with Add, what it will do by itself with a switch each, and
  Start: the hub makes the bot, chooses what answers and has it do its
  first thing, and its chat opens on it. Only where nothing on the machine
  can answer does it list the engines and what each needs.
- **Bot**: the header with the title and what it does next by itself,
  Call, the bot's page and the menu (New conversation, Export, Remove);
  neither the row nor the header names an engine. The page says what it
  knows about you, what it does by itself, what it may touch (a switch per
  connector, Add for one the machine lacks), its instructions, and under
  More what answers, its folder, Export and Remove. The conversation in one
  column: your message in a fill bubble, the bot's Markdown, tool steps as
  quiet lines, "Now answered by …" as a centred quiet line (#12), a problem
  with Try again, Add key, Change engine and Details (#8), approvals as
  cards with Deny and Allow, and the composer, whose round button sends or
  stops. Ctrl+F searches the conversation (#13).
- **Connectors** (#17): Settings › Connectors per machine, those in use
  first with what each still needs, then the rest of the catalogue. A
  connector's sheet adds it, stores its keys in the machine's vault, signs
  in (the browser opens here; for a machine elsewhere the app takes the
  browser's way back on the same port and hands it to the hub, or the
  address is pasted), checks it and removes it, optionally forgetting its
  keys and sign-in. The bot form chooses what a bot may use. A read-only
  device sees the list only.
- **Export, import, memory** (#21): a bot's page has What it remembers (its
  `MEMORY.md`, read and saved whole) and Export (a save dialog, then the
  archive in pieces with a progress bar); `+` has Import bot (an open
  dialog, the machine, an optional new name, Replace, and the hub's trust
  question with Trust and import); Settings › General › About you edits
  each hub's `USER.md`.
- **Seen elsewhere** (#33): a chat on screen at its end with the window
  in front tells the hub (`Seen`), an opened notice or one shown in its
  bot's chat too (`SeenNotice`); what other devices saw withdraws the
  reply and notice notifications here.
- **A bot's browser** (#44): while it is open (`Bot.browser`), the bot's
  header has Watch, which puts the browser's pictures above the
  conversation, each confirmed once painted; leaving the chat stops them.
  Take over (control devices) gives the picture the pointer, the wheel and
  the keyboard (text through the input method, Ctrl+V types the
  clipboard) in the picture's pixels, and an address field; Hand back, or
  leaving, gives it back. The bot's page has Sign in to a site for this
  bot (a take-over that opens the browser) and Forget this browser.
  Browser approvals show the page, the element and the form's values, with
  Watch. A hub too old for it refuses, and the view says so.
- **Inbox**: approvals and sessions waiting for an answer, as cards.
- **Settings**: General (theme: follow the system, light or dark;
  machines), Voice (the speech-to-speech model of a machine), Devices (what
  this computer is paired with, and pairing a phone with a hub on this
  computer).
- **Pairing**: a `mphant://` link pasted into the Add machine dialog, or
  opened with the app (`miniphant mphant://…`).

## Building and trying

```sh
cd linux
cargo build --release            # needs GTK 4.18, libadwaita 1.7, VTE 0.80 (gtk4), libpulse
target/release/miniphant
```

Debian and Ubuntu: `libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev
libpulse-dev`.

## Tried, and not yet

Built and run in Debian 13 containers on arm64 (`test/Dockerfile`), under
Xvfb at twice the window's size: `test/session.sh` makes the desktop
session (session bus, unlocked GNOME Keyring, accessibility bus, the
portals, `test/notifications.py` as the notification server, PulseAudio
with null sinks for a speaker and a microphone), `test/drive.py` presses
controls through AT-SPI, and `test/scene.sh` fills a hub started by
`packaging/linux/test/try.sh` with sessions, bots, an approval, problems,
a change of engine and a scripted voice model. Tried that way:

- pairing with the hub on this computer from the first screen, and with a
  hub elsewhere through Add machine, submitted with Return or the Add
  button;
- a session's conversation under Chat (#28), against a stand-in herdr
  serving a recorded omp transcript: the history, a blocked step with the
  terminal's question and the keys, the answer by a key, a prompt from the
  composer, the spinner while the session works and the reply as it is
  written;
- Memory and About you read and saved, a bot exported to a file, and an
  archive whose engine is an outside address imported after the trust
  question (#21);
- the real terminal of a local session (VTE attached through
  `herdr agent attach`; it takes the keyboard when it comes on screen,
  and typing reaches the agent), and the hub's view of a remote session;
- a bot's chat with Markdown, tool steps and an approval card, the inbox,
  the settings pages, the dialogs, light and dark;
- the `+` and `…` menus, whose items are pressed by their names through
  AT-SPI, as a screen reader would;
- notifications: an approval with Deny and Allow (Allow on the
  notification sends the mail), a bot's reply, a session waiting for an
  answer;
- search in a conversation, a terminal and a remote session's text;
- a call: Listening while the microphone is heard, Speaking while the
  voice model's audio plays, Working while the bot's engine does what the
  call handed over, and End;
- the Flatpak (see `docs/packaging.md`).

Not done yet: a call with a real microphone and a real voice model, and
the x86_64 Flatpak on an x86_64 computer (it has only run under
emulation, see `docs/packaging.md`).
