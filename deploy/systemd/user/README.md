# Muse-machine paper runtime — systemd user units (Wave 4, U4.1)

The runtime for supervised, bounded, operator-started **paper** runs of
the pumpgrok strategy stack on the Muse machine (this VM, ~1.5 shared
vCPU, ~8 GiB per the Wave 1 census). It runs the Wave 3 paper session
over a recorded corpus; the live execution path is not part of this
surface and is never started by it.

## Posture: stopped stays stopped

The recorded failure this design is built against: during the
2026-12-22 takedown, a guardian hook resurrected the stopped live-serve
once mid-takedown. This runtime has no resurrection path:

- the unit has **no `[Install]` section** — it cannot be enabled, so
  nothing starts it at boot or login;
- **`Restart=no`** — a finished, failed or stopped run is never
  restarted by systemd;
- there is **no timer and no watcher** for this runtime;
- restarts happen only inside a running session's own component policy,
  never at the supervision layer.

An operator starts a run; an operator stops it; a stopped system stays
stopped until an operator starts it again.

## Layout

| Path | What |
|---|---|
| `~/pumpgrok-runtime/` | the deployment checkout of merged `main`, with its own venv (`.venv`) |
| `~/.config/systemd/user/pumpgrok-paper-run.service` | the installed unit |
| `~/.local/state/pumpgrok-paper/` | state: `paper-ledger.sqlite`, `status.json`, `tape-records.json` |
| `~/.local/state/pumpgrok-paper/logs/` (or `%L/pumpgrok-paper`) | one bounded JSONL line per run (`runs.jsonl`, rotated at 16 MiB) |

Bounds (configuration, `pumpgrok.runtime.config`, mirrored in the unit):
500 steps and 900 seconds per run, CPU quota 100%, memory high 768 MiB /
max 1 GiB, state directory capped at 512 MiB. A bound breach stops the
run at the next tick boundary with the cause recorded on the status
surface. Before any strategy work, the runner reconciles the paper
ledger (hash-chain verify); a ledger that does not verify refuses the
run — failed reconcile means no resumption.

## Install

```sh
cd ~/pumpgrok-runtime          # a checkout of merged main, venv built
uv sync                         # or the checkout's documented install
cp deploy/systemd/user/pumpgrok-paper-run.service ~/.config/systemd/user/
systemctl --user daemon-reload
```

Provide the recorded corpus the run will drive, as a JSON list of tick
records (`ts`, `mint`, `price_lamports`, optional flow fields — the
Wave 3 tape shape):

```sh
cp /path/to/tape-records.json ~/.local/state/pumpgrok-paper/tape-records.json
```

## Operate

```sh
systemctl --user start pumpgrok-paper-run     # one bounded paper run
~/pumpgrok-runtime/.venv/bin/python -m pumpgrok.runtime status
systemctl --user status pumpgrok-paper-run
journalctl --user -u pumpgrok-paper-run --since "<run start>"
systemctl --user stop pumpgrok-paper-run      # drains at the next tick; stays stopped
```

The status surface answers, in one place: the runtime state (STOPPED /
STARTING / RUNNING / DEGRADED / STOPPING / FAILED), the paper-active
strategy, steps and fills, per-source health and freshness in the frozen
Wave 2 protocol shapes, the last halt and its cause, and measured
resource usage against the configured bounds.

## Proof

The wave's proof is a scripted start–run–stop cycle on this machine:
start the unit, read the status surface while the run is live, let one
run complete inside its bounds, stop a second run mid-flight, then sweep
(`systemctl --user status`, `pgrep -af pumpgrok.runtime`) and verify
nothing is left running and nothing resurrects.
