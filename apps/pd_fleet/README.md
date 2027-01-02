# pd_fleet — PumpDesk paper bot fleet

Elixir/OTP application (Wave 4, U4.1). Bots are strategy executors
over the frozen pd-core interface (`pd-core-iface/1`): a bot emits
order intents, and only pd-core — driven through the pd-engine line
protocol — can turn an intent into a paper fill. Bots hold no
credentials of any kind.

Key modules:

- `PdFleet.BotSupervisor` — one supervision tree per bot, bounded
  restart intensity; a crash-looping bot is suspended and flagged.
- `PdFleet.Bot` — reconcile-before-action: after any restart a bot
  folds the ledger, reconciles its paper positions and passes the
  engine's `evaluate_halts` before it may emit another intent.
- `PdFleet.KillSwitch` — fleet-wide latch; clearing consumes a
  one-time recorded human approval.
- `PdFleet.Engine` — the pd-engine boundary (`Port` adapter for the
  binary, `Stub` adapter mirroring protocol semantics for tests).
- `PdFleet.Operator` — the operator-started entry point. The fleet
  ships no auto-restarting service unit and no external watcher.

Run the tests (drills included) with `mix test`.
