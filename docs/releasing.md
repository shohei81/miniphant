# Releasing

How a release is made, checked and published, and what the owner sets up
once so that it is signed. [packaging.md](packaging.md) says what each file
is and how it is built.

A release is built on an Apple silicon Mac by `packaging/release-all.sh`,
which stops before anything leaves the machine, or on GitHub by
`.github/workflows/release.yml`, which a pushed tag starts and which leaves a
draft release. Signing is optional in both: without the owner's keys the Mac
app is ad-hoc signed, and the APK is signed with the debug key and named
`…-debug-signed.apk`. The iPhone and iPad app is never signed. Each of GitHub's runners makes a debug key of its own, so
such an APK never installs over the one before it, and macOS takes every
ad-hoc signed version for another app and asks for its permissions again.

## Checklist

1. **Bump the version** in one commit named `Release <version>`, as
   `cc43901` did for 0.1.2. `release-all.sh` refuses a version that one of
   the starred files does not carry.
   - `Cargo.toml` (`[workspace.package] version`)\*, and the `mphant-client`
     and `mphant-protocol` dependency versions in `crates/mphant/Cargo.toml`;
     `cargo check` updates `Cargo.lock`.
   - `linux/Cargo.toml`\*; `cargo check --manifest-path linux/Cargo.toml`
     updates `linux/Cargo.lock`. Only the app's own version changes in it,
     so `linux/cargo-sources.json` stays as it is.
   - `ios/project.yml` (`MARKETING_VERSION`)\*.
   - `linux/data/dev.miniphant.Miniphant.metainfo.xml`: a new
     `<release version="<version>" date="YYYY-MM-DD"/>` first in
     `<releases>`\*.
   - `site/index.html`\* and `site/ja/index.html`\*, the same page in Japanese: the
     disk image's and the APK's addresses, and the latest version above them. The APK
     is `Miniphant-<version>.apk` when it is release-signed, else
     `Miniphant-<version>-debug-signed.apk`; the same address is in
     `docs/install.md`, which names the version in its options table, too.
   - `packaging/homebrew/miniphant-app.rb`: `version` (`fill.sh` writes the
     release's copy whatever it says; this keeps the template current).
2. **What changed.** There is no changelog file: the release's notes are
   GitHub's generated list of commits, edited into a few lines on what a
   user notices, and the metainfo `<release>` entry is what Linux software
   centres show. A release that raises `OLDEST_HUB` in
   `crates/mphant-protocol` says first that hub and apps are updated
   together, and raises `oldest` in `scripts/releases-check.sh` with it. What
   needs both ends to be new goes into the table in
   [upgrading.md](upgrading.md#what-to-update-first). If signing changed, update
   *Opening the Mac app the first time* in `docs/install.md` and the cask's
   caveats (below).
   **The pictures** in `docs/images`, which `README.md` and the landing page
   show, are taken by the apps themselves: when something in them looks
   different now, `just pictures` takes all of them anew in about ten minutes,
   `just pictures mac`, in English and Japanese, and `just pictures phone` a part. Look at each before
   you commit it. What is said in them is made up in
   `scripts/pictures/story.py`. The code to scan leads to the project's page,
   and `just check` refuses a picture with one that Miniphant would open.
   **The listing on Google Play** is in `fastlane/metadata/android`, in English and
   Japanese. `just pictures store` takes its pictures from the release in
   `dist/<version>`, and `scripts/store-listing.test.sh` checks that Google takes
   the texts and pictures as they are.
   **The video** `site/connected-device.mp4` shows Google why the Android app keeps a
   foreground service. The declaration in the Play Console links to it on the landing
   page, so it stays there, and is recorded anew when pairing or the notifications
   look different.
   **The privacy policy**, `site/privacy.html` and `site/privacy.ja.html`, says what
   is kept and sent. A release that changes any of that changes both, with their date.
3. **Dry run.** With the bump committed: `packaging/release-all.sh --dry-run
   <version>`. It lists everything that would stop a release (a dirty tree,
   a version not bumped, an existing tag, missing tools), runs `just check`,
   makes the cheap files in `dist/<version>` and checks them. `just check`
   covers the workspace, [the versions before](#with-the-versions-before) and all
   four apps, and stops at the first that fails; [Tools](#tools) says what it
   needs. On GitHub,
   `gh workflow run release.yml -f version=<version>` builds and checks every
   file of what is pushed to `main`, in about 20 minutes and what it waits for a Mac, without a tag or a
   release. Its files are there to try: `gh run download <run>`. Start it together with the
   checks of that commit, those of the push to `main` and `scripts/mac-checks.sh`: when all
   three have passed, the tag finds the files there and builds nothing.
4. **Build.** On GitHub, by pushing the tag: go on at 6. Or here, with the
   signing variables of [the Mac](#the-mac-developer-id)
   in the environment and the [Android key](#the-android-release-key) in
   `~/.gradle/gradle.properties`:

   ```sh
   export MPH_SIGN_IDENTITY="Developer ID Application: <Name> (<TEAMID>)"
   export MPH_NOTARY_PROFILE=miniphant
   packaging/release-all.sh <version>
   ```

   It checks the same things, then builds every file into `dist/<version>`
   (the disk image and macOS hub archive, the APK, the iPhone and iPad app, which
   needs Xcode, both Flatpaks in Docker,
   the Linux hub archives with `cargo zigbuild`, the source archive,
   `install.sh`, the filled-in formula and cask, `SHA256SUMS`). Notarizing
   takes a few minutes per submission, two submissions (the app, then the
   image).
5. **Verify.** `release-all.sh` ends with `packaging/verify-release.sh
   <version> dist/<version>`, which can be run again on its own: every file
   there and nothing else, the checksums, the disk image (version,
   signatures, the hardened runtime, no entitlements, and for a
   Developer ID build the stapled tickets and Gatekeeper's verdict), the
   archives' contents, architectures and glibc floor, the APK's signature,
   version and native libraries, the iPhone and iPad app's (for devices, for both, not
   signed, asking for what `site/altstore.json` says), the formula and cask. It fails on a
   notarized image whose cask still says the app is unsigned.
   The bundle for Google Play is no file of the release: `release-all.sh` leaves
   it beside the directory, as `dist/Miniphant-<version>.aab`, and the workflow
   as its artifact `google-play` (`gh run download <run> -n google-play`).
   `verify-release.sh --play <version> <bundle>` checks it. Google Play signs
   what phones get from it. Before the first upload, give Play App Signing the
   [release key](#the-android-release-key) instead of the one it offers to make:
   only then can a phone go from the APK to Google Play and keep its pairings.
6. **Tag and publish.** `release-all.sh` prints these with the commit and
   paths filled in; it runs none of them:

   ```sh
   git push origin HEAD:main
   git tag -a v<version> -m "Miniphant <version>" <commit>
   git push origin v<version>
   gh release create v<version> --verify-tag --title "Miniphant <version>" \
       --generate-notes dist/<version>/*
   ```

   A version with a suffix (`1.2.0-rc.1`) gets `--prerelease`; add it by
   hand to keep a plain version a pre-release, as 0.1.x were.

   With the workflow, stop after pushing the tag: it takes the files of the dry run of
   that commit, or builds them when there was none that passed, and
   leaves a draft, which the notes and the last step turn into a release:

   ```sh
   gh run watch                    # a run that got no machine starts again by itself
   gh release edit v<version> --notes-file <notes> --prerelease --draft=false
   gh release download v<version> --dir dist/<version>     # for the tap, below
   ```
7. **The tap.** Copy the filled-in formula and cask into
   `shohei81/homebrew-tap` in a commit named `miniphant <version>`:

   ```sh
   gh repo clone shohei81/homebrew-tap /tmp/homebrew-tap
   cp dist/<version>/miniphant.rb /tmp/homebrew-tap/Formula/miniphant.rb
   cp dist/<version>/miniphant-app.rb /tmp/homebrew-tap/Casks/miniphant-app.rb
   git -C /tmp/homebrew-tap commit -am "miniphant <version>"
   git -C /tmp/homebrew-tap push
   ```

8. **The landing page**, once the release is published: it has the versions AltStore
   offers as updates. `site/build.sh` (qrencode, jq) makes
   what the `gh-pages` branch holds, `install.sh` included, so the installer
   users pipe into `sh` changes with the release:

   ```sh
   site/build.sh /tmp/miniphant-site
   git worktree add /tmp/miniphant-gh-pages gh-pages
   rsync -ac --delete --exclude .git /tmp/miniphant-site/ /tmp/miniphant-gh-pages/
   git -C /tmp/miniphant-gh-pages add -A
   git -C /tmp/miniphant-gh-pages commit -m "Publish the landing page from site/ at <commit>"
   git -C /tmp/miniphant-gh-pages push origin gh-pages
   ```

   `-c` has rsync compare what is in the files. By size and time alone a page with
   another version in it can pass for the old one, and the links stay the old ones.

9. **What GitHub says about it.** `packaging/about.sh` sets the description beside
   the repository's files, its link and its topics. The description begins with
   the line under the README's title, so a new one is on GitHub, too.

10. **Smoke install**, from what was published:
   - The installer in a throwaway home, which touches neither the user's
     hub nor their app nor their Keychain:
     `HOME=$(mktemp -d) sh -c 'curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh -s -- --version v<version> --app-dir "$HOME/Applications" --no-service'`,
     then open the copied app once: a notarized one opens without
     Gatekeeper's question.
   - `brew install shohei81/tap/miniphant && brew test miniphant`, and
     `brew install --cask shohei81/tap/miniphant-app` on a Mac without the
     app.
   - The APK on a phone, by the app's own update: put the previous version on an
     emulator with Google Play, pair it with a hub of the new one, and tap
     Update. Play Protect does not know the file yet: choose Scan app, then
     Install. The pairings have to be there afterwards. Do this before any
     machine with a phone of its own gets the new hub: phones update by
     themselves, and Play Protect asks only about files nobody had scanned.
   - The Flatpaks: `packaging/linux/test/try.sh` and
     `packaging/linux/test/flatpak-x86_64.sh` ([packaging.md](packaging.md)).

11. **Google Play.** Its testers get the version by the bundle of step 5. In the Play
    Console: *Testing › Closed testing*, the track *Alpha*, *Create new release*, with the
    bundle and what changed for a phone's user, in English and Japanese, each in at most
    500 characters. *Save* sends nothing yet: that is *Submit for review* in the *Publishing
    overview*. The first review took nine minutes, and Google says up to a week. Whatever
    is sent during a review may start it anew, so send everything at once. *Internal
    testing* needs no review, for a look on a phone before the testers get it; whoever is
    in that test has to leave it to count in the other.

## With the versions before

Google Play updates phones by itself, and nobody updates a phone and a computer at
the same moment. So `just releases-check` runs the tree with every release since
0.1.9 at the other end, in about a minute once it is built: today's app on each released
`mphd`, and each released `mph` on today's. They go through what a person does: let a
device in, start an agent and a shell, write, read, answer, stop, end, lose the
connection, and go on after the hub was replaced by a newer one and by an older one.
Each released `mph` also has to understand every kind of thing that today's hub says,
as the apps of its version have the same code for that.

It is part of `just check`, and on GitHub of the run of everything before a release and
of every push that changes the protocol, the client core, the terminals or the hub. The
programs are fetched from the releases once, checked against their `SHA256SUMS` and
kept in `target/releases`. A tag whose release is still a draft is left out.
`just releases-check 0.1.11` takes that one alone.

What it finds is mended in the tree, as what was released stays as it is: the app asks an
older hub for nothing that one does not know (`too_old` in
`crates/mphant-client/src/replies.rs`), and the hub sends nothing unasked that an older app
cannot read, and leaves no field out that one needs.

## Tools

`release-all.sh` checks for these and says how to get what is missing:
`just`, rustup with the targets `x86_64-unknown-linux-gnu`,
`aarch64-unknown-linux-gnu`, `aarch64-linux-android` and
`x86_64-linux-android`, `cargo-ndk`, `cargo-zigbuild` and `zig`, Docker
(running), Xcode with the iOS SDK and XcodeGen, a JDK 17 or later (it uses Homebrew's `openjdk@21` when
`JAVA_HOME` is unset), and an Android SDK with an NDK and build tools.

`just check`, by itself, needs less: a Mac with the Command Line Tools and
`jq`, Rust, Python 3, a JDK 17 or later and an
Android SDK, without an NDK, and Docker Desktop for the Linux app, which it
starts when no Docker answers and then stops again. It needs no Xcode: the iOS
app is type-checked and its unit tests run in a Mac Catalyst process, which
does not replace `just ios`. On Linux it leaves out the Mac and iOS apps and
the Swift they share. The versions before come over the network. The tests of
SSH need `sshd` and `ssh-keygen`: macOS has them, Debian in `openssh-server`. `just advisories`, which needs `cargo-deny` and
the network, looks for known vulnerabilities in the crates; it is not part of
the gate, but runs on pull requests and every week, so look at it before a
release.

## The owner's one-time steps

### The Mac: a certificate of our own

Apple does not know it, so macOS still has the user allow the app the first
time. But every version signed with it is the same app to macOS, and keeps the
permissions the user gave the one before: folders, notifications, the local
network. GitHub has it since 0.1.8, in the secrets `MAC_CERTIFICATE_P12` and
`MAC_CERTIFICATE_PASSWORD`, and its name, `Miniphant`, in the variable
`MAC_SIGN_IDENTITY`. Its SHA-1 fingerprint, which `codesign -d -r-
Miniphant.app` shows as `certificate leaf`:

```
50:ED:03:BD:E7:5C:19:35:FE:FE:8C:1B:D3:08:E9:01:19:C4:4F:87
```

It was made with `openssl req -x509` (`CN=Miniphant`, extended key usage *code
signing*, valid until 2056). Keep the `.p12` and its password with the Android
key's backups. When it is lost, users have to give their permissions once more.

To sign here, import it into a keychain and name it:

```sh
MPH_SIGN_IDENTITY=Miniphant packaging/release-all.sh <version>
```

With a Developer ID the secrets and the variable hold that one instead, and
users are asked once more.

### The Mac: Developer ID

1. **Join the Apple Developer Program** (99 USD a year) at
   <https://developer.apple.com/programs/enroll/>, as an individual, with
   the Apple ID that should own the app. The team ID, ten characters, is on
   the Membership page of <https://developer.apple.com/account>.
2. **Make a Developer ID Application certificate.** Only the account holder
   can. Without Xcode:
   1. Keychain Access › Certificate Assistant › Request a Certificate From
      a Certificate Authority: your email and name, *Saved to disk*. The
      private key stays in the login keychain.
   2. At <https://developer.apple.com/account/resources/certificates/add>
      choose **Developer ID Application**, the G2 Sub-CA, and upload the
      request. Download the certificate and open it, which adds it to the
      login keychain beside its key.
   3. If macOS does not trust it yet, add Apple's intermediate, *Developer
      ID - G2*, from <https://www.apple.com/certificateauthority/>.
   4. `security find-identity -v -p codesigning` lists it as
      `"Developer ID Application: <Name> (<TEAMID>)"`: that whole string is
      `MPH_SIGN_IDENTITY`.
3. **Export it** for backup and for the workflow: Keychain Access › login ›
   My Certificates, the Developer ID Application certificate (with its key
   under it), File › Export Items, format Personal Information Exchange
   (.p12), with a strong password. Keep the .p12 and its password with the
   Android key's backups (below). A lost key means revoking the certificate
   and making another; apps signed before stay valid.
4. **An app-specific password** for notarizing: <https://account.apple.com>
   › Sign-In and Security › App-Specific Passwords.
5. **Store the notary credentials** in the login keychain, once per Mac;
   it asks for the app-specific password:

   ```sh
   xcrun notarytool store-credentials miniphant --apple-id <you@example.com> --team-id <TEAMID>
   ```

   `MPH_NOTARY_PROFILE=miniphant` then names them. Without a stored profile,
   `release.sh` also takes `MPH_NOTARY_APPLE_ID`, `MPH_NOTARY_TEAM_ID` and
   `MPH_NOTARY_PASSWORD`.
6. **Try it** before the first signed release:
   `MPH_SIGN_IDENTITY=… MPH_NOTARY_PROFILE=miniphant MPH_OUT=/tmp/signed packaging/macos/release.sh`,
   then `packaging/verify-release.sh --partial <version> /tmp/signed`.
7. **With the first notarized release**, drop what says the app is unsigned:
   the first paragraph of the cask's caveats
   (`packaging/homebrew/miniphant-app.rb`; `verify-release.sh` fails until
   it is gone), the Gatekeeper steps in `docs/install.md` and the ad-hoc notes
   in [packaging.md](packaging.md). macOS asks
   users of an ad-hoc build once more for the permissions it had after they
   update to the signed one; after that, signed updates no longer ask.

The app, the hub, `mph`, libghostty and the Rust client core need no
entitlement and nothing beyond the hardened runtime's defaults:
none of them generate code at run time (no `MAP_JIT`,
`pthread_jit_write_protect_np` or `dlopen` in their symbol tables), they
load no unsigned libraries, and every build, ad-hoc ones included, already
runs them with the hardened runtime.

### The Android release key

An APK can only be updated by one signed with the same key, for as long as
the app exists, so the key is made once and kept safe.

**It is made**, on 26 December 2026, and is in the repository's secrets with its
password; nobody can read them back from there, so the owner's copies are the
only ones. The certificate's SHA-256 is
`1A:E9:6E:87:84:A8:F2:B3:0B:20:82:80:AE:65:47:33:93:5D:0A:B6:AA:E7:E8:B9:78:C5:6F:8C:F4:6F:72:BD`.
How that was done, for another Mac or another key:

1. Make it outside the repository, e.g. in `~/Keys` (`keytool` comes with
   the JDK; it asks for the keystore's password, which a PKCS12 keystore
   uses for the key as well):

   ```sh
   mkdir -p ~/Keys && chmod 700 ~/Keys
   keytool -genkeypair -v -storetype PKCS12 -keystore ~/Keys/miniphant-release.jks \
       -alias miniphant -keyalg RSA -keysize 4096 -validity 10000 \
       -dname "CN=Miniphant, O=<Name>, C=<country>"
   ```

2. Tell Gradle where it is, in `~/.gradle/gradle.properties` (`chmod 600`
   it), never in the repository's `android/gradle.properties`:

   ```properties
   MPH_ANDROID_KEYSTORE=/Users/<you>/Keys/miniphant-release.jks
   MPH_ANDROID_KEYSTORE_PASSWORD=<password>
   ```

   The same names in the environment take precedence.
   `MPH_ANDROID_KEY_ALIAS` (default `miniphant`) and
   `MPH_ANDROID_KEY_PASSWORD` (default the keystore's password) are needed
   only for a key made otherwise.
3. **Back it up**: the `.jks` and its password, in two places that do not
   fail together (a password manager and an offline drive, say). Note its
   fingerprint, which identifies the key in the backup:
   `keytool -list -v -keystore ~/Keys/miniphant-release.jks | grep SHA256`.
   Losing it means every user uninstalls the app, and its pairings, to get
   the next version.
4. No release-signed APK can replace a debug-signed one. 0.1.7 was the last of
   those.

### GitHub secrets

All optional; each group turns one thing on in `release.yml`. `gh secret
set <name>` asks for the value, so it stays out of the shell's history. The
name of the Mac's certificate is a variable (`gh variable set
MAC_SIGN_IDENTITY`): as a secret it would be blotted out of every log.

| Secret | What it is |
| --- | --- |
| `MAC_CERTIFICATE_P12` | The .p12, base64: `base64 -i ~/Keys/miniphant-mac.p12 \| gh secret set MAC_CERTIFICATE_P12` |
| `MAC_CERTIFICATE_PASSWORD` | The .p12's password. |
| `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | Notarization: the Apple ID, the team ID and the app-specific password. Needs the certificate. |
| `ANDROID_KEYSTORE` | The keystore, base64: `base64 -i ~/Keys/miniphant-release.jks \| gh secret set ANDROID_KEYSTORE` |
| `ANDROID_KEYSTORE_PASSWORD` | Its password. |
| `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | Only for a key with another alias or its own password. |

## What has been tried

On an Apple silicon Mac without any of the owner's keys (December 2026):
`packaging/macos/release.sh` end to end, giving an ad-hoc signed image and
hub archive that `verify-release.sh` passed; `release.sh` refusing an
identity not in the keychain and notarization without an identity; the
APK debug-signed without a key, and release-signed with a throwaway key
given as Gradle properties (`apksigner` showed its certificate, the
version had no suffix); `release-all.sh --dry-run`, `just check` included.
The workflow on GitHub built the files of 0.1.7, the first release it got that
far with. Its last job then refused them for how Linux's `file` names a Mac
program, which `verify-release.sh` knows since, so they were put together,
checked and published from the Mac. Of the files, the arm64 Flatpak and hub ran
together in a Debian 13 container, the APK in an emulator, paired with a hub,
and `install.sh` on a Mac and in that container.

Not yet run: a Developer ID signature and notarization, `release-all.sh`
without `--dry-run` (this Mac lacks `cargo-zigbuild` and `zig`),
`packaging/linux/flatpak-arm64.sh`, and the x86_64 Flatpak of the workflow.
