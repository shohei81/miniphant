# Miniphant for iOS

The phone app, in SwiftUI, after the Android app and the phone layouts of
[docs/visual-design.md](../docs/visual-design.md). Unsigned: it runs on the
simulator, and on a phone with a free personal team.

It has not been built with Xcode yet. What could be checked without Xcode,
and how, is under [Without Xcode](#without-xcode).

## What it does

- **Pairing** by scanning the QR code of a pairing link with the camera
  (AVFoundation), or by pasting the link. The link goes to the Keychain under
  the service `dev.miniphant.ios.pairing-link`, this device only, never
  synced or restored to another phone; the Mac app uses a service of its own.
- **Sessions, Bots and Inbox** tabs, a section per machine when more than one
  is paired, rows with one trailing mark (spinner, attention dot, unseen
  dot, or age).
- **A session**: its conversation where the hub follows one, else its
  terminal as text with a row of keys; the composer, with Model and Effort
  where the harness lets the app set them; the question it waits on, as a
  card. The pane icon pushes the **right pane's screen**: Terminal, Files
  (breadcrumb and list, a file's text) and Diff (all changes or one turn, per
  file, with `+N −N`).
- **A bot**: its conversation with finished steps folded into one line
  (`chatBlocks`, as every app), the two-row composer with its permission
  switch and Stop, its approvals as cards, Try again on a problem and its
  Details (the error the hub kept, keys removed, selectable, with Copy),
  New chat.
- **Inbox**: approvals (Deny / Allow in equal halves) and the questions of
  waiting sessions, from every machine.
- **Check connection** per machine, with the hub's hints and, before them,
  the local-network permission when the machine's address may be on the
  local network and did not answer.
- **Settings**: appearance (Light / Dark / System), machines (name, relay,
  Check connection, Pair again, Remove), the six kinds of notification.
- **Notifications while the app runs**, local, decided by the same
  `NotificationPlanner` as the Mac's: approvals with Allow and Deny,
  waiting sessions with their keys, finished sessions, replies, routines and
  notices; withdrawn when seen on any device.

Not here yet, compared with Android: calls, the bot's browser, connectors,
new sessions and bots, routines, archives, notes, search.

**Push** needs APNs, which needs a paid Apple Developer Program membership
and a signed app. Its design, and the owner's steps, are in
[docs/relay.md](../docs/relay.md), section 4, "On iOS".

## How it is put together

| Path | What |
| --- | --- |
| `project.yml` | The Xcode project, for XcodeGen. |
| `Miniphant/` | The app: `Model/` (connections, Keychain, notifications), `Views/`. |
| `MiniphantTests/` | Unit tests that run in the simulator (Keychain, notification targets, Markdown). |
| `build-rust.sh` | The client core for `aarch64-apple-ios` and `aarch64-apple-ios-sim`, as `Generated/MphantFFI.xcframework`, and its Swift bindings. |
| `typecheck.sh` | The type check without Xcode. |
| `../apple/` | The Swift package of rules shared with the Mac app, and `Sources/HubSession`, the hub connection both apps build. |

**XcodeGen, not a SwiftPM app.** SwiftPM cannot describe an iOS application
(no Info.plist, entitlements, app icon or test host) outside Xcode's own
`.swiftpm` app format, which only Xcode and Swift Playgrounds open and which
`xcodebuild` cannot test on a named simulator. XcodeGen keeps a short
reviewable spec in git, the generated `.xcodeproj` and `Info.plist` out of it,
and gives `xcodebuild test` a scheme. The spec was checked by generating the
project with XcodeGen 2.49.1 on this Mac; the project was not built.

**What is shared with the Mac, and what is not.** The platform-neutral rules
moved from `macos/` to the package `apple/`, which both apps depend on:
`NotificationRules`, `CodeRules`, `SessionRules`, `ImportRules`,
`UsageRules`, `LayoutRules` (for a row's age) and the new `ConnectionRules`
(hub addresses and Check connection's advice).

The hub connection is shared too: `apple/Sources/HubSession` holds
`HubSession` (one paired machine's connection, what its hub reports, and every
command), its conversations (`ChatLog`), the bot's browser and the relay of
hub events to the main actor. It needs the client core's bindings, which each
app generates for itself, so it is not a product of the `apple/` package:
`project.yml` builds it as a framework over this app's `MphantFFI`,
`typecheck.sh` as a module, and the Mac's package as a target of its own (a
link to the same folder). What the apps do differently is the small
`HubSessionDelegate` each passes in, here `Miniphant/Model/PhoneSession.swift`:
where a moved pairing link is kept, and how a refusal names the device. The
phone does not use the calls, connectors, archives or the browser yet.

## Without Xcode

With the Command Line Tools alone:

```sh
just apple-test      # the shared rules: swift test in apple/
just ios-typecheck   # the iOS sources and tests, type-checked against Mac Catalyst
```

`typecheck.sh` uses the Catalyst frameworks inside the macOS SDK
(`System/iOSSupport`): UIKit, SwiftUI and AVFoundation with their iOS API. It
links and runs nothing. An API that differs between iOS and Catalyst could
slip either way, so it is a type check, not an iOS build.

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

The simulator has no camera: copy a link from `mphd pair <name>`, put it on
the simulator's pasteboard with `pbpaste | xcrun simctl pbcopy booted`, and
use Paste on the pairing screen.

### On a phone, with a free personal team

1. Xcode › Settings › Accounts: add your Apple ID. It shows a "Personal
   Team"; its id is the `DEVELOPMENT_TEAM` below (also in Keychain Access,
   in the "Apple Development" certificate's organizational unit, once Xcode
   made one).
2. On the iPhone: connect it, trust the Mac, and turn on Settings › Privacy &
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
4. On the iPhone: Settings › General › VPN & Device Management › trust the
   developer. A free team's profile lasts 7 days; build and install again
   after that.

The first connection to a machine on the local network makes iOS ask for
Local Network access. If it was refused, Check connection says so first.
