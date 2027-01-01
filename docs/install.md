# Installing Miniphant

This page takes you from nothing to an agent you can answer from your phone.
It covers which machine gets what, the one-command installer, Homebrew, the
first launch of the unsigned Mac app, and connecting phones and other
computers.

Miniphant is young, and its releases are pre-releases so far:
[say what goes wrong](https://github.com/shohei81/miniphant/issues). If you have
an earlier version, read [upgrading.md](upgrading.md) first.

## Which machine gets what

Miniphant has two parts.

- **The hub** (`mphd`, with the command line `mph`) runs on the machine
  where your coding agents run: it keeps their terminals, which go on when
  the hub is restarted or updated, and what it needs to remember in
  `~/.mphant`. After a restart of the computer it opens your sessions
  [again](terminals.md#after-a-restart). It runs on macOS (Apple silicon) and
  Linux (x86_64, arm64). Install one on every machine you want to work on. The
  agents themselves (Claude Code, Codex, omp and so on) you install and sign in
  to as usual.
- **The apps** are windows onto hubs: the Mac app, the Linux app, the
  Android app and the one for iPhone and iPad. An app can be paired with several hubs. A phone, or a laptop
  you only look from, gets just the app.

The Mac app carries a hub of its own and offers to run it, so on a Mac the
app alone is enough. The Linux app does not: install the hub beside it.

| Machine | Install |
| --- | --- |
| The Mac you code on | The app (it runs the hub), or both with the installer |
| A Linux desktop you code on | The hub and the Flatpak app, with the installer |
| A server or a headless Mac | The hub alone: the installer with `--no-app`, or Homebrew |
| An Android phone | The APK |
| An iPhone or iPad | The app, through [AltStore](#on-an-iphone-or-ipad) |

## On a Mac

Open Terminal and run:

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

It puts Miniphant.app in `/Applications` (in `~/Applications` if you
cannot write to `/Applications`) and `mphd` and `mph` in `~/.local/bin`.
Then open Miniphant. Its first page has all there is to choose, and nothing on
it is required:

- **Keyboard**: the standard one, where `Enter` sends, `Esc` stops the agent and
  letters are always text, or [Vim's](keys.md#vims-keyboard), as in Neovim.
- **Run agents on this Mac**: `Enter` turns it on. The app starts the hub at
  every login from then on. Leave it off on a Mac you only look from.
- **Keep this Mac awake**, in Settings › Devices: while an agent works or waits
  for you, from the start ([more](#a-computer-that-sleeps)).
- **Agents**: which are installed, and whether you are signed in. **Install**
  and **Sign in** run the agent's own command in a terminal over the page.
- **Appearance**: the colours. What you
  set in another terminal, its theme, font and keys for splits, comes over with
  **Import…** ([more](keys.md#importing-from-another-terminal)).
- **Permissions**: notifications, and finding devices nearby.

Then click **Start**, type a folder's name, and press Enter: an agent
starts there. The page opens again from Settings › About › First start.

An app installed this way opens with a double click: macOS asks about
unsigned apps only when they come from a browser download.

Without a terminal, download `Miniphant-<version>.dmg` from the
[latest release](https://github.com/shohei81/miniphant/releases), open
it, drag Miniphant onto Applications, and see
[Opening the app the first time](#opening-the-mac-app-the-first-time).

The app needs Apple silicon and macOS 14 or later.

### With Homebrew

Homebrew 7 loads formulae and casks from other people's taps only once
you trust them, so trust the tap first:

```sh
brew trust --tap shohei81/tap
brew install --cask shohei81/tap/miniphant-app   # the app, with its hub
brew install shohei81/tap/miniphant              # or the hub alone, built from source
brew services start miniphant                    # run that hub at login
```

Homebrew marks the app as downloaded, so it needs the first-launch steps
below.

### Opening the Mac app the first time

The app is not signed by a known developer or notarized, so macOS will not
open a copy that came from a browser or Homebrew with a double click.
Once per installation:

- **macOS 15 and later:** open Miniphant; macOS says it cannot check it, so
  choose Done. Open System Settings › Privacy & Security, scroll to
  Security, choose **Open Anyway** next to "Miniphant was blocked", confirm
  with your password, and choose Open.
- **macOS 14:** Control-click (or right-click) Miniphant in Applications,
  choose **Open**, and choose Open again.

The app does not use the Keychain. Its logins are files that only you can read,
in `~/Library/Application Support/dev.miniphant.Miniphant/access`.

**If you had 0.1.7 or earlier**, whose logins were in the Keychain: this Mac
connects by itself, as a new device. For each other machine choose **Bring its
login over** on its page in Settings › Devices; macOS then asks whether Miniphant
may read it. Or connect to the machine again. After that you may delete the items
"Miniphant login" and "Miniphant device key" in Keychain Access.

## On Linux

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

It puts `mphd` and `mph` in `~/.local/bin` and runs the hub as a systemd
user service. On a desktop it also installs the app, a Flatpak:

- Without `flatpak`, as on a fresh Ubuntu, it shows the command that installs it
  and asks whether to run that. It needs your password; nothing else does. If you
  say no, the command it ends with installs flatpak and then the app.
- The GNOME runtime the app runs on comes from Flathub, the first time only:
  about 700 MB, and 2.5 GB on the disk.

At the end it offers to open the app. Turn on **Run agents on this computer**
there. The same page shows which agents are installed and signed in, and installs
one or signs in to it. Later it is in the menu of your desktop, or `flatpak run
dev.miniphant.Miniphant` opens it. On a server the installer ends with the command
that connects your phone.

What it cannot do, it says:

- Without a systemd user session (a container, some WSL setups) run it with
  `--no-service` and start `mphd` yourself.
- While GitHub does not answer it tries again for half a minute. After that, run it
  again later; [githubstatus.com](https://www.githubstatus.com) says how things are.

The hub starts when you log in. For it, and your sessions, to go on while you
are logged out: `loginctl enable-linger $USER`.

## On Android

**From Google Play, as a tester.** [Join the testers' group](https://groups.google.com/g/miniphant-testers),
then [become a tester](https://play.google.com/apps/testing/dev.miniphant.app) with the same
Google account, and install it from there; the store may take some minutes to show it to
you. Google Play keeps it up to date. Only after 12 people have stayed in the test for 14
days may it be opened to everybody, so this helps, too.

**Or the APK**, without an account. Download it on the phone and open it:
[Miniphant-0.1.20.apk](https://github.com/shohei81/miniphant/releases/download/v0.1.20/Miniphant-0.1.20.apk)
(the [landing page](https://shohei81.github.io/miniphant/#download) has a
QR code for it). Android asks you to allow installing apps from your
browser; allow it for this install. Google Play Protect may add that it has not
seen this app before: choose **Scan app**, then **Install**. It needs Android 8 or
later.

From then on this app follows your machines: when one of them has a newer
Miniphant, it offers that at the top of its home screen. The first time you
tap Update, Android asks whether Miniphant may install apps; allow it, and agree
if Android or Play Protect asks about the update. When it stops on the way, the
card says at which step, and has the button that goes on from there. After that
the app updates by itself while you do not use the phone, over Wi-Fi. That
needs Android 12 or later, and Settings › About switches it off.

**If you have 0.1.10 or earlier**, install the APK by hand once more: the app
updates itself from 0.1.11 on. It installs over the one you have and keeps its
pairings. Only 0.1.7 and earlier were signed with other keys: uninstall those
first, and connect the phone again afterwards.

## On an iPhone or iPad

Miniphant is not in the App Store. It comes through **AltStore**, a free app that
installs others with your own Apple account. An account as everybody has it does; no
paid one is needed. You need a Mac or a Windows computer, a cable for the first time,
and iOS or iPadOS 17 or later. It takes about a quarter of an hour, once.

**1. AltStore.** On the computer, install AltServer and have it put AltStore on the
iPhone or iPad, as AltStore's own page shows for
[a Mac](https://faq.altstore.io/altstore-classic/how-to-install-altstore-macos) and for
[Windows](https://faq.altstore.io/altstore-classic/how-to-install-altstore-windows). It
asks for your Apple account, and sends it to Apple alone. On the iPhone or iPad then

- **trust yourself**: Settings › General › VPN & Device Management, your account,
  **Trust**;
- turn on **Developer Mode**: Settings › Privacy & Security, at the very end. The device
  starts anew and asks once more. Apple wants that of every app that does not come
  from its store.

**2. Miniphant.** On the iPhone or iPad open
[this link](https://shohei81.github.io/miniphant/#iphone) and tap **Add to AltStore**, or
in AltStore open **Sources**, tap `+` and paste

```
https://shohei81.github.io/miniphant/altstore.json
```

Then tap **Free** beside Miniphant. New versions come as updates in AltStore, under
**My Apps**.

**3. Connect it**, as [any phone](#a-phone).

**It runs for 7 days at a time.** That is how long Apple lets an app live that was
signed with a free account. AltStore renews it by itself before that, while the computer
with AltServer is on and in the same network; **Refresh All** under **My Apps** does it
at once. If it did run out, the same button brings it back with everything in it. Apple
allows three such apps on a device, AltStore among them.

**Without AltStore.** [SideStore](https://sidestore.io) takes the same address and renews
apps without a computer. `Miniphant-<version>.ipa` of the
[latest release](https://github.com/shohei81/miniphant/releases) is the app itself, for
any program that installs such files: it is not signed, and that program has to do it.
With Xcode on a Mac you can [build it](../ios/README.md) instead.

This way has not been tried on a device yet:
[say what goes wrong](https://github.com/shohei81/miniphant/issues).

## The installer's options

Pass options after `sh -s --`, e.g.
`curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh -s -- --no-app`,
or set the variable beside each.

| Option | Variable | Default |
| --- | --- | --- |
| `--version v0.1.20` | `MINIPHANT_VERSION` | The latest release, or the newest pre-release while there is no release |
| `--app`, `--no-app` | `MINIPHANT_APP=yes\|no` | Yes on a Mac and on a Linux desktop |
| `--app-dir DIR` | `MINIPHANT_APP_DIR` | `/Applications`, or `~/Applications` |
| `--bin DIR` | `MINIPHANT_BIN` | `~/.local/bin` |
| `--service`, `--no-service` | `MINIPHANT_SERVICE=yes\|no` | Yes on Linux; on a Mac only without the app, which runs the hub itself |

Every download is checked against the release's `SHA256SUMS`, nothing runs
as root unless you let it install flatpak, and running the installer again updates what it installed; running
sessions go on meanwhile. The
service is a launch agent `dev.miniphant.hub` on a Mac (log in
`~/Library/Logs/Miniphant`) and `~/.config/systemd/user/mphd.service` on
Linux. The script is [packaging/install.sh](../packaging/install.sh); read
it before you pipe it into a shell if you like.

## Connecting

The app on a hub's own machine connects to it by itself, when you turn on **Run
agents on this Mac** or **Run agents on this computer** on Linux; for `mph` it takes
`mph login`. Every other device is let in once, with a code or over SSH.

There is no address to type. On the same network a device connects by itself.
To use it from anywhere else, open Settings › Devices › **Use from anywhere** on
the computer: it leads you through [Tailscale](https://tailscale.com/download) on
both. [reach.md](reach.md) says more.

### A phone

1. Have the phone on the same network as the computer, or Tailscale on at both.
2. On the computer, choose **Add a phone** in the sidebar (Space, `m`, `d` with
   Vim's keys), or Settings › Devices › **Add a phone or computer**. It shows a code.
3. Point the phone at it, with its camera or in Miniphant with **Scan**. If the
   phone asks whether Miniphant may use the local network, allow it. For a phone
   without the app, choose **Get the app** first: that code opens the page with it.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="images/connect-dark.webp">
<img src="images/connect-light.webp" width="760" alt="The code to scan, which works once and for 10 minutes, with a choice whether the device may type or only watch, and a button to copy a link for a computer">
</picture>
</p>

(The code in this picture leads to this page's project and lets nobody in.)

The computer says which device has come and asks *Whose is it?* Say **Mine**, and it
is one of [your devices](#your-devices): it gets all your machines, now and later.
Say **Somebody else's**, or nothing, and it has this machine only. (With several
machines the answers are **It is mine** and **Only studio**.) Answer within
ten minutes and leave Miniphant open on the phone meanwhile. A phone with an
earlier version gets the other machines there are now, if you say **Give them**.

**Only watch**, chosen before the scan, lets a device read but not type, start or
end anything. It sees every terminal and conversation, with whatever is shown
there. Of files and changes it sees those of a session's folder, without `.git`
and what git ignores, and none at all when that folder is your home folder or
one above it.

A code lets in one device and works for ten minutes. Until then, whoever scans
it is let in, so do not send pictures of it.

**From a server**, where there is no app:

```sh
mphd pair                 # --read-only for a device that may only watch
```

It shows the code and a link, waits, and says who joined. Such a code brings
that machine only. In a terminal of Miniphant it refuses while a device that may
only watch is paired, since that one would see the code: run it in another
terminal, or with `--read-only`. Over SSH it cannot know who watches the
terminal you sit at, says so, and shows the code after `Enter`.

If the phone can sign in to the machine with SSH, it needs no code: see
[Over SSH](#over-ssh).

**On the phone**, `+` starts a session: choose the folder, and below it the agent,
its model and its effort. They are filled in with what you started there last. An
agent you still have to sign in to or to install has a button for that in the list: tap
it, and its own command runs in a terminal of the machine. What you attach
is copied to `~/.mphant/uploads` there and deleted after a week.

### A computer that sleeps

Nobody reaches a computer that sleeps, and its agents stand still. So Miniphant
keeps it awake while an agent works or waits for your answer, and lets it sleep
otherwise. The screen goes dark as always. Settings › Devices, **Keep this Mac
awake** or **Keep this computer awake**, says what it does now and has three choices;
without an app, `mphd awake` does the same:

| | It is kept awake |
|---|---|
| **While agents work** (`agents`) | while an agent works or waits for you. On battery one that only waits keeps it awake for 30 minutes |
| **When plugged in** (`plugged-in`) | whenever it is plugged in, and else as above. For starting work from the phone |
| **Never** (`never`) | as the system has it |

- **A closed lid** still puts most laptops to sleep: leave it open, or work with a
  screen and power connected.
- **How**: with `caffeinate` on a Mac; on Linux with `gnome-session-inhibit`,
  `kde-inhibit` or `systemd-inhibit`, the first that does it. None asks for a
  password, and all end with the hub. Where none does it, Settings, the hub's log and
  Diagnostics say so: turn off automatic suspend in the system's settings then.
- **A shell does not count**, whatever runs in it.

### Another computer

Choose **Add a machine** in the menu of the computer you sit at (Space, `m`, `a`
with Vim's keys). The list has

- **machines nearby**: on the same network, with Miniphant open. Choose one, and
  both screens show six digits. If they are the same, choose **Allow** on the
  other one, then **Connect** here. For both to reach each other, both have to
  say so: **Allow both ways** there, then **Connect both ways** here. If both are
  yours, choose **It is mine** on both, and all [your devices](#your-devices) have
  both. A machine
  finds others and is found only while Settings › Permissions › **Find devices
  nearby** is on; it is off at first;
- **hosts of `~/.ssh/config`**: signed in to with the `ssh` of your system. When
  it wants a password, or Miniphant is not there yet, a terminal opens for it;
- **Paste a link**: the one that *Copy link for a computer* or `mphd pair` gives.
  Both computers have to be on the same network, or on Tailscale.

For `mph` alone, run `mph login <link>`. `mph help` lists what it does. Agents work
together by it, too: `mph prompt 4 'Review @session:3'` has the agent in session 4
read what session 3 of the same machine changed and said.

### Your devices

Devices that you said are yours know each other. Add a machine on one, say **Give**
when it asks *Give studio to your other devices too?*, and it is on all of them;
add a device to one, and it has all machines. No server and no account is behind
it: they tell each other through the hubs of your machines, so one that was off
hears of it when it connects next.

A device that has machines or devices of its own asks before it joins those of
another, with everything named that either side gets. Each of your devices can type
in the sessions of every machine, and can add and remove others. So say **It is
mine** only of what is.

**A lost device**: Settings › Devices, its page, **Remove from everywhere**. Its
connections end, and no machine that has heard of it lets it in again. One that is
off hears of it as soon as one of your devices connects to it. If it let others in
since, they are listed with the date: turn off those you do not know. What it did
in a terminal before, such as adding an SSH key, is not undone by that, and
whoever can sign in to a machine over SSH still can: take its key out of
`~/.ssh/authorized_keys` there. With a computer you can remove **Its machine, too**.
That takes the machine from all your devices; the hub on it forgets them only once
its own app hears of it.

**A machine** is taken off one device with **Remove from this computer** (**Remove
from this Mac** there), and does not come back there by itself, or off all with
**Remove from all my devices**.
**Leave your other devices** has this computer go its own way.

*studio no longer lets this computer in* says that somebody removed this one there,
and your other devices know nothing of it. Run `mphd distrust` on studio, which
forgets all of your devices there, and add it again. An app of yours that is open on
studio, or connected to it over SSH, brings your devices back by itself right after.
So `mphd distrust` is no way to keep one out: `mphd revoke` is, and **Remove from
all my devices** takes the machine from all.

### The devices you let in

Settings › Devices lists them, yours and others, with the machines whose sessions
you see. Each has a page of its own, where you rename it, take away its access to
one machine, or remove it. On the machine itself, `mphd devices` lists them and
when each was last connected, `mphd rename <name> <new-name>` renames one and `mphd
revoke <name>` removes it. Its connections end at once, with those of the devices
that only it had let in, which the command names. One of your own devices removed
that way stays out of this machine, and keeps the others, until you let it in there
with a new code; **Remove from everywhere** is for a lost one. Taken away by an app
on another device, the login of one of your own devices there comes back by itself.

### When a device does not get through

Run `mphd reach` on the hub's machine, or look at Settings › Devices › How it is
reached: it says where the machine is found, and warns of what is in the way.
`mph doctor` there lists the devices that were refused lately, each with the
reason.

- **On another network** Tailscale has to be on at both ends. `mphd reach` shows
  the machine's address there, or `off`. If you turned it on after the device was
  paired and while that was away, connect it once on the same network, or pair it
  again.
- **On the same network, but one that keeps devices apart**, as guest Wi-Fi often
  does: use another network, or Tailscale.
- **macOS with its firewall on** asks once whether `mphd` may accept incoming
  connections. **Allow** is right. After *Deny* no other machine gets in. To
  change the answer: System Settings › Network › Firewall › Options.
- **A firewall on Linux** has to let in the TCP port that `mphd reach` names,
  4748 as a rule: `sudo ufw allow 4748/tcp`.
- **The local network is not allowed to the app.** macOS, iOS and newer versions
  of Android ask whether Miniphant may use it. Without that the app finds no
  machines nearby and reaches none on its network; Tailscale still works. macOS
  and iOS ask when the app first needs the network, and let nothing through
  before the answer: choose **Allow**, and Miniphant goes on by itself. After
  *Don't Allow* it says so in place of the machine's state, and goes on once you
  allow it. On a Mac: System Settings › Privacy & Security › Local Network. On an
  iPhone: Settings › Privacy & Security › Local Network.
- **"Another machine is asking there, or several did lately"**: after five
  requests within ten minutes that were not allowed, a machine hears no more of
  them for a while. Wait up to ten minutes, or use a code, which still works.
- **"This device has too many connections"**: a device can have 24 to one hub at
  a time. That is many `mph` commands at once; end some.

### Over SSH

SSH needs no code, and no port of the hub. The device signs in to the machine and
reaches the hub through that connection. It has to reach the machine's SSH by
itself.

**From a computer** the apps use the `ssh` of your system, with your
configuration, keys, agent and jump hosts. Choose the host in **Add a machine**.
If `ssh` needs you, for a password or a host key it does not know, it asks in a
terminal, and what you answered there serves for up to twelve hours after its
last use. If the machine's key changed, Miniphant does not connect: see to it
with `ssh` itself.

**From a phone:**

1. The machine has to take SSH connections. On a Mac: System Settings › General
   › Sharing › **Remote Login**. On Debian and Ubuntu:
   `sudo apt install openssh-server`.
2. On the phone, choose **Add a machine**, then **Connect over SSH**, and enter
   the host, the user and how to sign in: with the phone's own key, a key you
   import, or a password. For the phone's own key, run the line the app shows on the
   machine once, or let the app do it with your password.
3. The phone shows the machine's fingerprint the first time. Compare it with
   what the machine itself says, and say yes only if they are the same:

   ```sh
   ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub
   ```

The phone then starts the hub there if it does not run, and gets a login of its
own. Without Miniphant on the machine it can still open a shell.

If the phone later says that the machine's key has changed, and you did not set
the machine up anew, do not connect: something else may be answering in its
place. If you did, compare the fingerprint as above and choose **Trust the new
key**.

The phone keeps the host, the user and the machine's key. Your SSH key or
password lies in the Keychain on an iPhone, and on Android in a file sealed with
a key of the Keystore; neither is synced or moves to another phone. A password
used once to add the phone's key is not kept. Settings › Security lists the
keys, can lock the app, and can keep what agents ask out of notifications.

To end a phone's access, remove it as any device (`mphd revoke <name>`) and
delete its line from `~/.ssh/authorized_keys` on the machine. The line alone is
enough to open a shell.

Where the hub is not installed as a service, the phone starts it by itself: it
runs until the machine is restarted, or until you end it with
`pkill -f 'mphd$'`, which leaves your sessions alone. Its log is
`~/.mphant/hub.log`.

## Checking a machine

`mphd doctor` tells which coding agents the hub can start on this machine and
what is in the way of the others. It looks at

- **the agents**: whether each one's program is found, its version, whether you
  are signed in, and how many models it has and which it uses, as `mph agents`
  lists them;
- **the hub's service**: the installer's launch agent `dev.miniphant.hub`, the
  Mac app's `dev.miniphant.Miniphant.hub`, or the systemd user unit
  `mphd.service`, and the `PATH` it starts the hub with;
- **`zoxide` and `ghq`**, whose folders are proposed for new sessions;
- **the process that holds the terminals**;
- **other machines**: where they find this one, as `mphd reach` says it, and
  whether the firewall of macOS keeps them out.

Each problem comes with how to fix it. `mphd doctor --json` gives the same as
JSON. It only looks, and changes nothing.

`mph doctor` asks the hub that runs instead, from any computer that is logged in
to it with control, and tells what both ends know:

- **this device**: its version and the hub's, which way the connection goes, and
  how long the hub takes to answer;
- **the hub**: how long it runs, its process and memory, the process that holds
  the terminals, and where other machines find it;
- **every connection** to it: the device, which way it comes, since when, and its
  version of Miniphant;
- **every session**: its processes, what its status is made out from, how its
  conversation was found and when that was last written to, and how often the
  agent's text field could not be read, when last, and what stood in its place;
- **the latest troubles**, at most 100: devices that were refused and why,
  connections that broke off, terminals that were lost, conversations that could
  not be read.

It is made to be pasted into an issue. Names of devices, addresses and folders are
in it, your home folder as `~`; prompts, answers, titles of conversations, command
lines and secrets are not. `mph doctor --json` gives the same as JSON.

## Updating and removing

Run the installer again, or `brew upgrade`, to update. The Mac app and the Linux
app also check GitHub once a day and offer a newer release in Settings › About,
which switches that off, too. On Linux **Update** there runs the installer for the
app and the hub, if that is what put them there. An Android phone follows
the machines it is connected to ([above](#on-android)). Sessions go on while the
hub is replaced. Update the hub, the apps and `mph` in any order: from 0.1.9 on
they work with each other, and [upgrading.md](upgrading.md#what-to-update-first)
says what is missing until both ends are new.

After restoring a hub from a backup, connect one of your devices, and run `mphd
revoke` again for those you had shut out there: the hub does not remember them, and
nobody else knows.

If you go back to 0.1.12 and remove a device there, remove it once more after
the next update: 0.1.12 knows nothing of [your devices](#your-devices), and one of
them would come back by itself.

**Before removing**, end your sessions: they run in a process of their own and
would go on without Miniphant.

```sh
mphd terminals stop
```

says how many there are, asks, and ends them all (`--yes` does not ask). None of
them comes back by itself. Then:

- **Mac app:** turning off **Run agents on this Mac** in Settings › Devices
  offers the same, stops the hub and removes its launch agent and programs; then
  move Miniphant to the Bin. Its logins and settings are in
  `~/Library/Application Support/dev.miniphant.Miniphant`.
- **Installer's hub on a Mac:**
  `launchctl bootout gui/$(id -u)/dev.miniphant.hub`, then delete
  `~/Library/LaunchAgents/dev.miniphant.hub.plist` and `~/.local/bin/mphd`
  and `mph`.
- **Homebrew:** `brew services stop miniphant` and `brew uninstall miniphant`.
- **Linux:** `systemctl --user disable --now mphd.service`, delete the unit
  and the two programs, and `flatpak uninstall --user --delete-data
  dev.miniphant.Miniphant`, which takes the app's logins along. If there is a link
  `~/.local/share/applications/dev.miniphant.Miniphant.desktop`, delete it, too: it
  put the app into the menu before your next login.

`~/.mphant` (the hub's identity and your paired devices) and
`~/.config/miniphant` stay until you delete them. The agents' own
conversations are the agents' and are not touched.
