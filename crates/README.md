# PumpDesk 2.0: Rust

One Cargo workspace at the repository root, with one lockfile and one pinned
toolchain (`rust-toolchain.toml`). Paper only: nothing here trades or signs.

| Crate | Holds today |
|---|---|
| `pd-core` | risk and hedging maths, checked integer money (interface in `INTERFACE.md`) |
| `pd-engine` | pd-core over JSON lines on stdin and stdout (`PROTOCOL.md`) |
| `pd-ledger` | the hash-chained SQLite ledger and its fold |
| `pd-feed` | read-only feed adapters and the recorder |
| `pd-replay` | dataset loader and deterministic replay |
| `pd-services` | an Actix Web server on loopback: `/healthz`, and `/v1/version` behind a bearer token |
| `pd-signer` | a `desk-signer` binary that refuses to start (exit 3); it loads no key |

```bash
make rust-check    # format, clippy, tests
make native-audit  # needs `cargo install --locked cargo-audit`
```

`pd-services` needs `PUMPDESK_CORE_TOKEN` (32 characters or more) and listens on
`PUMPDESK_CORE_PORT`, default 4710. Its interface is described in
`pd-services/openapi.yaml`.
