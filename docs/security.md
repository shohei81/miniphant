# Security

A device that may type into your agents has the equivalent of a shell on that machine:
let in only what you would give one. **Only watch** lets a device read, and not type,
start or end anything.

There is no Miniphant server and no account. Your devices connect to the hubs on your
machines, and nobody in between can read what passes.

## Who gets in

- **Both ends prove who they are.** Every connection is TLS 1.3 to the one certificate
  the device learned when it was let in. In it the device proves a key of its own and
  gives its secret, of which the hub keeps only the SHA-256. A copied login is worth
  nothing without that key, and there is no certificate authority to trust.
- **A code** lets in one device and is good for ten minutes. Until it is used, whoever
  has it can use it, so do not send pictures of it.
- **A computer nearby** is let in when you allow it. The six digits on both screens come
  from both machines' keys and the connection itself, so they differ if somebody stands
  in between. After five requests in ten minutes that you did not allow, no more are
  heard for a while.
- **Your own devices** know each other: one that you called yours is let in by all your
  machines, and can let in others. Each entry is signed by the device that made it, so
  a machine in between can keep one back and cannot make one up.
- **Over SSH** the phone shows the fingerprint of a machine it does not know and asks. If
  that key changes later, it stops and says so until you trust the new one. Computers use
  the `ssh` of the system, with your configuration.

## What is open, and when

For other machines the hub has one TCP port, 4748. It is open only while a device of
another machine is paired, a code is on show, or the app is open and Settings ›
Permissions › *Find devices nearby* is on, which it is not at first. It answers on the
networks your machine is on, not to the internet. [reach.md](reach.md#what-others-can-see)
says what others on such a network can see.

While a page of an agent is on show in the app, this device listens too, on its own
loopback only, where no other machine gets. The ports close with the page. Who can go there
meanwhile:

- **On a Mac and on Linux** your own programs, as at the machine the page comes from.
  Other users of the computer are turned away.
- **On Android** nobody: it is a proxy with a password that only the app knows. It closes ten
  minutes after the page was last seen at the latest.
- **On an iPhone and an iPad** other apps, if they run while Miniphant is in front. The
  system seldom lets them, and tells nobody which app it is that connects. They see what the
  program shows to anybody at the machine; the files of a session need a key, which they do
  not have. The ports close ten minutes after the page was last seen at the latest, and
  nobody gets through them while iOS has Miniphant asleep.
- **A site of the internet** that you have open in a browser on the same device cannot
  read a page, nor ask for anything in its own name. As at the machine itself, it can
  have a picture or a script loaded from there without seeing the answer.

## A lost phone, a device you no longer want

Settings › Devices, its page, **Remove from everywhere**: its connections end, and no
machine that has heard of it lets it in again. A machine that is off hears of it as soon
as one of your devices connects to it. `mphd revoke <name>` does the same for the one
machine you are on. Whoever could sign in to a machine over SSH still can: take that key
out of `~/.ssh/authorized_keys` there.

The phone apps can ask for your face, fingerprint or passcode; notifications then have no
answers on them. They can also leave out what an agent asks.

## What lies where

- `~/.mphant` on a hub's machine and the socket of its terminals can be read by you only.
- The desktop apps keep logins in files only you can read, the phones in the Keychain
  and the Android Keystore. A private SSH key never leaves the phone; a password goes only
  to the machine it is for.
- Of files, a device sees those of a session's folder, without `.git` and what git
  ignores. A device that only watches sees all that your terminals show.
- What programs serve on the loopback of a machine, only a device with control sees: they
  trust whoever is on the machine. Miniphant's own ports are left out.
- A page runs in a web view apart from the app, without a camera, a microphone or a place,
  and its cookies stay in the app, those of each machine by themselves. On Linux, an iPhone
  and an iPad they are gone when the app ends. Its links to the internet open in your browser.
- On Linux WebKit has each page in a sandbox: bubblewrap makes it, in the Flatpak the system
  that runs the app. Where a system allows no sandbox, no page opens in the app.
- **A page can read** the other files of the session's folder, also those git ignores, and
  send them to the internet if whoever wrote it wants that. It cannot read what is hidden,
  such as `.env`, `.git` or `.ssh`, nor anything outside of the folder. When the session
  works in your home folder, it reads only the folder it is in itself. So open HTML files
  you do not know as you would run a program you do not know.

## The agents

They run with your rights and their own permission settings. Miniphant changes none of
them and approves nothing by itself. Before you approve a command, the card has all of
it to read. What you wrote for an agent goes to that agent or to nobody: when it has ended
meanwhile, you get it back, and the shell below it gets nothing.

## Found something?

[Report it in private](https://github.com/shohei81/miniphant/security/advisories/new) on
GitHub: only you and the maintainer see it until there is a fix.

[design.md](design.md#connections) has the protocol behind all of this, and what it
cannot do.
