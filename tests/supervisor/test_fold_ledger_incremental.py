"""U5.2: Supervisor.fold_ledger is incremental, byte-identical to a genesis fold.

The pre-change fold_ledger re-read and re-folded every ledger row on every
call (the serve metrics snapshot calls it per scrape), turning a serve of
T scrapes over a ledger of L rows into O(T x L) reducer steps. The fold now
runs through ledger.fold_cache.IncrementalFold. These tests pin the two
properties that make the change safe: the folded state is byte-identical to
the from-genesis reference fold in every interleaving, and a repeat call
with no appended rows reads only the head row, not the ledger.
"""

from __future__ import annotations

import hashlib
import json
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from pumpgrok.core.risk_budget import RiskBudget, budget_equity_lamports
from pumpgrok.ledger.deposit_reader import position_deposits_by_seq
from pumpgrok.ledger.reducer import dump_state, initial_state, reduce
from pumpgrok.ledger.store import LedgerStore, recreate_ledger_db
from pumpgrok.replay.clock import FixtureClock, format_ts_utc
from pumpgrok.replay.rng import make_rng
from pumpgrok.risk.engine import utc_day
from pumpgrok.supervisor.scheduler.supervisor import ROSTER, Supervisor

START = datetime(2026, 10, 21, 0, 0, 0, tzinfo=UTC).timestamp()
EQUITY = 10_000_000_000


async def _ok(ctx: Any) -> dict[str, Any]:
    return {"ok": True}


def _store(tmp_path: Path) -> LedgerStore:
    path = tmp_path / "ledger.sqlite"
    recreate_ledger_db(path)
    store = LedgerStore(str(path))
    store.set_meta("initial_equity_lamports", str(EQUITY))
    return store


def _supervisor(store: LedgerStore, clock: FixtureClock) -> Supervisor:
    return Supervisor(
        store=store,
        clock=clock,
        rng=make_rng(11),
        cycles=dict.fromkeys(ROSTER, _ok),
    )


def _append(store: LedgerStore, clock: FixtureClock, key: str, type: str, payload: dict) -> None:
    store.append(
        ts_utc=format_ts_utc(clock.now()),
        source="paper",
        correlation_id="desk",
        idempotency_key=key,
        type=type,
        payload=payload,
    )


def _reference_fold(store: LedgerStore, now: float) -> dict[str, Any]:
    """The pre-change fold_ledger algorithm, verbatim: every row, from genesis."""
    events = store.read(since_seq=1, limit=None)
    meta_equity = store.get_meta("initial_equity_lamports")
    initial = int(meta_equity) if meta_equity is not None else budget_equity_lamports(RiskBudget())
    meta_source = store.get_meta("source")
    if meta_source:
        source = meta_source
    elif events:
        source = str(events[0]["source"])
    else:
        source = "paper"
    state = initial_state(source=source, initial_equity_lamports=initial, day_utc=utc_day(now))
    deposits = position_deposits_by_seq(store)
    for event in events:
        state = reduce(state, event, deposits)
    return dump_state(state)


def _hash(state: dict[str, Any]) -> str:
    raw = json.dumps(state, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(raw).hexdigest()


def _fold_hash(supervisor: Supervisor, now: float) -> str:
    return _hash(dump_state(supervisor.fold_ledger(now)))


def test_fold_matches_genesis_fold_after_interleaved_appends(tmp_path: Path) -> None:
    clock = FixtureClock(start=START)
    store = _store(tmp_path)
    try:
        supervisor = _supervisor(store, clock)
        _append(
            store,
            clock,
            "k1",
            "KillSwitchSet",
            {"source": "paper", "origin": "tool", "reason": "drill"},
        )
        _append(
            store,
            clock,
            "k2",
            "BreakerTripped",
            {
                "source": "paper",
                "breaker": "data_stale",
                "metric": "age_s",
                "threshold": "10",
                "cooldown_s": 60,
            },
        )
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
        _append(
            store,
            clock,
            "k3",
            "HaltSet",
            {
                "source": "paper",
                "reason": "manual",
                "detail": "drill",
                "equity_lamports": EQUITY,
                "day_start_equity_lamports": EQUITY,
            },
        )
        _append(
            store,
            clock,
            "k4",
            "BreakerReset",
            {"source": "paper", "breaker": "data_stale", "after_s": 60},
        )
        _append(
            store, clock, "k5", "KillSwitchCleared", {"source": "paper", "cleared_by": "human:test"}
        )
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
        # No appends since: still identical.
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
    finally:
        store.close()


def test_repeat_fold_reads_only_the_head_row(tmp_path: Path) -> None:
    clock = FixtureClock(start=START)
    store = _store(tmp_path)
    try:
        supervisor = _supervisor(store, clock)
        for i in range(20):
            _append(store, clock, f"n{i}", "JournalNote", {"source": "paper", "text": f"note {i}"})
        supervisor.fold_ledger(clock.now())
        read_rows = 0
        real_read = store.read

        def counting_read(**kwargs: Any) -> list[dict[str, Any]]:
            nonlocal read_rows
            rows = real_read(**kwargs)
            read_rows += len(rows)
            return rows

        store.read = counting_read  # type: ignore[method-assign]
        supervisor.fold_ledger(clock.now())
        # The incremental fold re-reads nothing but the one-row head probe
        # fold_ledger uses to resolve the genesis source.
        assert read_rows <= 1
    finally:
        store.close()


def test_day_rollover_restarts_from_genesis(tmp_path: Path) -> None:
    clock = FixtureClock(start=START)
    store = _store(tmp_path)
    try:
        supervisor = _supervisor(store, clock)
        _append(
            store,
            clock,
            "d1",
            "DailyRollover",
            {"source": "paper", "day_utc": "2026-10-21", "day_start_equity_lamports": EQUITY},
        )
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
        clock.advance_to(START + 86400.0)
        _append(
            store,
            clock,
            "d2",
            "DailyRollover",
            {"source": "paper", "day_utc": "2026-10-22", "day_start_equity_lamports": EQUITY - 5},
        )
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
    finally:
        store.close()


def test_genesis_source_change_restarts_from_genesis(tmp_path: Path) -> None:
    clock = FixtureClock(start=START)
    store = _store(tmp_path)
    try:
        supervisor = _supervisor(store, clock)
        _append(
            store,
            clock,
            "s1",
            "HaltSet",
            {
                "source": "paper",
                "reason": "manual",
                "detail": "one",
                "equity_lamports": EQUITY,
                "day_start_equity_lamports": EQUITY,
            },
        )
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
        store.set_meta("source", "replay")
        assert _fold_hash(supervisor, clock.now()) == _hash(_reference_fold(store, clock.now()))
    finally:
        store.close()
