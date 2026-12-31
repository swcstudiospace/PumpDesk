"""Wave 3 strategy infrastructure: source-fed tapes, evaluation, paper sessions.

U3.1 — a tape builds only from a healthy, fresh DataSource; DOWN and stale
sources refuse with the cause named, and an empty source raises DataStale.
U3.2 — a registered strategy evaluated over a recorded corpus produces
promotion evidence graded against the coded size cap.
U3.3 — a paper session executes intents as ledgered paper fills under the
coded parameters (2 percent sizing, capped daily-loss halt), refuses a
budget carrying either paper exemption override, and latches its halt
through the ledger so the next session refuses to run.
"""

from __future__ import annotations

import asyncio
from datetime import UTC, datetime
from decimal import Decimal
from pathlib import Path

import pytest

from pumpgrok.core.datasource import HealthStatus
from pumpgrok.core.errors import DataStale
from pumpgrok.core.risk_budget import RiskBudget
from pumpgrok.ledger.store import LedgerStore
from pumpgrok.strategies.allocation import Allocation
from pumpgrok.strategies.momentum_breakout import MomentumBreakoutStrategy
from pumpgrok.strategies.paper_session import (
    ExemptionRefused,
    PaperSession,
    evaluate_strategy,
    require_exemption_free_budget,
)
from pumpgrok.strategies.source_feed import FeedPaused, RecordedDataSource, build_tape
from pumpgrok.strategies.tape import Tape, Tick

MINT = "So11111111111111111111111111111111111111112"
SCALE = 1_000_000_000  # PRICE_SCALE: lamports per base unit, scaled spot


def _records(prices: list[int], *, start_ts: float = 1_700_000_000.0) -> list[dict]:
    return [
        {
            "ts": start_ts + 60.0 * index,
            "mint": MINT,
            "price_lamports": price,
            "buyers": 5,
            "buy_lamports": 10,
            "sell_lamports": 1,
        }
        for index, price in enumerate(prices)
    ]


def _tape(prices: list[int], *, start_ts: float = 1_700_000_000.0) -> Tape:
    return Tape.from_ticks(
        [
            Tick(
                ts=start_ts + 60.0 * index,
                mint=MINT,
                price_lamports=price,
                buyers=5,
                buy_lamports=10,
                sell_lamports=1,
            )
            for index, price in enumerate(prices)
        ]
    )


def _budget(**overrides) -> RiskBudget:
    return RiskBudget(**overrides)


# -- U3.1: the source-fed tape bridge --------------------------------------


def test_build_tape_from_healthy_recorded_source() -> None:
    source = RecordedDataSource(_records([100 * SCALE, 110 * SCALE]))
    tape = asyncio.run(build_tape(source, max_age_s=120.0))
    assert [tick.price_lamports for tick in tape.ticks] == [100 * SCALE, 110 * SCALE]


def test_build_tape_refuses_down_source_with_cause() -> None:
    source = RecordedDataSource(
        _records([100 * SCALE]),
        health_status=HealthStatus.DOWN,
        health_detail="upstream 530",
        consecutive_failures=3,
    )
    with pytest.raises(FeedPaused) as excinfo:
        asyncio.run(build_tape(source, max_age_s=120.0))
    assert "530" in excinfo.value.cause


def test_build_tape_refuses_stale_fetch() -> None:
    source = RecordedDataSource(_records([100 * SCALE]), age_s=900.0)
    with pytest.raises(FeedPaused) as excinfo:
        asyncio.run(build_tape(source, max_age_s=120.0))
    assert "stale" in excinfo.value.cause


def test_empty_recorded_source_raises_data_stale() -> None:
    source = RecordedDataSource([])
    with pytest.raises(DataStale):
        asyncio.run(build_tape(source, max_age_s=120.0))


# -- U3.3 (construction): no exemption switches on the strategy path --------


def test_budget_with_paper_exemption_is_refused() -> None:
    budget = _budget(paper_daily_loss_halt_fraction=Decimal("0.5"))
    with pytest.raises(ExemptionRefused):
        require_exemption_free_budget(budget)
    budget = _budget(paper_drawdown_halt_fraction=Decimal("0.9"))
    with pytest.raises(ExemptionRefused):
        require_exemption_free_budget(budget)


def test_session_construction_refuses_exemption_budget(tmp_path: Path) -> None:
    store = LedgerStore(str(tmp_path / "ledger.sqlite"))
    with pytest.raises(ExemptionRefused):
        PaperSession(store=store, budget=_budget(paper_daily_loss_halt_fraction=Decimal("0.5")))


# -- U3.2: scripted evaluation over the recorded corpus ----------------------

_BREAKOUT_PRICES = [100 * SCALE, 100 * SCALE, 120 * SCALE, 121 * SCALE]


def test_evaluation_grades_run_against_size_cap() -> None:
    tape = asyncio.run(build_tape(RecordedDataSource(_records(_BREAKOUT_PRICES)), max_age_s=120.0))
    strategy = MomentumBreakoutStrategy({"breakout_bps": 1000})
    summary = evaluate_strategy(strategy, tape, budget=_budget(), params={"breakout_bps": 1000})
    assert summary.intents, "the breakout corpus must produce at least one intent"
    assert summary.within_cap
    evidence = summary.evidence()
    assert evidence.eligible
    assert evidence.metrics["max_size_lamports"] <= summary.size_cap_lamports
    # The cap is the coded 2 percent of the 10 SOL paper equity.
    assert summary.size_cap_lamports == 200_000_000


# -- U3.3: the paper session ---------------------------------------------------


def _session(tmp_path: Path, **budget_overrides) -> tuple[PaperSession, LedgerStore]:
    store = LedgerStore(str(tmp_path / "ledger.sqlite"))
    return PaperSession(store=store, budget=_budget(**budget_overrides)), store


def _run_breakout(session: PaperSession, tape: Tape):
    strategy = MomentumBreakoutStrategy({"breakout_bps": 1000})
    allocation = Allocation(
        desk_budget_lamports=session.budget.paper_equity_lamports,
        slices_lamports={"momentum_breakout": session.budget.paper_equity_lamports},
    )
    return session.run(tape, {"momentum_breakout": strategy}, allocation)


def test_paper_session_executes_fills_on_the_ledger(tmp_path: Path) -> None:
    session, store = _session(tmp_path)
    result = _run_breakout(session, _tape(_BREAKOUT_PRICES))
    assert result.halted is None
    assert result.fills >= 1
    types = [row["type"] for row in store.read(limit=None)]
    assert "FillRecorded" in types
    assert "PositionOpened" in types
    assert store.verify()


def test_paper_session_trips_daily_loss_halt_and_latches(tmp_path: Path) -> None:
    session, store = _session(tmp_path)
    # Three mints, each bought at the full coded cap (2 percent of equity)
    # on its breakout, then a 95 percent collapse across all three: the
    # aggregated day loss crosses the capped 5 percent halt fraction.
    cap = 200_000_000
    strategy = MomentumBreakoutStrategy({"breakout_bps": 1000, "size_lamports": cap})
    mints = [
        "MintA1111111111111111111111111111111111111",
        "MintB1111111111111111111111111111111111111",
        "MintC1111111111111111111111111111111111111",
    ]
    ticks: list[Tick] = []
    ts = 1_700_000_000.0
    for mint in mints:
        ticks.append(
            Tick(
                ts=ts,
                mint=mint,
                price_lamports=100 * SCALE,
                buyers=5,
                buy_lamports=10,
                sell_lamports=1,
            )
        )
        ts += 60.0
    for mint in mints:
        ticks.append(
            Tick(
                ts=ts,
                mint=mint,
                price_lamports=120 * SCALE,
                buyers=5,
                buy_lamports=10,
                sell_lamports=1,
            )
        )
        ts += 60.0
    for mint in mints:
        ticks.append(
            Tick(
                ts=ts,
                mint=mint,
                price_lamports=6 * SCALE,
                buyers=5,
                buy_lamports=10,
                sell_lamports=1,
            )
        )
        ts += 60.0
    allocation = Allocation(
        desk_budget_lamports=session.budget.paper_equity_lamports,
        slices_lamports={"momentum_breakout": session.budget.paper_equity_lamports},
    )
    result = session.run(Tape.from_ticks(ticks), {"momentum_breakout": strategy}, allocation)
    assert result.fills == 3
    assert result.halted == "daily_loss"
    types = [row["type"] for row in store.read(limit=None)]
    assert "HaltSet" in types
    # Latched: a fresh session over the same ledger refuses to run at all.
    session2, _ = _session(tmp_path)
    result2 = _run_breakout(session2, _tape(_BREAKOUT_PRICES))
    assert result2.halted is not None and "halt" in result2.halted
    assert result2.fills == 0


def test_session_refuses_when_kill_switch_already_set(tmp_path: Path) -> None:
    session, store = _session(tmp_path)
    store.append(
        ts_utc=datetime.now(UTC).isoformat(),
        source="manual",
        correlation_id="test",
        idempotency_key="w3-test-kill-1",
        type="KillSwitchSet",
        payload={"source": "manual", "origin": "tool", "reason": "operator stop", "set_by": "test"},
    )
    result = _run_breakout(session, _tape(_BREAKOUT_PRICES))
    assert result.halted is not None and "kill" in result.halted
    assert result.fills == 0
