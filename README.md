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
cargo run -p mphant -- sessions            # list sessions once
cargo run -p mphant -- sessions --watch    # follow changes
```

Requires herdr 0.9.5 or later. The hub listens on `127.0.0.1:4747`; set
`MPHANT_LISTEN` on the hub and `MPHANT_HUB` (a `ws://` URL) on the client to
change it. There is no authentication yet, so keep it on loopback.

## License

Apache-2.0
