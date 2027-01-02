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

from pumpgrok.core.datasource import Freshness, Health, HealthStatus
from pumpgrok.core.errors import DataStale
from pumpgrok.core.risk_budget import RiskBudget
from pumpgrok.ledger.store import LedgerStore
from pumpgrok.strategies.allocation import Allocation
from pumpgrok.strategies.base import Intent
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


def test_build_tape_refuses_records_older_than_the_sources_own_claim() -> None:
    # The source claims a fetch "now" at age 0, but its records are from
    # the corpus epoch: the bridge cross-checks the claim and refuses.
    source = RecordedDataSource(_records([100 * SCALE]), fetched_at=datetime.now(UTC), age_s=0.0)
    with pytest.raises(FeedPaused) as excinfo:
        asyncio.run(build_tape(source, max_age_s=120.0))
    assert "freshness claim" in excinfo.value.cause


def test_build_tape_refuses_future_dated_ticks() -> None:
    records = _records([100 * SCALE])
    fetched = datetime.fromtimestamp(records[0]["ts"], UTC)
    source = RecordedDataSource(records, fetched_at=fetched, age_s=0.0)
    # The tick sits exactly at the claimed fetch moment: allowed. A second
    # record an hour later than the claim is future-dated: refused.
    tape = asyncio.run(build_tape(source, max_age_s=120.0))
    assert len(tape.ticks) == 1
    records[0]["ts"] += 3600.0
    source = RecordedDataSource(records, fetched_at=fetched, age_s=0.0)
    with pytest.raises(FeedPaused) as excinfo:
        asyncio.run(build_tape(source, max_age_s=120.0))
    assert "future-dated" in excinfo.value.cause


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


class _StubStrategy:
    """Emits one cap-sized buy for every fresh mint it sees (F-1 driver)."""

    def __init__(self, size_lamports: int) -> None:
        self._size = size_lamports
        self._fired: set[str] = set()

    @property
    def id(self) -> str:
        return "momentum_breakout"

    def on_tick(self, tick) -> None:
        pass

    def decide(self, context):
        last = context.tape[-1]
        if last.mint in self._fired:
            return None
        self._fired.add(last.mint)
        return Intent(
            strategy_id=self.id,
            side="buy",
            mint=last.mint,
            size_lamports=self._size,
            reason="stub",
        )


def _many_mint_tape(count: int) -> Tape:
    return Tape.from_ticks(
        [
            Tick(
                ts=1_700_000_000.0 + 60.0 * index,
                mint=f"Mint{index:03d}111111111111111111111111111111",
                price_lamports=100 * SCALE,
                buyers=5,
                buy_lamports=10,
                sell_lamports=1,
            )
            for index in range(count)
        ]
    )


def test_session_cash_sufficiency_bounds_aggregate_exposure(tmp_path: Path) -> None:
    # Equity 0.05 SOL; the coded cap is 1,000,000 lamports. The caller's
    # allocation is drawn far past the equity on purpose: the session's
    # own cash check, not the slice, must be what stops the spending.
    store = LedgerStore(str(tmp_path / "ledger.sqlite"))
    budget = _budget(paper_equity_sol=Decimal("0.05"))
    session = PaperSession(store=store, budget=budget)
    cap = 1_000_000
    stub = _StubStrategy(cap)
    allocation = Allocation(
        desk_budget_lamports=60 * cap, slices_lamports={"momentum_breakout": 60 * cap}
    )
    result = session.run(_many_mint_tape(60), {"momentum_breakout": stub}, allocation)
    assert result.fills == 50  # exactly the equity, at one cap-sized buy each
    assert len(result.refusals) == 10
    assert result.final_equity_lamports >= 0
    fills = [row for row in store.read(limit=None) if row["type"] == "FillRecorded"]
    assert len(fills) == 50
    assert store.verify()


def test_evaluation_grades_aggregate_over_budget_run_ineligible() -> None:
    budget = _budget()
    cap = 200_000_000
    stub = _StubStrategy(cap)
    summary = evaluate_strategy(stub, _many_mint_tape(60), budget=budget)
    assert not summary.within_cap
    assert not summary.evidence().eligible


class _EmptySource:
    """A protocol source that answers fresh and healthy — with nothing."""

    name = "empty"
    rate_limit_key = "empty"

    async def fetch(self, request, *, max_age_s):

        return [], Freshness(fetched_at=datetime.now(UTC), age_s=0.0, max_age_s=max_age_s)

    def freshness(self, key):
        return None

    async def health(self):
        return Health(status=HealthStatus.OK, checked_at=datetime.now(UTC), consecutive_failures=0)

    async def aclose(self):
        return None


def test_empty_fetch_is_refused_at_the_bridge() -> None:
    with pytest.raises(DataStale):
        asyncio.run(build_tape(_EmptySource(), max_age_s=120.0))


def test_empty_run_grades_ineligible() -> None:
    summary = evaluate_strategy(_StubStrategy(1_000_000), Tape(ticks=()), budget=_budget())
    assert not summary.within_cap
    assert not summary.evidence().eligible


def test_intent_for_an_unquoted_mint_is_refused(tmp_path: Path) -> None:
    session, store = _session(tmp_path)

    class _CrossMint:
        @property
        def id(self) -> str:
            return "momentum_breakout"

        def on_tick(self, tick) -> None:
            pass

        def decide(self, context):
            return Intent(
                strategy_id=self.id,
                side="buy",
                mint="MintOther11111111111111111111111111111111",
                size_lamports=1_000_000,
                reason="cross-mint",
            )

    allocation = Allocation(
        desk_budget_lamports=session.budget.paper_equity_lamports,
        slices_lamports={"momentum_breakout": session.budget.paper_equity_lamports},
    )
    result = session.run(_tape([100 * SCALE]), {"momentum_breakout": _CrossMint()}, allocation)
    assert result.fills == 0
    assert len(result.refusals) == 1
    assert [row for row in store.read(limit=None) if row["type"] == "FillRecorded"] == []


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
