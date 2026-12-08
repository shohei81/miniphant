# Miniphant

Personal assistants and coding agents, on every machine you own, in one place.

Miniphant sits on top of [herdr](https://github.com/herdrdev/herdr). herdr keeps
agent terminals alive; Miniphant adds a hub per machine, named bots with memory
and routines, an approval inbox, and native clients for macOS and Android.

Status: early. The hub serves one machine's sessions to paired devices, and the
CLI can watch them, read their terminals, and answer them. See
[docs/design.md](docs/design.md).

## Build and run

```sh
cargo build
cargo run -p mphantd                       # hub, next to a running herdr server
cargo run -p mphantd -- pair laptop        # prints a pairing code for a new device
cargo run -p mphant -- login <code>        # on that device
cargo run -p mphant -- sessions --watch    # follow sessions
cargo run -p mphant -- inbox               # sessions waiting for an answer
cargo run -p mphant -- keys w1:p2 1 enter  # answer one
cargo run -p mphant -- prompt w1:p2 run the tests
```

Requires herdr 0.9.5 or later. `cargo test` runs the hub against a scripted
herdr.

## Security

- **Encryption**: every connection is TLS 1.3. The hub creates a self-signed
  certificate on first use.
- **Pinning**: a pairing code carries the SHA-256 of that certificate, and the
  client accepts no other. There is no certificate authority to trust or to
  compromise.
- **Devices**: `mphantd pair <name>` prints a pairing code once. The hub keeps
  only the SHA-256 of its secret. `mphantd devices` lists devices and
  `mphantd revoke <name>` removes one and closes its open connections within a
  second.
- **Least privilege**: `mphantd pair <name> --read-only` creates a device that
  can watch and read but not send prompts or keys.
- **Files**: the hub's directory (`~/.mphant`, or `$MPHANT_HOME`) and the
  client's saved code are readable by their owner only.

A device with control access can type into your agents, which is equivalent to
shell access on the hub's machine. Treat pairing codes like SSH keys.

The hub listens on `127.0.0.1:4747`. To reach it from other devices, set
`MPHANT_LISTEN` (for example to a Tailscale address) and pass that address to
`mphant login <code> host:port`.

## License

Apache-2.0
