# pd_fleet operator guide

The PumpDesk paper bot fleet (`apps/pd_fleet/`, Elixir/OTP) and the
self-learning loop judge (`crates/pd-eval/`). Paper only: bots emit
order intents, and only pd-core — driven through the pd-engine line
protocol (`pd-core-iface/1`) — can turn an intent into a paper fill.
Bots hold no credentials of any kind, and the application has no
module, config key or dependency for live orders, wallets or
signing; `PdFleet.NoLivePath` checks that at test time (U4.4).

## Starting and stopping

The fleet is operator-started. There is no watcher, no guardian and
no auto-restarting service unit: supervision restarts bots only
inside a running session, under the bounded policy below.

Interactive:

```sh
cd apps/pd_fleet
mix run --no-halt
```

From an Elixir shell or a release console, the entry points are
`PdFleet.Operator.start_fleet/0`, `PdFleet.Operator.start_bot/2`,
and `PdFleet.Operator.stop_fleet/0`. Fleet state is read through
`PdFleet.OperatorSurface.status/0`.

If a systemd user unit is wanted, use the old desk's shape —
operator-started, no restart, no install section — so nothing can
resurrect the fleet unattended (PRD risk R-3):

```ini
[Unit]
Description=PumpDesk paper fleet (operator-started)
After=network.target

[Service]
Type=simple
WorkingDirectory=/path/to/apps/pd_fleet
ExecStart=/usr/bin/mix run --no-halt
Restart=no
```

Note the absence of an `[Install]` section: the unit is never
enabled, only started by hand.

Set the engine_command config key to the pd-engine binary path to drive the real line-protocol engine: when a command is configured the engine adapter defaults to PdFleet.Engine.Port (an explicit engine_adapter setting still wins). With no command configured, the default is the in-process stub adapter that mirrors the protocol replies for tests. Note (W5): before the U5.1 fix, PdFleet.Halts.inputs/2 sent halt_reason as nil, which the stub tolerated but the real engine rejects with invalid_params, so every bot reconciled inert under the Port adapter; the inputs now carry an empty string, covered by a regression test in kill_switch_test.exs.

## Supervision and reconcile-before-action

`PdFleet.BotSupervisor` runs one DynamicSupervisor child per bot.
A bot that crashes is restarted; a bot that crashes 3 times in 60
seconds is suspended, flagged with a `BotSuspended` ledger event,
and not restarted again.

After any restart a bot reconciles before it may act: it folds the
ledger, rebuilds its paper positions, asks the engine to evaluate
halts, and only then accepts intents. A bot that cannot reconcile,
or whose halt verdict is a halt, stays inert and records why
(`BotInert` ledger event). The drills in
`apps/pd_fleet/test/drills_test.exs` cover a bot killed
mid-position and an application restart.

## Kill switch

One operator action latches the whole fleet:

```elixir
PdFleet.KillSwitch.latch("reason", "operator-name")
```

While latched, every bot refuses new intents. Clearing is a
recorded human approval flow, ported from the old desk's
`risk/killswitch.py`:

1. A human grants a one-time approval:
   `{:ok, id} = PdFleet.KillSwitch.grant_clear_approval("operator-name")`
2. A human clears with that approval:
   `PdFleet.KillSwitch.clear(id, "operator-name")`

The clear appends a `KillSwitchCleared` ledger event and consumes
the approval; a seat-shaped clearer id (`bot-0N-...`) is refused,
and a consumed or unknown approval is refused. Daily-loss halts
self-clear at UTC rollover; human halts and the kill latch persist
until cleared.

## Feed degradation

`PdFleet.FeedHealth` degrades a mint to `NoNewPositions` when its
feed is corrupt (non-positive price), stale (a mark older than the
120 s DataStale silence parameter), missing (3 recorded misses), or
contradictory across sources (a price divergence above the 5% band
documented in the module). Degradation and recovery are ledger
events (`FeedDegraded`, `NoNewPositions`, `FeedRecovered`), and the
degraded set is visible in `PdFleet.OperatorSurface.status/0`.
Existing positions keep being managed under pd-core rules: sells
and closes are not gated by degradation.

## Self-learning loop

`PdFleet.Loop` orchestrates candidates through the PRD section 5
lifecycle (candidate, evaluating, paper-deployed, retired), and
`crates/pd-eval` judges promotions under `promotion-rule/1`: a win
on two independent recorded datasets, disjoint from the candidate's
generation set, beating the incumbent on net PnL with the inherited
floors (profit factor at least 1.2, drawdown at most 0.15, at
least 50 closed trades per dataset), including the degraded-input
hostile run. Every transition records its evidence (dataset ids,
scorecard hash, rule version) as a ledger event.

The loop may generate, evaluate, promote within the rule, and
retire. It cannot write safety parameters, position limits, its own
promotion rule, or halt/breaker configuration; a candidate
definition carrying such a parameter is refused at submission.

Frozen promotion, by design: only one real recorded dataset exists
today (PRD R-7), so the two-dataset rule keeps real promotions
frozen until a second independent dataset is recorded. That is the
rule working, not a fault. An operator evidence freeze
(`PdFleet.Loop.freeze_promotions(true)`) additionally blocks
promotions while leaving safety retirements open, and a retirement
spike pauses the loop with an operator alert event.
