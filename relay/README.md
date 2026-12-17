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

A relay you deployed yourself can also serve a hub's MCP endpoint to remote
agents, off by default (Remote MCP, below). That traffic is the exception:
the relay terminates its TLS and can read it.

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
(docs/relay.md, Costs). The relay answers at
`miniphant-relay.<your-subdomain>.workers.dev`, the `workers.dev` name
Cloudflare gives the Worker. It serves only the hubs it lists: one that
served any hub would be found and used by strangers. The hosted relay with
accounts (docs/relay.md, Service) does not exist yet, so this list is how
a relay is closed for now.

1. Log in to Cloudflare once, in this directory:

   ```sh
   cd relay && npm ci
   npx wrangler login
   ```

   A new account is asked once, by the first deploy, to pick its
   `workers.dev` subdomain.
2. On each machine whose hub the relay should serve, run `mphd relay id`.
3. Deploy, with those ids:

   ```sh
   ./deploy.sh <hub id> [<hub id> ...]
   ```

   On a machine with `mphd`, `./deploy.sh` alone serves this machine's hub.
   The script deploys with the ids as `HUBS` (they stay out of
   `wrangler.jsonc`, kept in the git-ignored `.hubs` for the next deploy)
   and prints the relay's host. `./deploy.sh --dry-run <ids>` builds without
   deploying.
4. On each of those machines: `mphd relay <host>` (in the Mac app: Settings ›
   This Mac › Relay › Change), then `mphd relay status` until it says the
   hub is registered. The hub stores the host as a URL names it, in lower
   case and without the default port: `relay.example:443` is kept, and
   signed for, as `relay.example`.
5. Links from `mphd pair <device>` now name the relay. A device paired before
   learns it the next time it connects to the hub at its address, if its app
   is from this version or later; otherwise pair it again.

To add a hub later, run `./deploy.sh` again with every id; without ids it
deploys the last list again. `mphd relay off` takes a hub off the relay.

### Moving to another host

The relay's host is not fixed in the devices. When a hub is pointed at
another relay (`mphd relay <new host>`, or the Mac app's Relay row), it
tells every connected device, through the old relay too, before it leaves
that one, and the apps keep the new host in place of the old in their
stored link. A device that was away during the move still tries the old
host; give it the new one in its settings: in the Mac app the machine's
menu › Relay…, on Android and Linux the machine's Relay in Settings. The
relay is trusted with carrying bytes only, so a wrong or hostile host can
make the hub unreachable and nothing else.

To serve the relay under a domain of your own instead, add it to the
Worker as a
[custom domain](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/)
and move the hubs to it as above. If the relay is reached under a name
other than the one in its URL (behind another proxy), set `RELAY_HOST` to
the name hubs use; registrations are signed for that name, in lower case
and without the default port, as hubs store it.

Durable Objects that are busy keep their code for up to an hour after a
deploy (`code_update_strategy`), so deploying does not cut a call shorter
than that.

## Remote MCP

A remote agent (Grok Bot, for one) can call some of a bot's tools through
your relay, at `https://<relay>/mcp/<hub id>`
([docs/remote-mcp.md](../docs/remote-mcp.md#through-your-relay)). It is off
until you turn it on, and only for a relay you deployed yourself.

**The relay sees MCP in the clear.** It terminates TLS for `/mcp`: every
request and answer, the client's token, the tools called, their arguments
and results pass through it readable, and it could replay a request until
the token is revoked. It still never sees your devices' traffic, which
stays TLS pinned to the hub end to end, and MCP opens no way to device
commands or approvals: a client gets only the tools its token names, and
calls that send, share, post or delete still wait for your approval on
your devices.

- **On:** deploy with `./deploy.sh`, which marks the relay as yours
  (`SELF_DEPLOYED=true`) with your hub in `HUBS`; point the hub at it; then
  `mphd relay mcp on`, which prints the URL. It is refused for a relay that
  did not say, when the hub registered, that it is self-deployed (someone
  else's, or one of yours deployed before this). Make a token per client
  with `mphd mcp token new <client> --bot <bot> --tools <tool,…>`, or
  register a client that signs in with OAuth (ChatGPT) with `mphd mcp oauth
  new <client> --bot <bot> --tools <tool,…> --redirect <uri>`; the relay
  then also serves the hub's OAuth metadata and sign-in pages beside the
  MCP URL.
- **Off:** `mphd relay mcp off`; the relay answers `403` within a second or
  two. Pointing the hub at another relay turns it off too.
- **Revoke one client:** `mphd mcp token revoke <client>`; its next request
  is refused.
- **Check:** `mphd relay mcp status`.

To try it on this machine, start the relay with `--var SELF_DEPLOYED:true`
added to the `wrangler dev` line above; the endpoint is then
`http://127.0.0.1:8787/mcp/<hub id>`.

## Limits

Set in `wrangler.jsonc` under `vars`, per hub:

| Variable | Default | Meaning |
| --- | --- | --- |
| `PIPES` | 8 | Devices connected at once; more get 429. |
| `FRAME` | 1048576 | Largest message in bytes; larger ones close the socket with 4400. |
| `RATE` | 256000 | Bytes a second per device and direction, averaged over 10 s; more closes the device with 4429. A call needs about 100,000. |
| `ADMITTED` | 32 | Devices a hub may admit. |
| `CONNECTS` | 30 | Connection attempts a minute from one IP address. |
| `SELF_DEPLOYED` | empty | `true`: deployed by the owner of the hubs it lists, which lets a hub turn remote MCP on. `deploy.sh` sets it; leave it empty on a relay you run for others. |
| `MCP_RATE` | 60 | MCP requests a minute per client token; more get 429. |
| `MCP_OAUTH_RATE` | 30 | Requests a minute to a hub's OAuth routes (metadata, sign-in pages, token and revocation endpoints), which carry no token to count by; more get 429. At most 4 are answered at once. |
| `MCP_OPEN` | 16 | MCP requests answered at once per hub; more get 429. |
| `MCP_BODY` | 1048576 | Largest MCP request body in bytes; larger ones get 413. |

The MCP counts are kept in memory: a relay idle long enough to leave memory
starts counting afresh.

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
