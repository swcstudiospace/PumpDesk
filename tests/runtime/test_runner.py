"""Wave 4 — the supervised paper runner: reconcile-first, bounded,
operator-stoppable, and honest about why a run refused or stopped.

U4.1/U4.2 — a run reconciles the ledger before any strategy work
(failed reconcile = no resumption), drives the Wave 3 paper session
inside the configured bounds, and drains at a tick boundary when the
operator stop arrives. U4.3's status file is asserted alongside.
"""

from __future__ import annotations

import json
import sqlite3
import threading
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from pathlib import Path

from pumpgrok.core.risk_budget import RiskBudget
from pumpgrok.ledger.store import LedgerStore
from pumpgrok.runtime.config import RuntimeConfig
from pumpgrok.runtime.runner import EXIT_CONFIG, EXIT_LEDGER, EXIT_OK, run_session
from pumpgrok.runtime.status import RuntimeState, read_snapshot
from pumpgrok.strategies.allocation import Allocation
from pumpgrok.strategies.momentum_breakout import MomentumBreakoutStrategy
from pumpgrok.strategies.paper_session import PaperSession
from pumpgrok.strategies.tape import Tape, Tick

MINT = "So11111111111111111111111111111111111111112"
SCALE = 1_000_000_000
BREAKOUT = [100, 100, 120, 121]


def _records(prices: list[int], *, start_ts: float = 1_700_000_000.0) -> list[dict]:
    return [
        {
            "ts": start_ts + 60.0 * index,
            "mint": MINT,
            "price_lamports": price * SCALE,
            "buyers": 5,
            "buy_lamports": 10,
            "sell_lamports": 1,
        }
        for index, price in enumerate(prices)
    ]


def _config(tmp_path: Path, prices: list[int] | None = BREAKOUT, **overrides) -> RuntimeConfig:
    tape_path = tmp_path / "tape.json"
    if prices is not None:
        tape_path.write_text(json.dumps(_records(prices)))
    base = {
        "state_dir": tmp_path / "state",
        "log_dir": tmp_path / "logs",
        "tape_records_path": tape_path,
        "tick_interval_s": 0.0,
    }
    base.update(overrides)
    return RuntimeConfig(**base)


def test_bounded_run_completes_and_records_status(tmp_path: Path) -> None:
    config = _config(tmp_path, prices=BREAKOUT * 3)
    outcome = run_session(config)
    assert outcome.exit_code == EXIT_OK
    assert outcome.state is RuntimeState.STOPPED
    assert outcome.result is not None
    assert outcome.result.fills >= 1
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.state is RuntimeState.STOPPED
    assert snapshot.steps_done == snapshot.steps_total == 12
    assert snapshot.fills >= 1
    assert snapshot.halted is None
    assert snapshot.sources[0]["health"]["status"] == "ok"
    store = LedgerStore(config.ledger_path)
    try:
        assert store.verify()
        types = [row["type"] for row in store.read(limit=None)]
        assert "FillRecorded" in types
    finally:
        store.close()
    # The bounded run log carries exactly this run's terminal line.
    lines = (config.log_dir / "runs.jsonl").read_text().strip().splitlines()
    assert len(lines) == 1
    assert json.loads(lines[0])["run_id"] == snapshot.run_id


def test_max_steps_bounds_the_tape(tmp_path: Path) -> None:
    config = _config(tmp_path, prices=BREAKOUT * 3, max_steps=3)
    outcome = run_session(config)
    assert outcome.exit_code == EXIT_OK
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.steps_total == 3
    assert snapshot.steps_done == 3


def test_operator_stop_drains_at_a_tick_boundary(tmp_path: Path) -> None:
    config = _config(tmp_path, prices=BREAKOUT * 3)
    stop = threading.Event()
    stop.set()
    outcome = run_session(config, stop_event=stop)
    assert outcome.exit_code == EXIT_OK
    assert outcome.result is not None
    assert outcome.result.stopped is True
    assert outcome.result.fills == 0
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.state is RuntimeState.STOPPED
    assert snapshot.stop_cause == "operator stop"


class _FakeClock:
    """The runner's injected Clock with scripted monotonic readings."""

    def __init__(self, ticks: list[float]) -> None:
        self._ticks = iter(ticks)

    def now(self) -> float:
        return 1_700_000_000.0

    def monotonic(self) -> float:
        return next(self._ticks, 100.0)

    def utc_iso(self) -> str:
        return "2023-11-14T22:13:20.000000Z"

    async def sleep(self, seconds: float) -> None:
        return None

    @asynccontextmanager
    async def timeout(self, seconds: float) -> AsyncIterator[None]:
        yield


def test_deadline_bound_stops_the_run(tmp_path: Path) -> None:
    config = _config(tmp_path, prices=BREAKOUT * 3, max_seconds=10.0)
    outcome = run_session(config, clock=_FakeClock([0.0, 0.0, 100.0]))
    assert outcome.result is not None
    assert outcome.result.stopped is True
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.stop_cause is not None
    assert snapshot.stop_cause.startswith("bound: max_seconds")
    # Stopped at tick 1: tick 0 completed, so one tick is done.
    assert snapshot.steps_done == 1


def test_failed_reconcile_refuses_the_run(tmp_path: Path) -> None:
    config = _config(tmp_path)
    first = run_session(config)
    assert first.exit_code == EXIT_OK
    store = LedgerStore(config.ledger_path)
    rows_before = store.count()
    store.close()
    # Forge a row with a bogus hash (the table itself refuses UPDATEs —
    # append-only triggers): the chain no longer verifies.
    db = sqlite3.connect(str(config.ledger_path))
    db.execute(
        "INSERT INTO events (ts_utc, source, correlation_id, idempotency_key,"
        " type, payload_json, prev_hash, hash) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        (
            "2026-12-31T00:00:00+00:00",
            "paper",
            "forged",
            "w4-test-forged-row",
            "JournalNote",
            "{}",
            "bogus-prev-hash",
            "bogus-hash",
        ),
    )
    db.commit()
    db.close()
    outcome = run_session(config)
    assert outcome.exit_code == EXIT_LEDGER
    assert outcome.state is RuntimeState.FAILED
    assert outcome.cause is not None
    assert "ledger reconcile failed" in outcome.cause
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.state is RuntimeState.FAILED
    store = LedgerStore(config.ledger_path)
    try:
        # Only the forged row was added (by this test); the refused run
        # appended nothing of its own.
        assert store.count() == rows_before + 1
    finally:
        store.close()


def test_latched_halt_refuses_the_session(tmp_path: Path) -> None:
    config = _config(tmp_path)
    store = LedgerStore(config.ledger_path)
    store.append(
        ts_utc="2026-12-31T00:00:00+00:00",
        source="paper",
        correlation_id="operator",
        idempotency_key="w4-test-halt-1",
        type="HaltSet",
        payload={
            "source": "paper",
            "reason": "operator_halt",
            "detail": "operator halt set before the run",
            "equity_lamports": 10_000_000_000,
            "day_start_equity_lamports": 10_000_000_000,
            "set_by": "operator",
        },
    )
    store.close()
    outcome = run_session(config)
    assert outcome.exit_code == EXIT_OK
    assert outcome.result is not None
    assert outcome.result.fills == 0
    assert outcome.result.halted is not None
    assert "operator_halt" in outcome.result.halted
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.halted is not None
    assert "operator_halt" in snapshot.halted
    # Held before any tick: nothing completed.
    assert snapshot.steps_done == 0


def test_daily_loss_halt_counts_the_halting_tick(tmp_path: Path) -> None:
    mints = [
        "MintA1111111111111111111111111111111111111",
        "MintB1111111111111111111111111111111111111",
        "MintC1111111111111111111111111111111111111",
    ]
    records: list[dict] = []
    ts = 1_700_000_000.0
    for prices in ([100, 100, 100], [120, 120, 120], [6, 6, 6]):
        for mint, price in zip(mints, prices, strict=True):
            records.append(
                {
                    "ts": ts,
                    "mint": mint,
                    "price_lamports": price * SCALE,
                    "buyers": 5,
                    "buy_lamports": 10,
                    "sell_lamports": 1,
                }
            )
            ts += 60.0
    tape_path = tmp_path / "tape.json"
    tape_path.write_text(json.dumps(records))
    config = RuntimeConfig(
        state_dir=tmp_path / "state",
        log_dir=tmp_path / "logs",
        tape_records_path=tape_path,
        tick_interval_s=0.0,
        strategy_params=(("breakout_bps", 1000), ("size_lamports", 200_000_000)),
    )
    outcome = run_session(config)
    assert outcome.result is not None
    assert outcome.result.halted == "daily_loss"
    snapshot = read_snapshot(config.status_path)
    assert snapshot is not None
    assert snapshot.steps_total == 9
    # All nine ticks were driven; the last one tripped the halt.
    assert snapshot.steps_done == 9


def test_empty_corpus_is_refused_at_the_tape_build(tmp_path: Path) -> None:
    config = _config(tmp_path, prices=[])
    outcome = run_session(config)
    assert outcome.exit_code == EXIT_CONFIG
    assert outcome.state is RuntimeState.FAILED
    assert outcome.cause is not None
    assert "tape build refused" in outcome.cause


def test_missing_tape_configuration_is_refused(tmp_path: Path) -> None:
    config = RuntimeConfig(
        state_dir=tmp_path / "state",
        log_dir=tmp_path / "logs",
        tape_records_path=None,
        tick_interval_s=0.0,
    )
    outcome = run_session(config)
    assert outcome.exit_code == EXIT_CONFIG
    assert outcome.cause is not None
    assert "no tape records configured" in outcome.cause


def test_paper_session_on_step_stops_cleanly(tmp_path: Path) -> None:
    """The Wave 3 session's stop hook: the runtime's drain mechanism."""
    store = LedgerStore(tmp_path / "ledger.sqlite")
    budget = RiskBudget()
    session = PaperSession(store=store, budget=budget)
    strategy = MomentumBreakoutStrategy({"breakout_bps": 1000})
    allocation = Allocation(
        desk_budget_lamports=budget.paper_equity_lamports,
        slices_lamports={"momentum_breakout": budget.paper_equity_lamports},
    )
    tape = Tape.from_ticks(
        [
            Tick(
                ts=1_700_000_000.0 + 60.0 * index,
                mint=MINT,
                price_lamports=price * SCALE,
                buyers=5,
                buy_lamports=10,
                sell_lamports=1,
            )
            for index, price in enumerate(BREAKOUT)
        ]
    )
    seen: list[int] = []

    def stop_at_first(index: int) -> bool:
        seen.append(index)
        return True

    result = session.run(tape, {"momentum_breakout": strategy}, allocation, on_step=stop_at_first)
    assert result.stopped is True
    assert result.fills == 0
    assert seen == [0]
    store.close()
