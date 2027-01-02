"""Strategy paper sessions: evaluation wiring and exemption-free paper execution.

Wave 3 units U3.2 and U3.3. Two compositions live here:

* :func:`evaluate_strategy` — the evaluation wiring. A registered strategy
  is driven over a tape by the one runtime (STR-03) and the run is graded
  into a promotion :class:`~pumpgrok.promotion.evaluator.EvidenceView`:
  every emitted intent is checked against the coded size cap, and the
  evidence is eligible only when the run stayed inside it.

* :class:`PaperSession` — the paper execution path for strategy intents.
  Intents flow to ledger-recorded paper fills under the coded risk
  parameters, and fills, halts and refusals flow back as ledger events.

The coded parameters are the recorded ones, wired as code, with NO paper
exemption switches on this path: the per-trade size cap is the budget's
``max_trade_fraction`` (0.02 of equity, the 2 percent rule) applied exactly
as the risk engine's own step applies it, and the daily-loss halt is the
budget's capped ``daily_loss_halt_fraction`` (INV-C-06, at most 0.05). A
budget carrying either paper-only exemption override
(``paper_daily_loss_halt_fraction`` / ``paper_drawdown_halt_fraction``, the
temporary owner-directed widenings of 2026-12-08) is REFUSED at session
construction — fail closed — because on the strategy path those overrides
are not switches that exist. Removing them from the live budget fields is
a separate operator decision; this path simply never honours them.

Halts latch through the ledger: before any tick is driven the session
reads the ledger through the read-only stop-state reader
(:mod:`pumpgrok.ledger.stop_state`), and a held halt or kill means no
strategy runs at all. When the session's own marks trip the daily-loss
limit it appends the ``HaltSet`` row itself (``set_by`` names this
session), so the next session — and every other stop-state reader —
sees the halt exactly as if the engine had set it.

This module never imports ``pumpgrok.execution.live`` and never signs or
moves funds. Money is integer lamports; prices are the tape's scaled spot
(``PRICE_SCALE`` lamports per base unit, as the tape contract states).
The scale constant comes from ``engine.models`` — the same canonical
``10**9`` the execution layer's curve math defines — because strategy
modules never import the execution layer (T-15-15: the router is the
only path from strategy intents to order placement, and this session
executes on the ledger, not through the router's place machinery).
"""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass
from datetime import UTC, datetime
from decimal import Decimal
from typing import Any

from pumpgrok.core.risk_budget import RiskBudget
from pumpgrok.engine.models import PRICE_SCALE
from pumpgrok.ledger.stop_state import halt_reason, kill_reason
from pumpgrok.ledger.store import LedgerStore
from pumpgrok.promotion.evaluator import EvidenceView
from pumpgrok.strategies.allocation import Allocation, AllocationError
from pumpgrok.strategies.base import Intent, strategy_version_id
from pumpgrok.strategies.runtime import StrategyRuntime
from pumpgrok.strategies.tape import Tape, Tick

__all__ = [
    "EvaluationSummary",
    "ExemptionRefused",
    "PaperSession",
    "SessionResult",
    "evaluate_strategy",
    "require_exemption_free_budget",
]


class ExemptionRefused(ValueError):
    """A budget carrying a paper-only exemption override was refused."""


def require_exemption_free_budget(budget: RiskBudget) -> RiskBudget:
    """Return ``budget`` unchanged, or refuse it: no exemption switches here.

    The strategy path wires the recorded parameters as they stand. Either
    paper override field being set is a construction error on this path,
    named field by field so the operator sees exactly what to unset.
    """
    carried = [
        name
        for name in ("paper_daily_loss_halt_fraction", "paper_drawdown_halt_fraction")
        if getattr(budget, name) is not None
    ]
    if carried:
        raise ExemptionRefused(
            "strategy paper sessions carry no paper exemption switches; "
            f"unset {', '.join(carried)} (the capped halt fields govern)"
        )
    return budget


def size_cap_lamports(budget: RiskBudget) -> int:
    """The per-trade size cap: max_trade_fraction of paper equity (the engine's own formula)."""
    return int(budget.max_trade_fraction * budget.paper_equity_lamports)


@dataclass(frozen=True)
class EvaluationSummary:
    """One scripted evaluation run, graded against the coded size cap."""

    strategy_id: str
    version_id: str
    intents: tuple[Intent, ...]
    size_cap_lamports: int
    equity_lamports: int

    @property
    def total_size_lamports(self) -> int:
        return sum(intent.size_lamports for intent in self.intents)

    @property
    def max_size_lamports(self) -> int:
        return max((intent.size_lamports for intent in self.intents), default=0)

    refusal: str | None = None

    @property
    def within_cap(self) -> bool:
        """Inside the coded parameters: per-trade cap AND aggregate budget.

        The per-trade cap alone would grade a run of fifty cap-sized
        buys as eligible while it spends the desk many times over, so
        eligibility also requires the run's total size to fit the paper
        equity it was graded against, and no allocation refusal.
        """
        return (
            self.refusal is None
            and len(self.intents) > 0
            and self.max_size_lamports <= self.size_cap_lamports
            and self.total_size_lamports <= self.equity_lamports
        )

    def evidence(self) -> EvidenceView:
        """The run as promotion evidence: eligible only inside the cap."""
        return EvidenceView(
            strategy_id=self.strategy_id,
            eligible=self.within_cap,
            param_hash=self.version_id,
            version_id=self.version_id,
            metrics={
                "intents": len(self.intents),
                "total_size_lamports": self.total_size_lamports,
                "max_size_lamports": self.max_size_lamports,
                "size_cap_lamports": self.size_cap_lamports,
                "equity_lamports": self.equity_lamports,
                "refusal": self.refusal,
            },
        )


def evaluate_strategy(
    strategy: Any,
    tape: Tape,
    *,
    budget: RiskBudget,
    params: dict[str, Any] | None = None,
) -> EvaluationSummary:
    """Drive one strategy over a tape and grade the run (scripted evaluation).

    The strategy is an already-constructed registered strategy (the
    registry's factories build them); the runtime charges its slice of the
    desk budget, and every emitted intent is measured against the coded
    size cap from ``budget``.
    """
    require_exemption_free_budget(budget)
    strategy_id = strategy.id
    equity = budget.paper_equity_lamports
    allocation = Allocation(desk_budget_lamports=equity, slices_lamports={strategy_id: equity})
    runtime = StrategyRuntime(tape, {strategy_id: strategy}, allocation, params)
    refusal: str | None = None
    try:
        intents = runtime.run()
    except AllocationError as exc:
        # The run spent past the desk budget the slice enforces: graded
        # ineligible with the refusal named, never silently partial.
        intents = []
        refusal = f"allocation: {exc}"
    return EvaluationSummary(
        strategy_id=strategy_id,
        version_id=strategy_version_id(strategy_id, params or {}),
        intents=tuple(intents),
        size_cap_lamports=size_cap_lamports(budget),
        equity_lamports=equity,
        refusal=refusal,
    )


@dataclass(frozen=True)
class SessionResult:
    """The outcome of one paper session."""

    halted: str | None
    fills: int
    refusals: tuple[str, ...]
    final_equity_lamports: int
    events_written: int
    stale_marks: int = 0
    stopped: bool = False


@dataclass
class _Position:
    units: int = 0
    cost_lamports: int = 0


@dataclass
class PaperSession:
    """Paper execution for strategy intents, ledgered, halt-latching.

    Constructed over an open :class:`LedgerStore` and an exemption-free
    budget. ``run`` drives the given strategies tick by tick; each intent
    is size-checked against the coded cap, executed as a paper fill at the
    tape's current price for its mint, and recorded on the ledger
    (``FillRecorded``, plus ``PositionOpened`` / ``PositionClosed`` at the
    position edges). Marks are folded after every tick; a day loss at or
    past the capped halt fraction appends ``HaltSet`` and stops the
    session — latched, so a later session over the same ledger refuses to
    run until the halt is cleared by its own row.
    """

    store: LedgerStore
    budget: RiskBudget

    def __post_init__(self) -> None:
        require_exemption_free_budget(self.budget)
        self._day_start_equity = self.budget.paper_equity_lamports
        self._cap = size_cap_lamports(self.budget)
        self._halt_fraction = self.budget.daily_loss_halt_limit("paper")

    # -- ledger plumbing -------------------------------------------------
    def _append(self, ts: float, type_: str, payload: dict[str, Any]) -> None:
        # The ledger position the row is about to occupy: unique per row
        # across sessions too, so dedup keyed on it never collapses rows.
        self.store.append(
            ts_utc=datetime.fromtimestamp(ts, UTC).isoformat(),
            source="paper",
            correlation_id="strategy-paper-session",
            idempotency_key=f"w3-paper-session-{self.store.count() + 1}",
            type=type_,
            payload=payload,
        )

    def _held_reason(self) -> str | None:
        events = self.store.read(limit=None)
        halt = halt_reason(events)
        if halt is not None:
            return f"halt: {halt}"
        kill = kill_reason(events)
        if kill is not None:
            return f"kill: {kill}"
        return None

    # -- execution -------------------------------------------------------
    def run(
        self,
        tape: Tape,
        strategies: dict[str, Any],
        allocation: Allocation,
        *,
        on_step: Callable[[int], bool] | None = None,
    ) -> SessionResult:
        held = self._held_reason()
        if held is not None:
            return SessionResult(
                halted=held,
                fills=0,
                refusals=(),
                final_equity_lamports=self._day_start_equity,
                events_written=0,
            )

        runtime = StrategyRuntime(Tape(ticks=()), strategies, allocation)
        stopped = False
        cash = self._day_start_equity
        positions: dict[str, _Position] = {}
        last_price: dict[str, int] = {}
        last_seen: dict[str, int] = {}
        fills = 0
        events_written = 0
        refusals: list[str] = []
        halted: str | None = None

        for tick_index, tick in enumerate(tape.ticks):
            if on_step is not None and on_step(tick_index):
                # The supervisor's stop gate (operator stop or a bound
                # breach): drive nothing further; the ticks already
                # driven stand on the ledger exactly as executed.
                stopped = True
                break
            last_price[tick.mint] = tick.price_lamports
            last_seen[tick.mint] = tick_index
            try:
                step_intents = runtime.step(tick)
            except AllocationError as exc:
                # The runtime charges slices as it drives; an over-slice
                # intent fails closed there. The session records the
                # refusal and stops driving — it never borrows headroom.
                refusals.append(f"allocation: {exc}")
                break
            for intent in step_intents:
                if halted is not None:
                    break
                outcome = self._execute(intent, tick, positions, cash)
                if outcome is None:
                    refusals.append(f"{intent.side} {intent.mint}: refused at execution")
                    continue
                cash, written = outcome
                fills += 1
                events_written += written
            equity = cash + sum(
                position.units * last_price.get(mint, 0) // PRICE_SCALE
                for mint, position in positions.items()
                if position.units > 0
            )
            if (
                halted is None
                and self._day_start_equity > 0
                and Decimal(self._day_start_equity - equity) / Decimal(self._day_start_equity)
                >= self._halt_fraction
            ):
                halted = "daily_loss"
                self._append(
                    tick.ts,
                    "HaltSet",
                    {
                        "source": "paper",
                        "reason": "daily_loss",
                        "detail": (
                            "strategy paper session: day loss reached the coded "
                            f"halt fraction {self._halt_fraction} "
                            f"(equity {equity} of day start {self._day_start_equity})"
                        ),
                        "equity_lamports": equity,
                        "day_start_equity_lamports": self._day_start_equity,
                        "set_by": "strategy_paper_session",
                    },
                )
                events_written += 1
                break

        final_equity = cash + sum(
            position.units * last_price.get(mint, 0) // PRICE_SCALE
            for mint, position in positions.items()
            if position.units > 0
        )
        final_index = len(tape.ticks) - 1
        stale_marks = sum(
            1
            for mint, position in positions.items()
            if position.units > 0 and last_seen.get(mint, -1) < final_index
        )
        return SessionResult(
            halted=halted,
            fills=fills,
            refusals=tuple(refusals),
            final_equity_lamports=final_equity,
            events_written=events_written,
            stale_marks=stale_marks,
            stopped=stopped,
        )

    def _execute(
        self,
        intent: Intent,
        tick: Tick,
        positions: dict[str, _Position],
        cash: int,
    ) -> tuple[int, int] | None:
        """Execute one intent as a paper fill; returns (new cash, events) or None.

        The size cap is enforced here, at execution, whatever the strategy
        asked for: an intent past the coded cap is refused, never trimmed.
        """
        if intent.size_lamports <= 0 or intent.size_lamports > self._cap:
            return None
        if intent.mint != tick.mint:
            # Fills happen at the price of the tick that produced the
            # intent, for that tick's own mint. An intent for a mint the
            # current tick does not quote would fill at a stale price;
            # it is refused, never priced from the last-price map.
            return None
        price = tick.price_lamports
        if price <= 0:
            return None
        price_avg = Decimal(price) / Decimal(PRICE_SCALE)
        position = positions.setdefault(intent.mint, _Position())
        if intent.side == "buy":
            return self._execute_buy(
                intent, tick, position, price=price, price_avg=price_avg, cash=cash
            )
        return self._execute_sell(
            intent, tick, position, price=price, price_avg=price_avg, cash=cash
        )

    def _execute_buy(
        self,
        intent: Intent,
        tick: Tick,
        position: _Position,
        *,
        price: int,
        price_avg: Decimal,
        cash: int,
    ) -> tuple[int, int] | None:
        written = 0
        if intent.size_lamports > cash:
            # Cash sufficiency, fail closed: a buy the session cannot pay
            # for is refused, so aggregate exposure can never exceed the
            # paper equity no matter how the caller's slices were drawn.
            return None
        units = intent.size_lamports * PRICE_SCALE // price
        if units <= 0:
            return None
        self._append(
            tick.ts,
            "FillRecorded",
            {
                "source": "paper",
                "order_id": f"w3-fill-{self.store.count() + 1}",
                "decision_id": f"w3-{intent.strategy_id}",
                "side": "buy",
                "mint": intent.mint,
                "filled_lamports": intent.size_lamports,
                "filled_units": units,
                "filled_fraction": Decimal("1"),
                "price_avg": price_avg,
                "cash_delta_lamports": -intent.size_lamports,
            },
        )
        written += 1
        if position.units == 0:
            self._append(
                tick.ts,
                "PositionOpened",
                {
                    "source": "paper",
                    "mint": intent.mint,
                    "price_entry": price_avg,
                    "token_units": units,
                    "cost_basis_lamports": intent.size_lamports,
                    "opened_ts_utc": datetime.fromtimestamp(tick.ts, UTC).isoformat(),
                },
            )
            written += 1
        position.units += units
        position.cost_lamports += intent.size_lamports
        return cash - intent.size_lamports, written

    def _execute_sell(
        self,
        intent: Intent,
        tick: Tick,
        position: _Position,
        *,
        price: int,
        price_avg: Decimal,
        cash: int,
    ) -> tuple[int, int] | None:
        written = 0
        if position.units <= 0:
            return None
        requested_units = intent.size_lamports * PRICE_SCALE // price
        if requested_units <= 0:
            return None
        units = min(position.units, requested_units)
        if units <= 0:
            return None
        proceeds = units * price // PRICE_SCALE
        cost_share = position.cost_lamports * units // position.units
        self._append(
            tick.ts,
            "FillRecorded",
            {
                "source": "paper",
                "order_id": f"w3-fill-{self.store.count() + 1}",
                "decision_id": f"w3-{intent.strategy_id}",
                "side": "sell",
                "mint": intent.mint,
                "filled_lamports": proceeds,
                "filled_units": units,
                "filled_fraction": Decimal(units) / Decimal(requested_units),
                "price_avg": price_avg,
                "cash_delta_lamports": proceeds,
            },
        )
        written += 1
        position.units -= units
        position.cost_lamports -= cost_share
        if position.units == 0:
            self._append(
                tick.ts,
                "PositionClosed",
                {
                    "source": "paper",
                    "mint": intent.mint,
                    "price_exit": price_avg,
                    "proceeds_lamports": proceeds,
                    "realized_pnl_lamports": proceeds - cost_share,
                    "reason": "manual",
                    "pnl_pct": (
                        Decimal(proceeds - cost_share) / Decimal(cost_share)
                        if cost_share > 0
                        else Decimal("0")
                    ),
                },
            )
            written += 1
        return cash + proceeds, written
