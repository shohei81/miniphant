# Contributing

## Building from source

You need [rustup](https://rustup.rs), which fetches the Rust that `rust-toolchain.toml`
names. Miniphant is developed on macOS (Apple silicon), and the hub and the command line are
tested on Linux too.

```sh
git clone https://github.com/shohei81/miniphant && cd miniphant
cargo install --locked --path crates/mphantd    # mphd, the hub
cargo install --locked --path crates/mphant     # mph, the command line

mphd &                    # the hub
mph login                 # let mph in on this machine
mph new claude . --attach
mphd pair                 # a code for a phone or another computer
```

The apps:

```sh
cd macos && ./build-app.sh && open "build/Miniphant Dev.app"   # Apple silicon, Swift 6

cd linux && cargo run --release                          # GTK 4.18, libadwaita 1.7, VTE 0.80 for GTK 4

cd android && export JAVA_HOME=<a JDK 21>
./build-rust.sh && ./gradlew assembleApkDebug            # Android SDK and NDK, cargo-ndk

just ios                                                 # Xcode, XcodeGen; see ios/README.md
```

## What a change has to pass

`just check`. It runs these one after another, stops at the first failure and says how
long each took; each is also a recipe of its own. While you work, `just changed` runs only
those that your changes can break.

| Recipe | Checks | Needs, besides Rust and `just` |
| --- | --- | --- |
| `rust-check` | formatting, clippy with warnings denied and the tests of the workspace; the client core with each app's features alone | OpenSSH's `sshd`, `lsof`; with [cargo-nextest](https://nexte.st) the tests run side by side, in less than half the time |
| `releases-check` | this tree with every released version since 0.1.9 at the other end | the network, for the programs of the releases, each once; without it, those fetched before |
| `scripts-test` | the helper scripts, and what goes into a hub archive | Python 3 |
| `icons-check` | that every app has the icons of `design/icons` | Python 3 |
| `android-check` | unit tests, lint and a debug build, without the native libraries | a JDK from 17 on and an Android SDK; Android Studio has both |
| `linux-check` | formatting, clippy and tests of the Linux app | on Linux GTK 4.18, libadwaita 1.7, VTE and `xvfb-run`; on a Mac Docker Desktop |
| `apple-test` | the Swift the Mac and iOS apps share | a Mac with the Command Line Tools |
| `ios-check` | types, strings and unit tests, on Mac Catalyst | the same |
| `mac-check` | a debug build and the tests of the Mac app | the same, Apple silicon |

The last three run on a Mac only. On a Mac `linux-check` starts Docker Desktop when it is
not running and stops it again afterwards, but not beside an Android emulator, which
Docker Desktop would end as it starts. It keeps an image and the volume
`miniphant-linux-target`, about 4.5 GB together. But for `releases-check`, the tests need no
network beyond the machine, and none needs an agent or an account: agents' screens and
transcripts are recorded fixtures.
`just advisories`, by itself, looks for known vulnerabilities in the crates; it needs
`cargo-deny` and the network.

**On GitHub** a push to `main` runs those that what is new can break and that need no Mac, and
a pull request the Mac's as well. `gh workflow run ci.yml` runs all that need none: start it
once, when a piece of work is done. **The Mac's** run on a Mac of yours meanwhile,
`scripts/mac-checks.sh <commit>`, in a checkout of its own and in about six minutes; what
became of them stands beside the commit on GitHub. Without a Mac, `gh workflow run ci.yml -f
mac=true` asks GitHub for one. It often has none; the run then starts again by itself.

**A newer Rust** is one number, in `rust-toolchain.toml` and `linux/test/Dockerfile`; a test
holds the two together.

## Where things are

| Path | |
| --- | --- |
| `crates/mphantd` | The hub, `mphd` |
| `crates/mphant` | The command line, `mph` |
| `crates/mphant-term` | The process that holds the terminals, what a terminal shows, keys |
| `crates/mphant-desk` | How the desktop apps are worked: windows, keys, commands, pickers |
| `crates/mphant-render` | SVG and formulas as pictures |
| `crates/mphant-client` | The client core: ways to a hub, pinned TLS, reconnection, attaching |
| `crates/mphant-ffi` | Swift and Kotlin bindings (UniFFI) |
| `crates/mphant-protocol` | Wire types shared by all of the above |
| `macos`, `linux`, `ios`, `android` | The apps |
| `apple` | The Swift the macOS and iOS apps share |
| `design` | The icon, the icons, the app mockups |
| `packaging` | The installer, the disk image, Homebrew, the Flatpaks, the release scripts |
| `scripts` | Helpers the build scripts share |
| `site` | The landing page, published from the `gh-pages` branch |

One more terminal to import from is one file in `crates/mphant-desk/src/import`, with a
recorded configuration for its tests. Nothing that is read there is ever run.

[docs/design.md](docs/design.md) has the decisions and the protocol, and
[docs/visual-design.md](docs/visual-design.md) how the apps look and speak.

## Reporting what breaks

[Open an issue](https://github.com/shohei81/miniphant/issues) with the output of `mph
doctor`: it is made for that. It names devices, addresses and folders, and nothing that was
said, so look it over first. What touches security is
[reported in private](docs/security.md#found-something).
