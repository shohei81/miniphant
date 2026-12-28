# How other machines reach a hub

Your phones and other computers connect to the hub themselves, over TCP.
Miniphant has no server in between, and no account. There are three ways:

| Where the device is | What it takes |
| --- | --- |
| On the same network | Nothing |
| Anywhere else | [Tailscale](#from-anywhere-with-tailscale), on at both ends |
| Wherever it can sign in to the machine with SSH | [SSH](#ssh) |

Where a hub is found, `mphd reach` says on its machine, and in the Mac and
Linux apps Settings › Devices › **Use from anywhere**.

## On the same network

A code to scan, or a link, names the machine's port, up to four of its
addresses and its name on the network, such as `studio.local`. The device tries
them side by side and keeps the one that answers. When the machine gets another
address, connected devices hear of it. One that was away finds it by its name.

The port is 4748. If another program has that one, the hub takes a free one and
keeps it, in `~/.mphant/peer-port`. It is open only while there is a reason: a
device of another machine is paired, a code is open, or the machine is seen
nearby.

Some networks keep their devices apart, as in hotels and on guest Wi-Fi. There,
use Tailscale.

## From anywhere, with Tailscale

[Tailscale](https://tailscale.com) makes a private network between your own
machines, wherever they are. It is a service of another company, with an account
of its own; the plan for personal use is free.

**The apps lead you through it**: Settings › Devices › *Use from anywhere* on the
computer, and *Use … from anywhere* on the machine's page on the phone. Each step
has its button and is ticked once it is done; the last one is your phone coming in
that way, which it tries at home already. By hand it is this:

1. Install it on the hub's machine and on each phone or computer you use
   elsewhere ([downloads](https://tailscale.com/download)). On a server with
   Linux:

   ```sh
   curl -fsSL https://tailscale.com/install.sh | sh
   sudo tailscale up
   ```

2. Sign in to the same account on all of them, and turn it on. It has to be on
   at both ends whenever you connect from elsewhere. A phone has only one VPN on
   at a time.
3. Pair the device as always. The code names the machine's Tailscale address,
   too.

The order does not matter: a device that is connected while Tailscale is turned on
learns the new address within seconds, and one that is not learns it the next time
it connects on the same network, or from a new code.

For a machine that nobody sits at, turn off *key expiry* in Tailscale's list of
machines. Otherwise it drops out of your network after some months, until
somebody signs in there again.

Another VPN works as well, if it gives the hub's machine an address that your
device can connect to.

## SSH

A computer or a phone that can sign in to the machine reaches the hub through
that connection. It needs no code, and the hub opens no port for it.
[install.md](install.md#over-ssh) says how.

## When a firewall is in the way

**macOS**, when its firewall is on, asks once whether `mphd` may accept incoming
connections. **Allow** is right. After *Deny* no other machine gets in, neither
on the network nor over Tailscale; only SSH still leads there. To change the
answer: System Settings › Network › Firewall › Options. `mphd reach` warns when
the firewall blocks `mphd` while a device is paired.

**Linux**: if the machine has a firewall, let TCP port 4748 in, or the one that
`mphd reach` names. With `ufw`: `sudo ufw allow 4748/tcp`.

**The device itself** may have to let Miniphant use the local network: an
iPhone and a Mac ask about it, and newer versions of Android. Without that it
reaches no machine on its own network.

No router needs a rule. Do not forward the port from the internet: the hub does
not answer who comes from there.

## What others can see

Every connection is encrypted with TLS 1.3. The device accepts only the
certificate that its code named, and the hub accepts only a paired device: one
that proves its own key and knows its secret. A login that somebody copied is
worth nothing without that key.

**Somebody on the same network can see**

- that the machine has the port open, and that Miniphant is behind it;
- which addresses talk to it, when, and how much;
- while *Find devices nearby* is on: the machine's name, the version of
  Miniphant, and the fingerprint of its certificate, which is no secret.

**They cannot see** what is typed or shown, the names of your sessions and
devices, or any secret. They cannot come in without a code, and cannot pose as
the hub or as a device. Like anybody on a network, they can disturb it, so that
nothing gets through.

**From the internet** the hub is not to be reached: it closes every connection
that does not come from a network the machine is on, or from a private address.

**Tailscale** knows which machines you have, their addresses, and which of them
talk with each other. Where two cannot reach each other directly, its servers
pass the data on. They cannot read it: it is encrypted by Tailscale, and inside
that by Miniphant.

## `mphd reach`

On the hub's machine:

```console
$ mphd reach
  network     192.168.1.20
  name        studio.local
  Tailscale   100.101.102.103
  port        4748, open while a device of another machine is paired or a code is shown
```

*Tailscale* is `off` when the machine has no address there. If the machine is on
no network, or the firewall of macOS keeps others out, a warning follows with
what to do.

`mphd reach --json` gives the same for scripts:

```json
{"port":4748,"name":"studio.local","ips":["192.168.1.20"],"tailscale":"100.101.102.103","warning":null}
```

`name`, `tailscale` and `warning` can be `null`; a warning has a `problem` and a
`hint`. `mphd doctor` has the same, in its JSON as `reach`.

It looks at this machine only. Whether a device gets through, the device says:
*Check the connection* on the machine's page.
