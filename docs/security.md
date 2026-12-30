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
loopback only, where no other machine gets: the page is at the same port as at the
machine it comes from. On Android, where other apps could go there, it is a proxy with a
password that only the app knows. The ports close with the page, on Android ten minutes
after it was last seen at the latest.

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
  and its cookies stay in the app. Its links to the internet open in your browser.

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
