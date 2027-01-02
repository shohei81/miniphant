# Miniphant for iOS

The app for iPhone and iPad, in SwiftUI, with the features and the structure of the
Android app and the look of [docs/visual-design.md](../docs/visual-design.md). Every
release has it as `Miniphant-<version>.ipa`, without a signature:
[docs/install.md](../docs/install.md#on-an-iphone-or-ipad) says how it gets onto a
device with a free Apple account. This page is for those who build it.

**The app has never been run on a device.** There is no Xcode on the Mac it was
written on. What was done:

- `just ios-typecheck` type-checks the sources and the tests against Mac
  Catalyst, and `just ios-check` runs the unit tests there, except those of
  the Keychain.
- On one of GitHub's Macs, Xcode built it, and all unit tests passed in the
  simulator, those of the Keychain, too.
- There it was used in the simulators of four devices (iPhone SE, 17 and 17
  Pro Max, iPad) against real hubs, with stand-ins for the agents: joining by
  a link and by a computer's code, sessions from their start to going on with
  them later, questions on the card and from a notification, commands too
  long for a card, files and changes, the terminal with the keyboard on
  screen and an attached one's keys, installing on a machine over SSH, a hub
  that stops and comes back, removing a device; in Japanese, dark, turned,
  and with the largest text.
- A conversation of 500 messages was scrolled from its end to its beginning
  and back on two sizes of phone, also with the largest text.
- Its pages were drawn at the size of an iPhone as a Mac Catalyst process,
  over made-up machines, and compared with the pictures of
  [design/app](../design/app), light and dark, and once more in Japanese.

Never tried: typing Japanese into the terminal, VoiceOver itself (only the
names it would read), the camera and the photo library, Face ID, and a change
of network. See [Without Xcode](#without-xcode).

## What it does

It has the pages, the order and the words of the Android app. One icon family
(`design/icons`, Lucide with our own additions) and the agents' own marks.

- **Sessions**, first *Needs you*: what waits, as a card that can be answered
  there, the next ones folded under it. Then every machine's sessions, with a
  search field, the filters All, Waiting, Working and Finished, and one mark
  each (spinner, unseen dot, or age). A swipe or a long press opens the
  terminal or the changes, renames or closes.
- **Earlier conversations**, at the end of that list: what the agents of all
  machines kept, also of sessions that have ended, found by title, folder and
  agent and, from three letters on, by what was said in them. A tap goes on
  with one, or to the session that has it open.
- **Machines**: each with its state and a switch that leaves it out. Under them
  *Usage*: what is left of each account's limits, once however many machines and
  agents use it, and what was paid by key. Its page checks the connection, says how the machine is
  reached (on the same network, over Tailscale, over SSH), opens a shell, begins a
  session in a folder used last, renames and removes. *Diagnostics* there is one
  text of what the phone and the machine know of what may be wrong, to copy into
  a report.
- **Adding a machine**: one scan, without a name or an address to type.
  - *The code* a computer shows (*Add a phone*, or `mphd pair`), read with the
    app, whose camera starts with *Scan* and only then asks whether it may;
    or with the camera app, since `mphant://pair/…` opens Miniphant. A link
    that comes from outside the app is taken only after the user agreed: any
    web page can open one. A copied link can be pasted. *Connected* then
    lists the machine, and the others as the computer's user gives them to the
    phone: only what was sealed with the key in the scanned code is taken, for
    ten minutes, so that no hub can add a machine by itself. A machine that is
    here already is known by its hub's certificate, never by its name.
  - *Your devices*: scanned from the app on a computer whose user then says
    *It is mine*, the phone is one of the user's devices: every machine that one
    of them has comes by itself, now and later, and one that is removed for all
    goes. A phone that has machines or devices of its own asks first, naming
    everybody; a machine added here is given to the others only when the user
    says so. An app that ended in the middle asks the second again, and has
    answered the first with no.
  - *SSH*, without a code: host, port, user, and a key or a password. The machine's own key
    is shown before the first connection and has to be trusted; one that
    changed stops everything. With a password, the phone can put its own key
    there and forget the password. On a machine without Miniphant, *Install*
    runs the line that installs it in a terminal, and the phone connects once
    that has run; there is a plain terminal over SSH, too. Such a shell goes on
    when its page is left.
- **Your devices**, in Settings: who they are, who added each and when it was
  last seen. Removing one takes it off every machine, with those it let in, but
  for the ones the user keeps, and with a computer's own machine. *Leave* takes
  this phone out. What came or went without the user is a card on top of
  Sessions and Machines until it was read.
- **Another machine that asks**: when a computer on the same network wants to
  connect to one of the machines, a card with six digits comes over whatever
  is on screen, to be compared with the other screen, and is allowed, allowed
  both ways or refused. Behind another app, a notification leads to it.
- **New session**: the folder (one used last, a search over those the machine
  knows, a path, or browsing), then the agent or a shell, its model, its effort
  where the model has some, and the machine where there are several. All of it
  is filled in with what ran in that folder last, else with what was started
  last; each agent keeps its own model and effort. In a repository the session
  can have a working tree of its own; when it is closed, that is kept or
  removed. An agent that has to be signed in or installed first says so in the
  menu; choosing it opens a terminal with the vendor's own command for that, and
  leads back when it is done.
- **A session** is its conversation: Markdown with tables, code, mathematics,
  SVG and pictures; what the agent did as a timeline, one line when the turn
  is over, each step with its input and output on a sheet; a search. A
  picture on the web is only loaded when asked for, so that a message cannot
  tell anyone that it was read, and only up to 32 MB. Its menu has the
  terminal, *Execution*, files, changes, a new shell in the folder, Rename,
  Stop and Close. One that has ended has *Go on*, which goes on with its
  conversation under the same number.
- **Subagents**: how many are at work stands with the session in the list and at
  the foot of its conversation, which leads to them as a tree, those at work
  first, also from its menu. Each one's conversation is there to read; a step
  that started some leads to them as well.
- **Execution**: every step of the conversation by turn, the newest first and
  what runs now on top, narrowed to commands, edits, reads and other kinds.
- **The composer**: a field, the agent's model and mode as a chip that opens
  the agent's settings and commands, and a plus for the camera, photos, files,
  commands and quick prompts. Files are put on the machine first; their paths
  go in front of the text. Photos become JPEGs of at most 2048 pixels. A text
  that begins with `/` brings up the agent's commands. How full the agent's
  context is stands beside the chip; from 80 % on a line offers the agent's own
  command that makes it shorter, and a tap writes that into the field.
- **Without a connection** a message can be sent all the same: it stands at the
  end of the conversation, *Sends once connected*, and goes out by itself, or
  back into the field when that is asked for. One that waited for an hour or was
  refused comes back into the field too, and the reason stands over it. When its
  session has ended meanwhile, a card on Sessions offers it to another one.
- **Attachments** are tiles, in the composer and with the message that was
  sent: pictures small, other files with name and size. A tap opens a picture
  on the whole screen, to zoom and to share, a text on a sheet, and any other
  file as iOS shows it. Pictures sent from elsewhere are fetched from the
  machine, one at a time and up to 20 MB; larger ones only after a tap.
- **While the agent works**, its answer is a message that grows, with what it
  says it does under it. The list stays at its end if it was there, and stays
  put if the user had scrolled away.
- **On an iPad**, and in any window large enough, the list stands at the left and what
  is open at the right; a shell, the agent's screen, changes, files, execution and
  subagents stand beside their conversation where there is room for both
  ([Wide screens](../docs/visual-design.md#wide-screens)). The list can be put away. The
  app opens with the session that was open last. With a keyboard it has the keys of
  the Mac app ([docs/keys.md](../docs/keys.md#the-standard-keyboard)), which the menu bar
  and holding `⌘` list; an iPhone with a keyboard has them as well. Pictures and files
  dragged from another app go into the message.
- **When the agent asks**, one card everywhere, in the conversation, in *Needs
  you* and as the buttons of a notification: an approval with its command and
  its answers as buttons, a question with its answers to choose from, or in
  own words. The hub looks at the screen once more before it presses
  anything. The card shows all of a command, however long: it scrolls, and the
  answers stay under it. A notification without room for all of it, or for its
  answers, offers to show it all. A dialog the card cannot show comes as a sheet with its live
  terminal and a row of keys.
- **The terminal**, full screen: live, drawn with CoreText from the client
  core's `LiveScreen`, with its scrollback; a row of keys the user chooses
  and orders in Settings; attached keyboards with their modifiers; Japanese
  composed at the cursor; a pinch for the text size; a long press for Copy
  and Paste. In Vim's Normal mode the keyboard is one of Latin letters.
- **Files** to browse, search and read, a large one after a tap, and to open in
  another app where they are no text; **Changes** of the working tree or of one
  turn.
- **Pages**: an address on the machine's loopback, such as `http://localhost:5173`, or an
  HTML file opens in the app from a message, a step, a file or a terminal, and from *Pages*
  in the session's menu, which also takes a port, an address or a path. What is served for
  the session is a chip over the composer. *Tell the agent* puts a picture of what is seen,
  the address and what is selected into the message. A page tries again by itself while
  nothing answers, and one from a file loads again when the agent changed it. It gets
  no permission and opens no other app; a tap on a link to the web leads to the browser.
- **Settings**: Appearance (automatic, light or dark, in Miniphant's own
  colours on White, Paper, Graphite, Midnight or Black, or in those of a theme
  such as Tokyo Night, terminals included; the text's size), Agents,
  Quick prompts, Conversation, Terminal and its keys, Notifications,
  Security, SSH keys, About with licences and a connection log.
- **Notifications while the app runs**, local, decided by the same
  `NotificationPlanner` as the Mac's, withdrawn when seen on any device. An
  answer from one needs the phone unlocked; with the app lock on there are
  none to give there. Settings can leave what is asked out of them.

Behind another app the connections stay for as long as iOS lets this one run,
about half a minute; then they are closed, and made again when the app is
back. A page that is open gets its port back with them.

**What is asked again and again.** Sessions, conversations and terminals come
from the hub by themselves. Only this has to be asked for:

| What | On show in | Asked |
| --- | --- | --- |
| What a waiting session asks | its card in *Needs you*, open or folded, and its conversation | every 2 seconds, once for all who show it |
| What is left of the agents' limits, and what was paid by key | Machines | every minute |
| What the subagents of a session do | their list, their conversations and the step that started them | every 2 seconds while one is at work, else once and when their number changes |
| What may be wrong with a machine | its *Diagnostics* | 5 seconds after each answer |
| What the session's programs serve | its conversation | when it comes on show and when the agent ends its turn |
| What a session can be started with | New session | every second until the machine has heard from all its agents |

Each is asked for only while it is on show, and at once when it comes back: not
under another page, behind another app, with the app locked, or while iOS has
something of its own in front. What a sheet or a picture covers counts as on
show. For a notification a question is read once, when the session begins to
wait.

**What is secret** is in the Keychain, this device only, neither synced nor
restored to another phone: the login on each machine
(`dev.miniphant.ios.pairing-link`), the key machines know this phone by
(`….device-key`; lost, every machine has to be connected again), what makes it
one of the user's devices (`….circle`), SSH keys (`….ssh-key`) and the passwords
that were to be kept (`….ssh-password`). Settings › Security locks the app: it then opens with
Face ID, Touch ID or the passcode, and its content is covered whenever it is
not in front; nothing under the cover takes the keyboard.

What is written to a session and what waits for the connection is kept among
the app's settings, and is in the field again when iOS ended the app meanwhile.

Files that went with messages are kept in the app's cache folder, 200 MB of
them at most, readable only while the phone is unlocked, and gone with the
machine when that is removed.

**There is no push**: only a server that holds this project's key at Apple
could send one, and the project runs none
([docs/design.md](../docs/design.md), Notifications).

## How it is put together

`AppModel.path` is the one list of what is open. `Columns` makes out from it and the
size of the window what stands side by side, and `RootView` shows that: a
`NavigationStack` for the list, one for what is open and one for what stands beside a
session, or a single one where there is room for one column only. The middle one is the
same in every case, so that its pages keep what the user did on them. What stands beside
is made anew when it changes its column, and keeps its state in `OpenSession`.

`OpenPage` is the one page that is open: its web view, and the way to its machine. The model
has it, so that it goes from column to column and stays while the user writes about it. What
a page may do is in there and in `../apple/Sources/PageRules`, which the Mac app has, too.
App Transport Security leaves the device's own loopback alone (tried on iOS 17.5, 18.6 and
26.5), so `Info.plist` needs no exception for pages.

| Path | What |
| --- | --- |
| `project.yml` | The Xcode project, for XcodeGen. |
| `Miniphant/` | The app: `Model/` (connections, questions, SSH keys, drafts, Markdown, notifications), `Views/` (`Pieces.swift` and `Theme.swift` are what all pages are made of). |
| `Miniphant/Assets.xcassets/Icons` | Made by `design/icons/build.py`; never edited here. |
| `Miniphant/*.xcstrings` | Its strings in English and Japanese, and those of `Info.plist`. |
| `MiniphantTests/` | Unit tests of what needs no screen. |
| `build-rust.sh` | The client core with its `mobile` feature for `aarch64-apple-ios` and `aarch64-apple-ios-sim`, as `Generated/MphantFFI.xcframework`, and its Swift bindings. |
| `typecheck.sh` | The type check without Xcode, and with `--test` the unit tests. |
| `without-capture/` | What stands in for `Miniphant/Views/Capture.swift` (the camera and the photo library) where the tests run on a Mac. |
| `../apple/` | The rules shared with the Mac app, and `Sources/HubSession`, the hub connection both apps build. |

**XcodeGen, not a SwiftPM app.** SwiftPM cannot describe an iOS application
(no Info.plist, entitlements, app icon or test host) outside Xcode's own
`.swiftpm` app format, which only Xcode and Swift Playgrounds open and which
`xcodebuild` cannot test on a named simulator. XcodeGen keeps a short
reviewable spec in git, the generated `.xcodeproj` and `Info.plist` out of it,
and gives `xcodebuild test` a scheme.

**HubSession** (one paired machine's connection, what its hub reports, and
every command) needs the client core's bindings, which each app generates for
itself, so it is not a product of the `apple/` package: `project.yml` builds
it as a framework over this app's `MphantFFI`, `typecheck.sh` as a module.
What the apps do differently is the small `HubSessionDelegate` each passes
in, here `Miniphant/Model/PhoneSession.swift`.

**Strings** are written in English where they are used and looked up in
`Localizable.xcstrings`. A new one needs its Japanese there: `typecheck.sh`
fails for one that has none, and for one no longer used. Words shared with
the Android app are the same in both (`android/app/src/main/res/values*`).

## Without Xcode

With the Command Line Tools alone:

```sh
just apple-test      # the shared rules: swift test in apple/
just ios-typecheck   # the iOS sources, tests and strings
just ios-check       # the same, and runs the unit tests
```

`typecheck.sh` uses the Catalyst frameworks inside the macOS SDK
(`System/iOSSupport`): UIKit, SwiftUI and AVFoundation with their iOS API. An API that differs
between iOS and Catalyst could slip either way, so it is a type check, not an
iOS build.

With `--test` the tests run as a Catalyst app of their own that the system
starts, so that nothing the terminal is allowed to do passes on to it, and
without a line of code that reaches the camera or the photo library:
`Views/Capture.swift` has all of it, is type-checked, and is left out there.

`rustup target add aarch64-apple-ios aarch64-apple-ios-sim` works without
Xcode; `cargo build` for those targets does not: `aws-lc-sys` (rustls's
crypto) compiles C, and cc-rs asks `xcrun` for the `iphonesimulator` SDK,
which the Command Line Tools do not have. A static library needs no linking,
so the SDK is the only thing missing.

## After installing Xcode

Once, after installing Xcode from the App Store:

```sh
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
sudo xcodebuild -license accept
xcodebuild -runFirstLaunch
xcodebuild -downloadPlatform iOS        # the simulator runtime, if Xcode did not
brew install xcodegen
```

Build and test on a simulator, in one command:

```sh
just ios                                # on "iPhone 17"
just ios "iPhone 16 Pro"                # or another; xcrun simctl list devices available
```

which runs, from the repository:

```sh
ios/build-rust.sh
(cd ios && xcodegen generate)
xcodebuild test -project ios/Miniphant.xcodeproj -scheme Miniphant \
    -destination 'platform=iOS Simulator,name=iPhone 17'
```

Run it in the simulator:

```sh
xcodebuild build -project ios/Miniphant.xcodeproj -scheme Miniphant \
    -destination 'platform=iOS Simulator,name=iPhone 17' -derivedDataPath ios/build
xcrun simctl boot "iPhone 17"; open -a Simulator
xcrun simctl install booted ios/build/Build/Products/Debug-iphonesimulator/Miniphant.app
xcrun simctl launch booted dev.miniphant.ios
```

The simulator has no camera: copy the link `mphd pair` prints, put it on
the simulator's pasteboard with `pbpaste | xcrun simctl pbcopy booted`, and
use *Paste a link* under *Add a machine*.

What to look at first, since none of it was ever tried: typing Japanese into
the terminal, reading with VoiceOver, scanning a code, and another network
meanwhile.

### On a device, with a free personal team

1. Xcode › Settings › Accounts: add your Apple ID. It shows a "Personal
   Team"; its id is the `DEVELOPMENT_TEAM` below (also in Keychain Access,
   in the "Apple Development" certificate's organizational unit, once Xcode
   made one).
2. On the iPhone or iPad: connect it, trust the Mac, and turn on Settings › Privacy &
   Security › Developer Mode (it restarts).
3. Build and install, with a bundle id of your own (a free team cannot use
   one another team registered):

   ```sh
   xcodebuild build -project ios/Miniphant.xcodeproj -scheme Miniphant \
       -destination 'generic/platform=iOS' -derivedDataPath ios/build \
       -allowProvisioningUpdates DEVELOPMENT_TEAM=<team id> \
       MPH_BUNDLE_ID=dev.miniphant.ios.<you>
   xcrun devicectl list devices
   xcrun devicectl device install app --device <device id> \
       ios/build/Build/Products/Debug-iphoneos/Miniphant.app
   ```

   Or open `ios/Miniphant.xcodeproj`, choose the team under the Miniphant
   target's Signing & Capabilities, and Run.
4. On the device: Settings › General › VPN & Device Management › trust the
   developer. A free team's profile lasts 7 days; build and install again
   after that.

The first connection to a machine on the local network makes iOS ask for
Local Network access. It fails before the user can answer; the app tries it again
once access is allowed, and says so where a machine is added and on its page
while it is not.
