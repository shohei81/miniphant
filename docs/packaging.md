# Packaging and releases

How Miniphant gets onto a machine without a developer's tools, what a
release contains, and what an owner has to supply to sign it.

## What a release contains

`packaging/release-all.sh 1.2.3` builds these on an Apple silicon Mac and
checks them, and a tag `v1.2.3` runs `.github/workflows/release.yml`, which
does the same and leaves a draft release. [releasing.md](releasing.md) has
the procedure. A release has:

| File | What it is |
| --- | --- |
| `Miniphant-1.2.3.dmg` | The Mac app (Apple silicon), carrying the hub and `mph`. |
| `Miniphant-1.2.3.apk` | The Android app; `-debug-signed` in the name when no release key was given. |
| `Miniphant-1.2.3.ipa` | The iPhone and iPad app, without a signature ([below](#the-iphone-and-ipad-app)). |
| `Miniphant-1.2.3-linux-x86_64.flatpak`, `…-linux-arm64.flatpak` | The Linux app, a Flatpak bundle on the GNOME runtime. |
| `miniphant-hub-1.2.3-macos-arm64.tar.gz` | `mphd` and `mph` for a Mac without the app. |
| `miniphant-hub-1.2.3-linux-x86_64.tar.gz`, `…-linux-arm64.tar.gz` | The same for Linux. |
| `miniphant-1.2.3.tar.gz` | The source, `git archive` of the tagged commit; the formula builds from it. |
| `install.sh` | The installer (below), as it was at the tag. |
| `miniphant.rb` | The Homebrew formula, with the source archive's address and checksum filled in. |
| `miniphant-app.rb` | The Homebrew cask for the Mac app, with the version and the disk image's checksum filled in. |
| `SHA256SUMS` | Checksums of all of the above. |

`packaging/verify-release.sh` checks them before they are published.
`.github/workflows/ci.yml` checks the Rust workspace on Linux with every push,
and that and all four apps with every pull request and when it is started by
hand.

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
--user`. While GitHub does not answer (a 5xx, no connection) it tries
again four times within half a minute, and says so. It asks its questions,
whether to install flatpak and whether to open the app, on `/dev/tty`, and none
when nobody sits at one. Its last lines name the next step; it ends with 1 when
the app or the service is missing. `scripts/install.test.sh` tries that with
stand-ins. A copy fetched with `curl` carries no quarantine attribute, so the
Mac app opens without Gatekeeper's question. The hub's service is a launch
agent `dev.miniphant.hub` on a Mac, skipped when the app's own
`dev.miniphant.Miniphant.hub` is installed, and a systemd user unit on Linux.
The launch agent names `HOME` and `PATH` itself, so a run with a temporary
`HOME` (and `--app-dir`) tries everything without touching the user's hub or
app; beside a hub that runs, add `--no-service`, as both would want the same
port.

### Updating while sessions run

The terminals are held by a process of their own
([terminals.md](terminals.md#the-host)), which must not end with the hub:

- **launchd** ends the processes of the job's process group. The host is in a
  session, and so a group, of its own and goes on; checked on macOS with a
  throwaway launch agent, whose child in a session of its own outlived
  `launchctl bootout` while one in the job's group did not. The launch agents
  need no setting for it.
- **systemd** ends everything in the unit's control group, whatever session
  it is in, so the unit has `KillMode=process`: stopping or restarting it
  ends `mphd` alone. `systemctl` then notes that a process is left running,
  which is the point. Logging out ends the user's service manager and with it
  the sessions, unless lingering is on (`loginctl enable-linger`), which the
  installer mentions.
- **Homebrew services** on a Mac use launchd. On Linux they write a unit
  without `KillMode`; use the installer there.

Removing Miniphant therefore leaves running sessions behind. Every way to
remove it starts with `mphd terminals stop`
([install.md](install.md#updating-and-removing)).

## The Mac app

`macos/build-app.sh` builds the app and puts release builds of `mphd` and
`mph` in `Contents/Helpers`. Every piece of code in the bundle is signed
with the hardened runtime, inside out, so what runs on a developer's Mac is
what a notarized build runs. The app has no entitlements; libghostty,
the Rust client core and the hub need no exception from the hardened
runtime (no JIT, no unsigned libraries, no library validation exemption).

A build by hand is *Miniphant Dev*, `dev.miniphant.dev`: an app of its own, with
settings, logins and a hub agent beside those of the installed one, and it opens no
`mphant://` links. Only `packaging/macos/release.sh` asks for the name and the
identifier of the released app, which `packaging/verify-release.sh` checks: macOS opens
whichever app it finds under them, also an old one in a build folder.

`packaging/macos/release.sh` builds the app into a disk image that opens
as a fixed window with the app, an arrow and Applications to drag it to.
That layout is a `.DS_Store` and a background picture in
`packaging/macos/dmg`, made once with
[dmgbuild](https://github.com/dmgbuild/dmgbuild) from `layout.py` there
(which says how to make them again), so a release does not need dmgbuild.
Given

- `MPH_SIGN_IDENTITY`, the name of a certificate, it signs everything with
  it and a secure timestamp, and signs the image;
- `MPH_NOTARY_PROFILE` as well, with a "Developer ID Application"
  certificate, a profile stored with
  `xcrun notarytool store-credentials` (or `MPH_NOTARY_APPLE_ID`,
  `MPH_NOTARY_TEAM_ID` and `MPH_NOTARY_PASSWORD`), it notarizes the app and
  the image, staples both, so they open without a network connection, and
  has `spctl` assess them as Gatekeeper would.

Without them it builds an ad-hoc signed image and says so. Beside the image
it packs the app's own signed `mphd` and `mph` as the macOS hub archive.
Releases are signed with a certificate of our own
([releasing.md](releasing.md#the-mac-a-certificate-of-our-own)); the
notarized path has not been tried, for want of a Developer ID.

### What our own certificate means for a user

- **Gatekeeper.** macOS does not know who made the app and will not open it
  with a double click. The first time, the user opens it from System
  Settings › Privacy & Security › Open Anyway (or Control-clicks it and
  chooses Open), and confirms.
- **Permissions stay.** macOS keeps what the user allowed (folders,
  notifications, the local network) under the app's name and its
  certificate, so an update is not asked about again. An ad-hoc signed
  build is another app each time, and is.
- A Developer ID would remove the first: Gatekeeper opens a notarized app.

### The hub the app runs

The switch **Run agents on this Mac**, on the first start and in Settings ›
Devices, has the app run a hub. It copies
`mphd` and `mph` to `~/Library/Application Support/<bundle id>/bin` and
installs a launch agent `<bundle id>.hub` in `~/Library/LaunchAgents`
(`dev.miniphant.Miniphant.hub` for the released app) that starts at login and
restarts the hub if it fails. Then it gets a login of its own from the bundled
`mphd join`, as a file of `~/Library/Application Support/<bundle id>/access`,
which only the user can read. It does not use the Keychain: that asks about
every item again when the app's signature is another one, as after each update of
an ad-hoc signed build.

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
  the hub again. It writes its version beside them, in `bin/version`. An app that
  is older than these programs, or than another copy of the app on the Mac, leaves
  the hub as it is and asks which of the two to use. Copies in the Trash or on a
  disk image do not count, and neither does a version it cannot compare.
- **A hub the user runs.** If no agent is installed but the hub's
  directory says a hub listens and something answers there, the app connects
  to that hub and leaves it alone: it does not start a second one.
- **Turning the switch off** says how many sessions still run and offers to end
  them, stops the hub and removes the agent, the copies, the hub's log and
  the command line links. `~/.mphant` stays.
- **The command line**, on request, is two symbolic links in
  `/usr/local/bin` when that is writable, otherwise in `~/.local/bin`. A file
  that is already there is never replaced.

For this Mac the hub listens at `127.0.0.1:4747`. For other machines it opens
TCP port 4748 while one is paired, a code is shown or the Mac is seen nearby
([design.md](design.md#connections)). With macOS's firewall on, an ad-hoc signed
`mphd` is asked about once, and an update at the same path is not.

### Updates

The app asks GitHub for the project's releases once a day (and when asked
in Settings › About) and, when one is newer, offers to open its page. It
downloads and installs nothing itself. Someone running a pre-release is
offered newer pre-releases as well as releases; someone running a release
only releases. The app runs a pre-release when its version has a suffix
(`0.2.0-beta.1`) or when its own release on GitHub is marked as one, as
0.1.0 is. A version with a suffix comes before the same version without
one.

What remains, for when releases are signed: installing updates in the app
with [Sparkle](https://sparkle-project.org). Sparkle checks each download
against an EdDSA key whose public half is in the app, and replaces the app
in place; it needs an appcast feed published with each release.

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
(`~/.config/systemd/user/mphd.service`).

`packaging/linux/test/try.sh <dir>` tries this in a Debian 13 container
with systemd as init, from a directory with an archive and `SHA256SUMS`
served the way GitHub serves a release: `install.sh` installs the programs,
writes and starts the unit, `mph` pairs and starts a stand-in agent, and the
same agent must still run after the hub was restarted and after the installer
ran again. It leaves the hub running and says how to pair a device with it.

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

The hub and `mph` are not in it. The hub runs the coding agents of its
machine and stays up without the app, which a sandboxed program cannot do;
`install.sh` installs it. What the Flatpak may do:

| Permission | For |
| --- | --- |
| `--share=network` | The hubs it is paired with. |
| `--socket=pulseaudio` | The sounds you chose for a session that waits or is done. |
| `--filesystem=home:ro` | Those sounds' files, and what other terminals are set to when you import it. |
| `--filesystem=xdg-config/miniphant:create` | The [configuration file](keys.md#the-configuration-file), the same one as outside the sandbox. |
| `--talk-name=org.freedesktop.Flatpak` | Running `mphd` (pairing with the hub here, its devices), the installer when you update, and your editor on the host, through `flatpak-spawn --host`. This is the same as running any program as the user. |
| `--socket=wayland`, `--socket=fallback-x11`, `--device=dri`, `--share=ipc` | The window. |

Notifications go through the notification portal, which needs no
permission. Logins are files in the app's own data folder
(`~/.var/app/dev.miniphant.Miniphant/data`). The app finds `mphd` on the host's `PATH`, then in
`~/.local/bin`, `~/.cargo/bin` and `/usr/local/bin`, as it does outside a
sandbox. The terminals need no program on the host: they arrive over the
app's connection to the hub.

The release workflow builds the x86_64 bundle on an x86_64 runner; on an
arm64 machine `packaging/linux/flatpak-x86_64.sh` builds it (see below).

The x86_64 bundle, built that way, was tried in an x86_64 Debian 13
container on the Mac's Docker, that is under emulation
(`packaging/linux/test/flatpak-x86_64.sh`): it installed with `flatpak
install --user --bundle`, and the app opened its window (No machines yet,
Add machine) in the session of `linux/test/session.sh`. The emulator
cannot create namespaces and flatpak's seccomp filter only allows x86_64
system calls, so that container sandboxes the app with the arm64 `bwrap`,
without the filter. Pairing and terminals have not been tried in it, nor the
bundle on an x86_64 computer.

## The Android app

It is built in two flavours of one app, with the same name, key and version
numbers, so that a phone can go from one to the other and keeps its pairings:

- `apk` is the file on GitHub. It updates itself (below).
- `play` is the bundle for Google Play, which updates it and forbids an app to do
  so itself. What fetches and installs an update is in `android/app/src/apk` and
  not in this one, nor are its two permissions. It carries the names of the client
  core's functions, with which the Play Console makes a crash readable; phones do
  not download them.

`./gradlew assembleApkRelease bundlePlayRelease` signs with the key in `MPH_ANDROID_KEYSTORE`
(a keystore file) and `MPH_ANDROID_KEYSTORE_PASSWORD`, with
`MPH_ANDROID_KEY_ALIAS` (default `miniphant`) and `MPH_ANDROID_KEY_PASSWORD`
(default the keystore's), each from the environment or else from
`~/.gradle/gradle.properties`. Without a keystore it signs with the SDK's
debug key, adds `-debug-signed` to the version name and says so. Such an
APK installs and runs, but a properly signed version cannot replace it
later: the user has to uninstall it first, which drops the app's pairings.
[releasing.md](releasing.md#the-android-release-key) says how to make and
keep the key.

`MPH_VERSION` (the tag) sets the version name; the version code is
`major × 10000 + minor × 100 + patch`.

### Updates on a phone

The APK follows the newest of its machines. A hub says in `Welcome` which
version of Miniphant it comes from, and when a connected one is newer than the
app, the app offers that release; it asks GitHub for nothing before. It takes
`Miniphant-<version>.apk` from this project's releases and from nowhere else,
whatever a hub says, and hands it to Android, which puts it in the app's place
only when it is signed with the same key. A version with a suffix
(`0.2.0-beta.1`) is not followed, nor does an app with one follow.

- **With a button** on the home screen and in Settings › About. The first time,
  Android asks whether Miniphant may install apps. The app closes, and the new
  one leads back to itself with a notification.
- **By itself**, unless that is switched off in Settings › About: while nobody
  uses the phone, over a network that is not paid by the byte (`UpdateJob`). It
  needs Android 12, and the permission the first update by hand asked for. A
  version the user turned down does not come by itself again.

When it ends without being installed, the card says which version the phone still
has and what gets it on: the page of the permission, or *Try again*. Android says
nothing when its question or Play Protect's is left with Home; the card then says
that they wait for an answer. A file that Android turned down can be opened in
the browser, where Android gives its reason.

Google Play Protect looks at every package before Android installs it. A file it
has not met it asks about, on the screen: the user is to send it to Google for a
scan. Once one phone has done that, the others install it without a question. So
each release goes through a trial phone before anybody's own
([releasing.md](releasing.md#checklist), step 10).

## The iPhone and iPad app

`packaging/ios/release.sh` builds it for devices and packs it as
`Miniphant-<version>.ipa`, a zip with `Payload/Miniphant.app`. It has no signature: one
of ours would count on our own devices alone. What installs it, such as AltStore, signs
it with its user's Apple account, and gives it an identifier of that account's. A free
account's signature holds for 7 days; AltStore renews it.

AltStore and SideStore learn of a version from
<https://shohei81.github.io/miniphant/altstore.json>, which `site/build.sh` makes of
`site/altstore.json` and every release on GitHub that has an `.ipa`, the latest first.
AltStore refuses an app that asks for a permission its source does not name:
`verify-release.sh` compares the two. A new `…UsageDescription` in `ios/project.yml`
goes into `site/altstore.json`, too.

## Building a release on a Mac

`packaging/release-all.sh <version>` runs these steps; the release
workflow's secrets are listed in [releasing.md](releasing.md#github-secrets).
Each build takes the tag as `MPH_VERSION`, e.g. `v1.2.3`.

```sh
packaging/macos/release.sh            # packaging/macos/out/Miniphant-<version>.dmg and the macOS hub archive
packaging/ios/release.sh              # packaging/ios/out/Miniphant-<version>.ipa; needs Xcode and XcodeGen
cd android && ./build-rust.sh && ./gradlew assembleApkRelease bundlePlayRelease   # the APK, and the bundle for Google Play
```

The Linux programs are cross-compiled with
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), which uses
[Zig](https://ziglang.org) as the C compiler and linker, against glibc 2.28:

```sh
cargo install --locked cargo-zigbuild      # and zig on PATH
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu
cargo zigbuild --release --locked -p mphantd -p mphant --target x86_64-unknown-linux-gnu.2.28
cargo zigbuild --release --locked -p mphantd -p mphant --target aarch64-unknown-linux-gnu.2.28
```

`packaging/linux/flatpak-arm64.sh` builds the arm64 Flatpak in a Docker
container from `linux/test/Dockerfile`, privileged so that
`flatpak-builder` can sandbox its builds, with the commands under
[The Linux app](#the-linux-app), leaving
`linux/target/Miniphant-<version>-linux-arm64.flatpak`. The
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
`mphd`, `mph`, `LICENSE`, `README.md` and `THIRD_PARTY_NOTICES.txt`, packed by
`packaging/pack-hub.sh` without the `._` files macOS's tar would add. The
notices name every crate in the two programs with its terms:
`packaging/notices.py` takes them from the crates as it packs, and stops when a
crate says none. The Mac app and the Flatpaks get theirs from it in the same
way, after a file of their own for what is no crate, such as the icons, fonts
and Ghostty. The source archive is
`git archive --prefix=miniphant-<version>/` of the commit, and
`packaging/homebrew/fill.sh` fills in the formula from it and the cask from
the disk image. `install.sh` is `packaging/install.sh`, and `SHA256SUMS`
is `shasum -a 256 -- *` over all the files. [releasing.md](releasing.md)
has the rest: checking, tagging, publishing, the tap and `gh-pages`.
