# Miniphant relay

A Cloudflare Worker with one Durable Object per hub that joins a device to a
hub it cannot reach directly: a Mac at home without a Tailscale address or an
open port, and a phone on the train. The hub connects out to the relay, the
device connects out to the relay, and the relay copies frames between the
two.

What passes through is the device's own TLS session, pinned to the hub's
certificate, exactly as on the direct path. The relay carries ciphertext it
cannot read or change, and it never holds anything that opens a hub: the hub
proves who it is with its certificate's key, and a device is admitted by a
value derived one way from what the hub stores. Run by someone else, a relay
can stop your devices from reaching your hub; it cannot read, change, or act.
The design, what an operator sees and what a hostile relay can and cannot do
are in [docs/relay.md](../docs/relay.md).

The relay keeps no storage and writes no logs. Everything it holds lives in
memory tied to the hub's open WebSocket.

## Try it on this machine

Nothing here needs a Cloudflare account. Wrangler runs the relay in
Cloudflare's local runtime.

```sh
cd relay && npm install
npx wrangler dev --ip 127.0.0.1 --port 8787 --var HUBS:$(mphd relay id)
```

and, in another terminal:

```sh
mphd relay 127.0.0.1:8787     # the running hub registers within a second
mphd relay status
mphd pair phone                # the link now names the relay
```

A relay on this machine (`127.0.0.1`, `localhost`, `[::1]`) is spoken to
without TLS; every other relay with `wss`, checked against the web's root
certificates. The device's session inside is pinned TLS either way.

A device whose link names a relay tries the hub's address first and the
relay 1.5 s later, or at once when the link has no address. `mphd pair`
leaves the address out when the hub listens on loopback only, since no other
device could use it; `--addr host:port` still puts one in.

## Deploy your own

You need a Cloudflare account; the free plan is enough for a personal relay
(docs/relay.md, Costs). These steps have not been run against Cloudflare yet:
they follow Cloudflare's documentation, and the first deployment is part of
the next milestone.

1. Pick the relay's name before pairing anything. It goes into every pairing
   link, and changing it later means pairing every device again. Either the
   `workers.dev` name Cloudflare gives the Worker
   (`miniphant-relay.<your-subdomain>.workers.dev`) or a host name on a
   domain you have on Cloudflare, added as a
   [custom domain](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/)
   of the Worker.
2. List the hubs it serves. On each machine run `mphd relay id`, and put the
   ids in `HUBS` in `wrangler.jsonc`, separated by commas. A relay serves no
   one else: one that served any hub would be found and used by strangers.
3. Deploy:

   ```sh
   cd relay && npm install
   npx wrangler login
   npx wrangler deploy
   ```

4. On each machine: `mphd relay <name>`, then `mphd relay status` until it
   says the hub is registered. If the relay is reached under a name other
   than the one in its URL (behind another proxy), set `RELAY_HOST` to the
   name hubs use; registrations are signed for that name.
5. Pair devices again with `mphd pair <device>`: links made before the relay
   was set do not name it.

To add a hub later, add its id to `HUBS` and deploy again. `mphd relay off`
takes a hub off the relay.

Durable Objects that are busy keep their code for up to an hour after a
deploy (`code_update_strategy`), so deploying does not cut a call shorter
than that.

## Limits

Set in `wrangler.jsonc` under `vars`, per hub:

| Variable | Default | Meaning |
| --- | --- | --- |
| `PIPES` | 8 | Devices connected at once; more get 429. |
| `FRAME` | 1048576 | Largest message in bytes; larger ones close the socket with 4400. |
| `RATE` | 256000 | Bytes a second per device and direction, averaged over 10 s; more closes the device with 4429. A call needs about 100,000. |
| `ADMITTED` | 32 | Devices a hub may admit. |
| `CONNECTS` | 30 | Connection attempts a minute from one IP address. |

Monthly volume and busy-hour limits belong to the hosted service and are not
enforced here.

## Tests

```sh
npm test                    # the Worker in the local runtime, with stand-in hubs
npx tsc --noEmit            # types
node test/e2e/run.mjs       # the real mphd and mph through wrangler dev
```

`test/e2e/run.mjs` builds `mphd` and `mph` from this repository (or takes
them from `MPH_BIN_DIR`), runs two hubs and several devices under a
temporary directory, and goes through the cases of docs/relay.md: the relay
as deployed; a stranger with a made-up secret; another key registering as
the hub; a revoked device; idle until the object leaves memory; and, with
the relay wrapped in `test/e2e/hostile.ts`, a relay that keeps every byte,
flips one bit, or hands the device to another hub. The hub and client side
of the same cases runs in `cargo test -p mphantd --test relay`.
