# Packaging and releases

How Miniphant gets onto a machine without a developer's tools, what a
release contains, and what an owner has to supply to sign it.

## What a release contains

A tag `v1.2.3` runs `.github/workflows/release.yml`, which leaves a draft
release with:

| File | What it is |
| --- | --- |
| `Miniphant-1.2.3.dmg` | The Mac app (Apple silicon), carrying the hub and `mph`. |
| `Miniphant-1.2.3.apk` | The Android app; `-debug-signed` in the name when no release key was given. |
| `Miniphant-1.2.3-linux-x86_64.flatpak`, `…-linux-arm64.flatpak` | The Linux app, a Flatpak bundle on the GNOME runtime. |
| `miniphant-hub-1.2.3-macos-arm64.tar.gz` | `mphd` and `mph` for a Mac without the app. |
| `miniphant-hub-1.2.3-linux-x86_64.tar.gz`, `…-linux-arm64.tar.gz` | The same for Linux. |
| `install.sh` | The installer (below), as it was at the tag. |
| `miniphant.rb` | The Homebrew formula, with the tag's source address and checksum filled in. |
| `miniphant-app.rb` | The Homebrew cask for the Mac app, with the version and the disk image's checksum filled in. |
| `SHA256SUMS` | Checksums of all of the above. |

The owner reads the draft and publishes it. `.github/workflows/ci.yml` runs
`cargo clippy` and `cargo test` on every push, on macOS and Linux.

The workflows have been checked with `actionlint` but not yet run on GitHub:
when 0.1.0 was tagged, GitHub Actions would not start jobs for the account.
0.1.0 was built by hand on an Apple silicon Mac instead, with the steps
under [Building a release by hand](#building-a-release-by-hand), and
published as a pre-release.

## The installer

`packaging/install.sh` is what [install.md](install.md) has users pipe into
`sh`. It is served by GitHub Pages at
`https://shohei81.github.io/miniphant/install.sh`: `site/build.sh` copies
it beside the landing page. Pages rather than the raw file on `main`,
because the page is published when a release is, so the script users get
always matches the files of the releases it installs; a change on `main`
reaches them with the next release. The short address on the project's own
domain also reads better in a command. Each release attaches the same
script as `install.sh`, for pinning a version.

It is POSIX `sh` and passes `shellcheck`. It picks the release
(`releases/latest`, which leaves out pre-releases, then the API's newest
release, pre-releases included, while there is no release), checks each
file against `SHA256SUMS`, and installs into the home directory: the
programs in `~/.local/bin`, the Mac app from the disk image into
`/Applications` or `~/Applications`, the Flatpak with `flatpak install
--user`. A copy fetched with `curl` carries no quarantine attribute, so the
Mac app opens without Gatekeeper's question. The hub's service is a launch
agent `dev.miniphant.hub` on a Mac, skipped when the app's own
`dev.miniphant.app.hub` is installed, and a systemd user unit on Linux.
The launch agent names `HOME` and `PATH` itself, so a run with a temporary
`HOME` (and `--app-dir`, `--listen` on another port, `--vault file`) tries
everything without touching the user's hub, app or Keychain.

## The Mac app

`macos/build-app.sh` builds the app and puts release builds of `mphd` and
`mph` in `Contents/Helpers`. Every piece of code in the bundle is signed
with the hardened runtime, inside out, so what runs on a developer's Mac is
what a notarized build runs. The app's only entitlement is the microphone
(`com.apple.security.device.audio-input`), for voice calls; libghostty,
the Rust client core and the hub need no exception from the hardened
runtime (no JIT, no unsigned libraries, no library validation exemption).

`packaging/macos/release.sh` builds the app into a disk image that opens
as a fixed window with the app, an arrow and Applications to drag it to.
That layout is a `.DS_Store` and a background picture in
`packaging/macos/dmg`, made once with
[dmgbuild](https://github.com/dmgbuild/dmgbuild) from `layout.py` there
(which says how to make them again), so a release does not need dmgbuild.
Given

- `MPH_SIGN_IDENTITY`, a "Developer ID Application" identity, it signs
  everything with it and a secure timestamp, and signs the image;
- `MPH_NOTARY_PROFILE` as well, a profile stored with
  `xcrun notarytool store-credentials`, it notarizes the app and the image
  and staples both, so they open without a network connection.

Without them it builds an ad-hoc signed image. That has been tried; the
signed and notarized path has not, for want of an identity.

### What an ad-hoc signed app means for a user

- **Gatekeeper.** macOS does not know who made the app and will not open it
  with a double click. The first time, the user opens it from System
  Settings › Privacy & Security › Open Anyway (or Control-clicks it and
  chooses Open), and confirms.
- **The Keychain asks after every update.** The app keeps its pairing links
  in the login keychain, and the hub keeps app secrets there. The Keychain
  lets the program that stored an item read it without asking, and an
  ad-hoc signature changes with every build. After an update, macOS
  therefore asks for the login password once per item ("Miniphant wants to
  use your confidential information…"); Always Allow answers it until the
  next update.
- A Developer ID signature removes both: Gatekeeper opens a notarized app,
  and the Keychain recognises every signed version as the same program.

### The hub the app runs

With no machine paired, the app offers to run a hub on this Mac. It copies
`mphd` and `mph` to `~/Library/Application Support/<bundle id>/bin` and
installs a launch agent `<bundle id>.hub` in `~/Library/LaunchAgents`
(`dev.miniphant.app.hub` for the released app) that starts at login and
restarts the hub if it fails. Then it pairs itself with the hub through the
bundled `mphd pair` and puts the link straight into the Keychain.

- **Why not `SMAppService`.** It works for an ad-hoc signed app: tried on
  macOS 27 with a test bundle, its agent registered without a prompt, kept
  running after the bundle was moved and after it was rebuilt in place.
  But the agent runs the program inside the bundle wherever that is: from
  the disk image when the app is opened there, from a translocated copy, and
  not at all once the image is ejected or the app deleted. The copy under
  Application Support does not depend on where the app runs from, and the
  app decides when it is replaced.
- **Updates.** Each time it starts, the app compares the bundled programs
  with the copies. If they differ it puts the new ones in place and starts
  the hub again.
- **A hub the user runs.** If no agent is installed but the hub's
  directory says a hub listens and something answers there, the app pairs
  with that hub and leaves it alone: it does not start a second one.
- **Uninstall** (Settings › General) stops the hub and removes the agent,
  the copies, the hub's log and the command line links. `~/.mphant`, with
  the bots and their conversations, stays.
- **The command line**, on request, is two symbolic links in
  `/usr/local/bin` when that is writable, otherwise in `~/.local/bin`. A file
  that is already there is never replaced.

The address the hub listens on is a choice in Settings › General: this Mac
only (`127.0.0.1:4747`), or this Mac's Tailscale address when Tailscale is
on. Pair a phone (Settings › Devices) explains which one a phone can reach.

### Updates

The app asks GitHub for the project's releases once a day (and when asked
in Settings › General) and, when one is newer, offers to open its page. It
downloads and installs nothing itself. Someone running a pre-release is
offered newer pre-releases as well as releases; someone running a release
only releases. The app runs a pre-release when its version has a suffix
(`0.2.0-beta.1`) or when its own release on GitHub is marked as one, as
0.1.0 is. A version with a suffix comes before the same version without
one.

What remains, for when releases are signed: installing updates in the app
with [Sparkle](https://sparkle-project.org). Sparkle checks each download
against an EdDSA key whose public half is in the app, and replaces the app
in place; it needs an appcast feed published with each release and is
only worth adding once the app has a Developer ID signature, since an
ad-hoc signed update would bring the Keychain questions above every time.

## The hub alone

On another Mac, `packaging/homebrew/miniphant.rb` builds `mphd` and `mph`
from the tagged source, and `brew services` runs the hub:

```sh
brew trust --tap shohei81/tap   # Homebrew loads other taps only once trusted
brew install shohei81/tap/miniphant
brew services start miniphant
```

The same tap has the Mac app as a cask, `brew install --cask
shohei81/tap/miniphant-app`. It is named apart from the formula so that
`brew install shohei81/tap/miniphant` is not ambiguous. Homebrew
quarantines what it downloads, so the app needs the first-launch steps of
an ad-hoc signed app.

Homebrew installs from taps only, so each release's `miniphant.rb` and
`miniphant-app.rb` (filled in) are copied into the owner's tap,
`shohei81/homebrew-tap`, as `Formula/miniphant.rb` and
`Casks/miniphant-app.rb`, in a commit named `miniphant <version>`. 0.1.0's passed
`brew audit --strict --online`, built with `brew install --build-from-source`
(Homebrew 7.0) and passed `brew test`, and its `mphd` and `mph` ran; the
service was not started.

On Linux, `install.sh` runs the hub as a systemd user service
(`~/.config/systemd/user/mphd.service`). `--listen` sets the address,
`--vault secret-service` keeps app secrets in the desktop's keyring instead
of a file.

`packaging/linux/test/try.sh <dir>` tries this in a Debian 13 container
with systemd as init, from a directory with an archive and `SHA256SUMS`
served the way GitHub serves a release: `install.sh` installs the programs,
writes and starts the unit, the hub keeps a provider's key in GNOME
Keyring, a herdr server runs a stand-in agent, and the hub is published on
the Mac at `127.0.0.1:4790`. Tried on arm64: the CLI on the Mac paired
with that hub, listed and prompted the session, chatted with a bot on a
scripted provider, and systemd restarted the hub after it was killed. On
x86_64, `cargo test` and `cargo clippy` ran with the programs built on
arm64 for x86_64 and run by Docker's emulator, which cannot run `rustc`
itself; two hub tests fail there and only there, because the emulator
reports a missing program as one that started and exited 127. The
service has not run on x86_64.

0.1.0's archives, the files that were published, were tried: the arm64
one through `try.sh` (the unit ran the archive's `mphd`, and the Mac's
`mph` from the macOS archive paired with it and listed its bots and
sessions), and both Linux ones by hand in Debian containers, x86_64 under
emulation: the hub started, `mphd pair` paired `mph`, and `mph bots`
answered.

## The Linux app

`linux/dev.miniphant.Miniphant.yml` builds the Linux app as a Flatpak on
the GNOME 51 runtime: VTE for GTK 4 from its release tarball (the runtime
has none), then the app with the Rust SDK extension. The build needs no
network, as Flathub requires: the crates of `linux/Cargo.lock` are listed
as sources in `linux/cargo-sources.json`, which `flatpak-cargo-generator.py`
(from `flatpak-builder-tools`) makes from the lock file and which must be
made again whenever the lock file changes. The release workflow builds it on an x86_64 and an
arm64 runner and attaches `flatpak build-bundle`'s file:

```sh
flatpak-builder --user --install-deps-from=flathub --repo=repo build linux/dev.miniphant.Miniphant.yml
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    repo Miniphant.flatpak dev.miniphant.Miniphant
```

The hub and `mph` are not in it. The hub runs the coding agents and
harnesses of its machine and stays up without the app, which a sandboxed
program cannot do; `install.sh` installs it. What the Flatpak may do:

| Permission | For |
| --- | --- |
| `--share=network` | The hubs it is paired with. |
| `--socket=pulseaudio` | Calls: the microphone and the speaker. |
| `--talk-name=org.freedesktop.Flatpak` | Running `herdr agent attach` (a session's terminal) and `mphd` (pairing with the hub here, its devices) on the host, through `flatpak-spawn --host`. This is the same as running any program as the user. |
| `--socket=wayland`, `--socket=fallback-x11`, `--device=dri`, `--share=ipc` | The window. |

Pairing links go to the keyring through the secret portal and
notifications through the notification portal, neither of which needs a
permission. The app finds `herdr` and `mphd` on the host's `PATH`, then
in `~/.local/bin`, `~/.cargo/bin` and `/usr/local/bin`, as it does outside a
sandbox.

Tried on arm64, in a Debian 13 container (`linux/test/Dockerfile`) with
the same session as the app's other tests (`linux/test/session.sh`, with
`xdg-desktop-portal` and its GTK and GNOME Keyring backends): the
manifest built, the bundle installed with `flatpak install --user`, and
the app paired with a hub in another container by a typed link (kept
through the secret portal) and showed its bots. An approval's
notification went through the portal, and Allow on it sent the mail. A
call played and recorded through PulseAudio (null sinks), with Speaking,
Muted and End. With a hub and herdr on the same machine, **Use the hub on
this computer** paired through the host's `mphd`, and a local session's
terminal attached through `flatpak-spawn --host`. The release workflow
builds the x86_64 bundle on an x86_64 runner; on an arm64 machine
`packaging/linux/flatpak-x86_64.sh` builds it (see below).

The x86_64 bundle, built that way, was tried in an x86_64 Debian 13
container on the Mac's Docker, that is under emulation
(`packaging/linux/test/flatpak-x86_64.sh`): it installed with `flatpak
install --user --bundle`, and the app opened its window (No machines yet,
Add machine) in the session of `linux/test/session.sh`. The emulator
cannot create namespaces and flatpak's seccomp filter only allows x86_64
system calls, so that container sandboxes the app with the arm64 `bwrap`,
without the filter. Pairing, calls and terminals have not been tried in
it, nor the bundle on an x86_64 computer.

## The Android app

`./gradlew assembleRelease` signs with the key in `MPH_ANDROID_KEYSTORE`
(a keystore file), `MPH_ANDROID_KEYSTORE_PASSWORD`, `MPH_ANDROID_KEY_ALIAS`
and `MPH_ANDROID_KEY_PASSWORD`. Without them it signs with the SDK's debug
key and adds `-debug-signed` to the version name. Such an APK installs and
runs, but a properly signed version cannot replace it later: the user has
to uninstall it first, which drops the app's pairings.

`MPH_VERSION` (the tag) sets the version name; the version code is
`major × 10000 + minor × 100 + patch`.

## Secrets for the release workflow

All are optional; each group turns one thing on.

| Secret | Used for |
| --- | --- |
| `MAC_CERTIFICATE_P12` | The Developer ID Application certificate and key, exported as .p12 and base64-encoded. |
| `MAC_CERTIFICATE_PASSWORD` | The .p12's password. |
| `MAC_SIGN_IDENTITY` | The identity's name, `Developer ID Application: Name (TEAMID)`. |
| `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | Notarization: the Apple ID, the team, and an app-specific password. |
| `ANDROID_KEYSTORE` | The release keystore, base64-encoded. |
| `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | Its password, the key's alias and the key's password. |

## Building a release by hand

What `release.yml` does, on an Apple silicon Mac, unsigned. Give each
command the tag as `MPH_VERSION`, e.g. `v1.2.3`.

```sh
packaging/macos/release.sh            # packaging/macos/out/Miniphant-<version>.dmg, ad-hoc
cd android && ./build-rust.sh && ./gradlew assembleRelease   # debug-signed APK
```

`build-rust.sh` expects Cargo's output in `target/`, so run it without
`CARGO_TARGET_DIR`. `release.sh` leaves `mphd` and `mph` for the macOS
archive in `target/release`.

The Linux programs are cross-compiled with
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), which uses
[Zig](https://ziglang.org) as the C compiler and linker, against glibc 2.28:

```sh
cargo install --locked cargo-zigbuild      # and zig on PATH
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
cargo zigbuild --release --locked -p mphantd -p mphant --target x86_64-unknown-linux-gnu.2.28
cargo zigbuild --release --locked -p mphantd -p mphant --target aarch64-unknown-linux-gnu.2.28
```

The arm64 Flatpak is built in a Docker container from
`linux/test/Dockerfile`, privileged so that `flatpak-builder` can sandbox
its builds, with the commands under [The Linux app](#the-linux-app). The
Mac's Docker emulates x86_64 with an emulator that cannot run `rustc`, so
0.1.0 has no x86_64 one. `packaging/linux/flatpak-x86_64.sh` builds it
in the same kind of container, leaving
`linux/target/Miniphant-<version>-linux-x86_64.flatpak`
(`MPH_VERSION=v1.2.3` sets the version):

1. VTE: `flatpak-builder --arch=x86_64` with the x86_64 GNOME SDK's own
   compiler, under emulation. About 7 minutes the first time, then from
   `flatpak-builder`'s cache in `linux/target/flatpak-x86_64/state`.
2. The app: `cargo build --target x86_64-unknown-linux-gnu`, natively,
   linked by `x86_64-linux-gnu-gcc` against the x86_64 SDK (bind-mounted
   as a sysroot's `/usr`) and that VTE (its `/app`).
3. The bundle: `flatpak-builder --arch=x86_64` with the manifest's
   `miniphant` module replaced by one that installs the binary from 2
   (the only emulated commands are `install`), then `flatpak
   build-bundle --arch=x86_64`.

The x86_64 runtimes stay in the Docker volume `miniphant-flatpak-x86_64`
and the crates in `miniphant-cargo`; with them and VTE cached a build takes
about 3 minutes.
`packaging/linux/test/flatpak-x86_64.sh <bundle>` tries the result as
described under [The Linux app](#the-linux-app) and leaves
`linux/target/flatpak-x86_64/screenshot.png`.

Each archive is a directory `miniphant-hub-<version>-<os>-<arch>` holding
`mphd`, `mph`, `LICENSE` and `README.md`. Pack it with
`COPYFILE_DISABLE=1 tar --no-mac-metadata --no-xattrs --uid 0 --gid 0 -czf …`,
or macOS's tar adds `._` files to it. `SHA256SUMS` is
`shasum -a 256 -- *` over all the files, and `miniphant.rb` is the formula
with the tag's source address and its checksum filled in, as the workflow
does, and `miniphant-app.rb` the cask with the version and the disk
image's checksum. `install.sh` is `packaging/install.sh`.
`gh release create <tag> --prerelease --verify-tag` publishes them, the
formula and the cask go to the tap as above, and `site/build.sh` (with the
APK's address on the page and in README updated) makes what is pushed to
`gh-pages`.
