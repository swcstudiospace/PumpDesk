# PumpDesk 2.0: Rust

The core, the local services and the signer (ADR-0005, ADR-0007). Phase 2 is the
layout only: nothing here trades, and the Python desk is unchanged.

| Crate | Holds today |
|---|---|
| `crates/core` | the integer money type; floating point arithmetic is a lint error |
| `crates/services` | an Actix Web server on loopback: `/healthz`, and `/v1/version` behind a bearer token |
| `crates/signer` | a binary that refuses to start (exit 3); it loads no key |

```bash
make rust-check    # format, clippy, tests
make native-audit  # needs `cargo install --locked cargo-audit`
```

The services need `PUMPDESK_CORE_TOKEN` (32 characters or more) and listen on
`PUMPDESK_CORE_PORT`, default 4710. The interface is described in
`crates/services/openapi.yaml`.
