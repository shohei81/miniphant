# Miniphant

Personal assistants and coding agents, on every machine you own, in one place.

Miniphant sits on top of [herdr](https://github.com/herdrdev/herdr). herdr keeps
agent terminals alive; Miniphant adds a hub per machine, named bots with memory
and routines, an approval inbox, and native clients for macOS and Android.

Status: early. Only `mphant sessions` exists. See [docs/design.md](docs/design.md).

## Build

```sh
cargo build
cargo run -p mphant -- sessions
```

Requires a running herdr server (0.9.5 or later).

## License

Apache-2.0
