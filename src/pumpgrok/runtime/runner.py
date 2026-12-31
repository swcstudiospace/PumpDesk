"""Supervised bounded paper runs on the Muse machine (Wave 4, U4.1/U4.2).

One run of the runtime is one bounded paper session, started by an
operator (``systemctl --user start pumpgrok-paper-run``, or this module
directly) and never by anything else: there is no timer, no enablement
and no restart policy anywhere in this surface, so a stopped system
stays stopped — the 2026-12-22 guardian-hook resurrection is the
recorded failure this design is built against.

A run, in order:

1. **Ledger-first reconcile.** The paper ledger in the state directory
   is opened and its hash chain verified before anything else. A chain
   that does not verify is a refused run (exit 2, status FAILED with the
   cause named) — no session is constructed, no strategy resumes on an
   unreconciled ledger.
2. **Tape build.** The recorded corpus named by the configuration is
   served through the frozen Wave 2 DataSource protocol and built into a
   tape by the Wave 3 bridge, gated on the source's own health contract:
   DOWN or stale refuses the run with the cause named.
3. **Bounded session.** The Wave 3 paper session drives the tape under
   the coded risk parameters (the budget's own defaults; this module
   wires no exemption switches and no safety overrides). Bounds from the
   configuration apply on top: at most ``max_steps`` ticks, at most
   ``max_seconds`` of wall time, the state directory capped at
   ``disk_max_bytes`` — a bound breach stops the run at the next tick
   boundary with the cause recorded, loudly, instead of taking the
   shared machine down with it.
4. **Operator stop.** SIGTERM/SIGINT (what ``systemctl stop`` sends)
   sets the stop gate; the session finishes its current tick, the status
   surface records STOPPED with the cause, and the process exits 0. The
   unit's ``Restart=no`` means nothing brings it back.

The runner is the single writer of the status file (see
:mod:`pumpgrok.runtime.status`) and appends one bounded JSONL line per
run to the log directory. Exit codes mirror the desk CLI's documented
codes: 0 ok, 1 configuration or usage, 2 ledger inconsistent.
"""

from __future__ import annotations

import argparse
import asyncio
import contextlib
import json
import os
import signal
import sys
import threading
from collections.abc import Sequence
from dataclasses import dataclass
from types import FrameType
from typing import Any

from pumpgrok.core.datasource import Freshness, Health, HealthStatus
from pumpgrok.core.errors import DataStale
from pumpgrok.core.risk_budget import RiskBudget
from pumpgrok.ledger.stop_state import halt_reason, kill_reason
from pumpgrok.ledger.store import LedgerInconsistent, LedgerStore
from pumpgrok.replay.clock import Clock, WallClock
from pumpgrok.runtime.config import RuntimeConfig, RuntimeConfigError
from pumpgrok.runtime.status import (
    RuntimeState,
    StatusSnapshot,
    collect_report,
    render_text,
    self_resources,
    state_dir_bytes,
    write_snapshot,
)
from pumpgrok.strategies.allocation import Allocation
from pumpgrok.strategies.paper_session import PaperSession, SessionResult
from pumpgrok.strategies.registry import resolve_factory
from pumpgrok.strategies.source_feed import FeedPaused, RecordedDataSource, build_tape
from pumpgrok.strategies.tape import Tape

__all__ = ["EXIT_CONFIG", "EXIT_LEDGER", "EXIT_OK", "RunOutcome", "main", "run_session"]

EXIT_OK = 0
EXIT_CONFIG = 1
EXIT_LEDGER = 2

_LOG_MAX_BYTES = 16 << 20


def _now(clock: Clock) -> str:
    return clock.utc_iso()


@dataclass(frozen=True)
class RunOutcome:
    """One run's terminal fact: exit code, end state, session result."""

    exit_code: int
    state: RuntimeState
    result: SessionResult | None
    cause: str | None


class _StopGate:
    """The run's stop condition: an operator signal or a bound breach."""

    def __init__(self, event: threading.Event) -> None:
        self._event = event
        self.cause: str | None = None

    @property
    def requested(self) -> bool:
        return self._event.is_set()

    def request(self, cause: str) -> None:
        if self.cause is None:
            self.cause = cause
        self._event.set()

    def wait(self, seconds: float) -> bool:
        """Pace one tick; True when a stop landed during the wait."""
        return self._event.wait(seconds)


def _fail(
    config: RuntimeConfig, snap: StatusSnapshot, cause: str, exit_code: int, clock: Clock
) -> RunOutcome:
    snap.state = RuntimeState.FAILED
    snap.failure_cause = cause
    snap.finished_at = _now(clock)
    snap.updated_at = _now(clock)
    snap.resources = self_resources().to_dict()
    # The refusal is returned regardless; the status write is best-effort.
    with contextlib.suppress(OSError):
        write_snapshot(config.status_path, snap)
    _append_run_log(config, snap)
    return RunOutcome(exit_code, RuntimeState.FAILED, None, cause)


def _append_run_log(config: RuntimeConfig, snap: StatusSnapshot) -> None:
    """One bounded JSONL line per run in the log directory."""
    # journald carries the run's stdout; the file log is the second copy.
    with contextlib.suppress(OSError):
        config.log_dir.mkdir(parents=True, exist_ok=True)
        log_path = config.log_dir / "runs.jsonl"
        if log_path.exists() and log_path.stat().st_size > _LOG_MAX_BYTES:
            os.replace(log_path, config.log_dir / "runs.jsonl.1")
        with log_path.open("a") as handle:
            handle.write(json.dumps(snap.to_dict(), sort_keys=True) + "\n")


async def _build(
    source: RecordedDataSource, max_age_s: float
) -> tuple[Health, Freshness | None, Tape]:
    health = await source.health()
    if health.status is HealthStatus.DOWN:
        detail = health.detail or f"{health.consecutive_failures} consecutive failures"
        raise FeedPaused(source.name, f"source DOWN: {detail}")
    tape = await build_tape(source, max_age_s=max_age_s)
    return health, source.freshness(""), tape


def run_session(
    config: RuntimeConfig,
    *,
    stop_event: threading.Event | None = None,
    clock: Clock | None = None,
) -> RunOutcome:
    """Execute one bounded paper run under ``config`` (see module docstring)."""
    clock = clock if clock is not None else WallClock()
    gate = _StopGate(stop_event if stop_event is not None else threading.Event())
    snap = StatusSnapshot(
        state=RuntimeState.STARTING,
        run_id=f"run-{int(clock.now())}-{os.getpid()}",
        pid=os.getpid(),
        strategy_id=config.strategy_id,
        started_at=_now(clock),
        updated_at=_now(clock),
        bounds={
            "memory_max_bytes": config.memory_max_bytes,
            "cpu_quota_percent": config.cpu_quota_percent,
            "disk_max_bytes": config.disk_max_bytes,
            "max_steps": config.max_steps,
            "max_seconds": config.max_seconds,
        },
    )
    try:
        config.validate()
    except RuntimeConfigError as exc:
        return _fail(config, snap, f"configuration: {exc}", EXIT_CONFIG, clock)
    try:
        config.state_dir.mkdir(parents=True, exist_ok=True)
        config.log_dir.mkdir(parents=True, exist_ok=True)
        store = LedgerStore(config.ledger_path)
    except Exception as exc:  # corrupt ledger, unwritable dir, etc. refuse fail-closed
        return _fail(config, snap, f"setup: {exc}", EXIT_CONFIG, clock)
    try:
        return _run_stages(config, store, snap, gate, clock)
    finally:
        with contextlib.suppress(Exception):
            store.close()


def _run_stages(
    config: RuntimeConfig,
    store: LedgerStore,
    snap: StatusSnapshot,
    gate: _StopGate,
    clock: Clock,
) -> RunOutcome:
    """Disk bound first, then reconcile, tape build and the drive itself."""
    if state_dir_bytes(config.state_dir) > config.disk_max_bytes:
        return _fail(
            config,
            snap,
            "bound: state directory is already past its disk cap"
            f" ({config.disk_max_bytes} bytes); refusing to add to it",
            EXIT_CONFIG,
            clock,
        )
    try:
        refused = _reconcile(config, store, snap, clock)
        if refused is not None:
            return refused
        prepared = _prepare_tape(config, snap, clock)
        if isinstance(prepared, RunOutcome):
            return prepared
        return _drive(config, store, snap, gate, prepared, clock=clock)
    except Exception as exc:  # store/write failures must not traceback with STARTING left
        return _fail(config, snap, f"run failed: {exc}", EXIT_CONFIG, clock)


def _reconcile(
    config: RuntimeConfig, store: LedgerStore, snap: StatusSnapshot, clock: Clock
) -> RunOutcome | None:
    """Ledger-first restart reconcile: verify before anything resumes."""
    try:
        store.verify()
    except LedgerInconsistent as exc:
        return _fail(config, snap, f"ledger reconcile failed: {exc}", EXIT_LEDGER, clock)
    snap.ledger_events = store.count()
    held = halt_reason(store.read(limit=None)) or kill_reason(store.read(limit=None))
    if held is not None:
        snap.halted = held
    return None


def _prepare_tape(config: RuntimeConfig, snap: StatusSnapshot, clock: Clock) -> Tape | RunOutcome:
    """Build the run's tape through the frozen protocol, health-gated."""
    if config.tape_records_path is None:
        return _fail(
            config,
            snap,
            "no tape records configured (PUMPGROK_RUNTIME__TAPE_RECORDS)",
            EXIT_CONFIG,
            clock,
        )
    try:
        raw = json.loads(config.tape_records_path.read_text())
    except (OSError, ValueError) as exc:
        return _fail(config, snap, f"tape records unreadable: {exc}", EXIT_CONFIG, clock)
    if not isinstance(raw, list) or not all(isinstance(record, dict) for record in raw):
        return _fail(
            config, snap, "tape records must be a JSON list of tick records", EXIT_CONFIG, clock
        )
    source = RecordedDataSource(raw)
    try:
        health, freshness, tape = asyncio.run(_build(source, config.max_age_s))
    except (FeedPaused, DataStale) as exc:
        return _fail(config, snap, f"tape build refused: {exc}", EXIT_CONFIG, clock)
    snap.sources = [
        {
            "name": source.name,
            "health": health.model_dump(mode="json"),
            "freshness": freshness.model_dump(mode="json") if freshness is not None else None,
        }
    ]
    tape = Tape(ticks=tape.ticks[: config.max_steps])
    snap.steps_total = len(tape.ticks)
    return tape


def _drive(
    config: RuntimeConfig,
    store: LedgerStore,
    snap: StatusSnapshot,
    gate: _StopGate,
    tape: Tape,
    *,
    clock: Clock,
) -> RunOutcome:
    """The bounded paper session itself, under the coded risk parameters."""
    budget = RiskBudget()
    snap.equity_lamports = budget.paper_equity_lamports
    try:
        strategy = resolve_factory(config.strategy_id)(config.params_dict())
    except Exception as exc:  # a registered id that cannot be built is a config fact
        return _fail(config, snap, f"strategy construction failed: {exc}", EXIT_CONFIG, clock)
    allocation = Allocation(
        desk_budget_lamports=budget.paper_equity_lamports,
        slices_lamports={config.strategy_id: budget.paper_equity_lamports},
    )
    session = PaperSession(store=store, budget=budget)
    snap.state = RuntimeState.RUNNING
    snap.updated_at = _now(clock)
    write_snapshot(config.status_path, snap)
    deadline = clock.monotonic() + config.max_seconds

    last_index: int | None = None

    def on_step(index: int) -> bool:
        nonlocal last_index
        last_index = index
        # Ticks before ``index`` are complete; a stop here leaves this
        # count standing, so it is set before the stop checks below.
        snap.steps_done = index
        if gate.requested:
            return True
        if clock.monotonic() >= deadline:
            gate.request("bound: max_seconds exceeded")
            return True
        if (
            index > 0
            and index % 25 == 0
            and state_dir_bytes(config.state_dir) > config.disk_max_bytes
        ):
            gate.request("bound: state directory disk cap exceeded")
            return True
        snap.steps_done = index
        snap.resources = self_resources().to_dict()
        snap.updated_at = _now(clock)
        write_snapshot(config.status_path, snap)
        return config.tick_interval_s > 0 and gate.wait(config.tick_interval_s)

    result = session.run(tape, {config.strategy_id: strategy}, allocation, on_step=on_step)
    if result.halted is not None and last_index is not None and not result.stopped:
        # The halting tick was driven to completion; ``on_step`` had
        # recorded it as in progress, so it counts as done. A halt held
        # before the session drove any tick (``last_index is None``)
        # leaves the count at zero.
        snap.steps_done = last_index + 1
    return _finish(config, store, snap, gate, clock, steps_total=len(tape.ticks), result=result)


def _finish(
    config: RuntimeConfig,
    store: LedgerStore,
    snap: StatusSnapshot,
    gate: _StopGate,
    clock: Clock,
    *,
    steps_total: int,
    result: SessionResult,
) -> RunOutcome:
    """The terminal record: what the session did, and why it stopped."""
    if not result.stopped and result.halted is None:
        snap.steps_done = steps_total
    snap.fills = result.fills
    snap.refusals = len(result.refusals)
    snap.final_equity_lamports = result.final_equity_lamports
    if result.halted is not None:
        snap.halted = result.halted
    if result.stopped:
        snap.stop_cause = gate.cause or "operator stop"
    snap.ledger_events = store.count()
    held_after = halt_reason(store.read(limit=None)) or kill_reason(store.read(limit=None))
    if held_after is not None:
        snap.halted = held_after
    snap.state = RuntimeState.STOPPED
    snap.finished_at = _now(clock)
    snap.updated_at = _now(clock)
    snap.resources = self_resources().to_dict()
    write_snapshot(config.status_path, snap)
    _append_run_log(config, snap)
    return RunOutcome(EXIT_OK, RuntimeState.STOPPED, result, snap.stop_cause or snap.halted)


def main(argv: Sequence[str] | None = None) -> int:
    """``python -m pumpgrok.runtime`` — run one session, or read the surface."""
    parser = argparse.ArgumentParser(
        prog="pumpgrok-runtime",
        description="Supervised bounded paper runtime for the Muse machine (paper only).",
    )
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("run", help="run one bounded paper session")
    status_parser = commands.add_parser("status", help="print the one status surface")
    status_parser.add_argument("--json", action="store_true", help="render as JSON")
    args = parser.parse_args(argv)
    try:
        config = RuntimeConfig.from_env()
    except RuntimeConfigError as exc:
        sys.stderr.write(f"configuration error: {exc}\n")
        return EXIT_CONFIG
    if args.command == "status":
        report = collect_report(config)
        if args.json:
            payload: dict[str, Any] = {
                **report.snapshot.to_dict(),
                "effective_state": str(report.effective_state),
                "process_alive": report.process_alive,
                "state_dir_bytes": report.state_dir_bytes,
                "recorded": report.recorded,
            }
            sys.stdout.write(json.dumps(payload, indent=2, sort_keys=True) + "\n")
        else:
            sys.stdout.write(render_text(report) + "\n")
        return EXIT_OK
    stop_event = threading.Event()

    def _on_signal(signum: int, frame: FrameType | None) -> None:
        stop_event.set()

    signal.signal(signal.SIGTERM, _on_signal)
    signal.signal(signal.SIGINT, _on_signal)
    outcome = run_session(config, stop_event=stop_event)
    summary = {
        "exit_code": outcome.exit_code,
        "state": str(outcome.state),
        "cause": outcome.cause,
    }
    sys.stdout.write(json.dumps(summary, sort_keys=True) + "\n")
    return outcome.exit_code


if __name__ == "__main__":
    raise SystemExit(main())
