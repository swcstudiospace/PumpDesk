# PumpDesk 2.0: Elixir and Erlang

An umbrella with two applications and one release each (ADR-0006, ADR-0008).
Phase 2 is the layout only: nothing here trades, and the Python desk is
unchanged.

| Application | Runs | Holds today |
|---|---|---|
| `apps/desk` | on the user's machine | the supervision tree and `pumpdesk_halt_latch`, an Erlang state machine that starts halted and cannot be cleared yet |
| `apps/hub` | hosted | a Phoenix LiveView page per subdomain, `/healthz`, host-only cookies; no accounts yet |

```bash
make elixir-check   # dependencies, format, compile without warnings, tests
make native-audit   # also runs the Hex audits
cd elixir && mix run --no-halt   # hub on http://<name>.desk.localhost:4700
```

Toolchain versions are pinned in `.tool-versions`. The hub listens on loopback,
behind a TLS proxy in production, and reads `PUMPDESK_BASE_HOST`,
`PUMPDESK_HUB_PORT` and, in production, `SECRET_KEY_BASE`.
