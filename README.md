# Miniphant

Personal assistants and coding agents, on every machine you own, in one place.

Miniphant sits on top of [herdr](https://github.com/herdrdev/herdr). herdr keeps
agent terminals alive; Miniphant adds a hub per machine, named bots with memory
and routines, an approval inbox, and native clients for macOS and Android.

Status: early. The hub publishes one machine's live session list and the CLI
reads it. See [docs/design.md](docs/design.md).

## Build and run

```sh
cargo build
cargo run -p mphantd                       # hub, next to a running herdr server
cargo run -p mphantd -- pair laptop        # prints a token for a new device
cargo run -p mphant -- login <token>       # on that device
cargo run -p mphant -- sessions            # list sessions once
cargo run -p mphant -- sessions --watch    # follow changes
```

Requires herdr 0.9.5 or later.

## Devices

Every connection needs a paired device's token. `mphantd pair <name>` creates
one and prints it once; the hub keeps only its SHA-256. `mphantd devices` lists
paired devices and `mphantd revoke <name>` removes one.

The hub listens on `127.0.0.1:4747`; set `MPHANT_LISTEN` to change it and pass
the address to `mphant login <token> ws://host:port`. The hub speaks plain
WebSocket without TLS, so reach it from other machines only over an encrypted
network such as Tailscale.

## License

Apache-2.0
