# The relay

Machines and phones reach each other through
[iroh](https://www.iroh.computer) ([design.md](design.md#connections)). It
connects them directly where it can: on one network, and mostly also between
two homes or from a mobile network. For two things it needs a server that both
ends can reach, the **relay**:

- **To meet.** Two machines behind routers cannot find a direct way before
  they told each other where they are.
- **To pass data on** where no direct way exists, as in networks that let no
  UDP through.

There is nothing to set up. A hub is on a relay only while a device of another
machine is paired, a code is open, or the machine is visible nearby.

## What it sees

It passes on what it cannot read. Inside iroh's own encryption is a second
one, between the device and the hub, whose certificate the device knows from
the code. So a relay does not learn what is typed or shown, the names of
machines and devices, or any secret, and cannot pose as either end.

It does see:

- the public key of each hub and device, always the same one, and which of
  them talk with each other;
- their IP addresses;
- when, and how much passes through it. A direct connection passes nothing
  through it once it is made.

It can also refuse, delay or drop.

## The three choices

In the apps under Settings › Devices › How it is reached, or on the hub's
machine:

| | |
| --- | --- |
| `mphd relay public` | The public relays of n0, who make iroh; the hub takes the nearest. The default. The hub also publishes there, under its key, which relay it is on (`dns.iroh.link`), so that devices find it after it moved. It publishes no address. |
| `mphd relay <url>` | A relay of your own. Nothing is asked of n0. `--token <token>` gives the token it wants, `--token-stdin` reads it from standard input. |
| `mphd relay off` | None. Devices reach the machine where a direct way leads to it, as on the same network or a VPN. |

`mphd relay status` says which is chosen, and whether the hub is connected.

A running hub follows within seconds, and tells the devices that are connected
then. One that is not connected learns of it when it next finds a direct way to
the machine. Where there is none, it has to be paired again.

The relay belongs to the hub, not to the device: a phone uses, for each machine,
the one that machine is on.

## What it costs

As published on 2026-12-26, without tax:

| | A month | Data | Conditions |
| --- | --- | --- | --- |
| [n0's public relays](https://docs.iroh.computer/iroh-services/relays/public) | free | rate-limited | "development and hobby use only", no promise that they are up |
| n0's shared relays, with a token ([Pro](https://www.iroh.computer/pricing)) | $19 | 100 GB, then $0.09 per GB | up to 5 MB/s |
| [One of n0's for you alone](https://www.iroh.computer/pricing) | $218 | 250 GB, then $0.09 per GB | in a region you choose |
| Your own on a small server: [DigitalOcean](https://www.digitalocean.com/pricing/droplets), 512 MB | $4 | 500 GiB | you keep it running |
| The same at [Hetzner](https://www.hetzner.com/cloud/cost-optimized), CAX11 with 4 GB | €5.99 | 20 TB | you keep it running |

Only what finds no direct way counts as data. Miniphant itself costs nothing
with any of them.

From Tokyo through the public relay in Singapore, with direct ways blocked, a
new code was ready after 3.4 s, pairing took 1.3 to 1.7 s, and connecting from
nothing 1.1 to 1.2 s (2026-12-26).

## Your own

`iroh-relay` is one program without a database. The server needs a name in DNS
and three open ports: 443 (TCP) for the relay and its certificate, 80 (TCP)
for telling whether a network is behind a login page, 7842 (UDP) for telling a
machine its address as others see it.

1. Put the program there, from
   [iroh's releases](https://github.com/n0-computer/iroh/releases/tag/v1.7.0).
   Take the version Miniphant uses, 1.7, or a later 1.x.

   ```sh
   curl -fsSL https://github.com/n0-computer/iroh/releases/download/v1.7.0/iroh-relay-v1.7.0-x86_64-unknown-linux-musl.tar.gz |
       sudo tar xz -C /usr/local/bin iroh-relay
   ```

2. Make a token, which keeps everybody else out: `openssl rand -hex 24`. An
   open relay on the internet will be found and used.

3. Write `/etc/iroh-relay.toml`, readable by root only:

   ```toml
   enable_quic_addr_discovery = true
   enable_metrics = false
   access.shared_token = ["<the token>"]

   [tls]
   cert_mode = "LetsEncrypt"
   hostname = "relay.example.org"
   contact = "you@example.org"
   cert_dir = "/var/lib/iroh-relay"
   ```

4. Write `/etc/systemd/system/iroh-relay.service`, then
   `sudo systemctl enable --now iroh-relay`:

   ```ini
   [Unit]
   After=network-online.target
   Wants=network-online.target

   [Service]
   LoadCredential=config:/etc/iroh-relay.toml
   ExecStart=/usr/local/bin/iroh-relay --config-path %d/config
   DynamicUser=yes
   StateDirectory=iroh-relay
   AmbientCapabilities=CAP_NET_BIND_SERVICE
   Restart=on-failure

   [Install]
   WantedBy=multi-user.target
   ```

5. On each machine with a hub: `mphd relay relay.example.org --token <token>`,
   then `mphd relay status`.

Devices get the token with the code that pairs them, and keep it with their
login. Removing a device from a hub does not take the token from it. It can
then still use the relay, and nothing else. To change the token, list both in
`shared_token`, give each hub the new one, and drop the old one once every
device was connected.

`access.allowlist` with the keys of hubs and devices is the stricter way, for
those who keep such a list.
