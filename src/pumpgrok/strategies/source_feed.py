"""DataSource-fed strategy tapes: the Wave 3 bridge (U3.1).

Wave 2 froze the :class:`~pumpgrok.core.datasource.DataSource` protocol and
landed five adapters behind it; the strategy layer (STR-01/03) consumes
immutable :class:`~pumpgrok.strategies.tape.Tape` snapshots and never
touches a transport. This module is the only bridge between the two: it
builds a tape from one source's fetch results and gates the build on the
source's own health contract —

* a source whose :class:`~pumpgrok.core.datasource.Health` reports DOWN
  refuses the build (:class:`FeedPaused` carries the source name and the
  health detail);
* a fetch whose :class:`~pumpgrok.core.datasource.Freshness` is stale
  beyond the caller's budget refuses the build the same way;
* the served records are cross-checked against the freshness the source
  itself claims: a tick dated after the claimed fetch moment, or a
  newest tick older than the claimed age plus budget allows, refuses
  the build — a source cannot advertise itself fresh while serving
  records its own claim contradicts;
* a source with nothing to serve raises the protocol's
  :class:`~pumpgrok.core.errors.DataStale` itself, and a fetch that
  returns successfully but empty is refused the same way at the bridge:
  an empty tape is not a tape, and an empty run is not evidence.

Fetch results are tick records: mappings carrying the tape's own fields
(``ts``, ``mint``, ``price_lamports`` and the optional flow fields). The
recorded-corpus source below serves exactly that shape, which is what makes
scripted evaluation over recorded corpora possible with no network: the
corpus is data, the source is the protocol, and the strategy cannot tell
the difference.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from datetime import UTC, datetime
from typing import Any

from pumpgrok.core.datasource import DataSource, Freshness, Health, HealthStatus
from pumpgrok.core.errors import DataStale, PumpgrokError
from pumpgrok.strategies.tape import Tape, Tick

__all__ = ["FeedPaused", "RecordedDataSource", "build_tape"]

_TICK_FIELDS = frozenset(
    {
        "ts",
        "mint",
        "price_lamports",
        "buyers",
        "created_ts",
        "curve_progress",
        "buy_lamports",
        "sell_lamports",
    }
)


class FeedPaused(PumpgrokError):
    """A source refused to feed a tape build: DOWN, or stale past budget.

    The pause is a first-class outcome, not an exception path the caller
    can forget: it carries the source name and the exact cause so the
    session layer can ledger the pause with the cause named.
    """

    def __init__(self, source: str, cause: str) -> None:
        super().__init__(f"feed paused: source {source!r}: {cause}")
        self.source = source
        self.cause = cause


class RecordedDataSource:
    """A DataSource over recorded tick records (scripted corpora, no network).

    Serves the records it was constructed with, stamped with the recorded
    freshness the caller declares. Its health is scripted the same way, so
    a corpus can carry a DOWN or stale source as easily as a healthy one —
    the fault cases are part of the corpus, not of the test harness.
    """

    name = "recorded"
    rate_limit_key = "recorded"

    def __init__(
        self,
        records: Sequence[Mapping[str, Any]],
        *,
        health_status: HealthStatus = HealthStatus.OK,
        health_detail: str | None = None,
        consecutive_failures: int = 0,
        age_s: float = 0.0,
        fetched_at: datetime | None = None,
    ) -> None:
        self._records = [dict(record) for record in records]
        self._health_status = health_status
        self._health_detail = health_detail
        self._consecutive_failures = consecutive_failures
        self._age_s = age_s
        if fetched_at is not None:
            self._fetched_at = fetched_at
        elif self._records:
            # The corpus's own fetch moment: its newest tick. Claiming
            # "now" for a recorded corpus would contradict the records.
            newest = max(float(record["ts"]) for record in self._records)
            self._fetched_at = datetime.fromtimestamp(newest, UTC)
        else:
            # No records and no declared moment: the epoch stands in.
            # This module never reads a wall clock (the desk's clock
            # discipline); an empty source raises DataStale on fetch
            # before its freshness is ever consulted.
            self._fetched_at = datetime.fromtimestamp(0, UTC)

    async def fetch(self, request: Mapping[str, Any], *, max_age_s: float) -> tuple[Any, Freshness]:
        if not self._records:
            raise DataStale("recorded source holds no records")
        return list(self._records), Freshness(
            fetched_at=self._fetched_at, age_s=self._age_s, max_age_s=max_age_s
        )

    def freshness(self, key: str) -> Freshness | None:
        if not self._records:
            return None
        return Freshness(fetched_at=self._fetched_at, age_s=self._age_s, max_age_s=120.0)

    async def health(self) -> Health:
        return Health(
            status=self._health_status,
            checked_at=self._fetched_at,
            consecutive_failures=self._consecutive_failures,
            detail=self._health_detail,
        )

    async def aclose(self) -> None:
        return None


def _tick_from_record(record: Mapping[str, Any]) -> Tick:
    fields = {key: value for key, value in record.items() if key in _TICK_FIELDS}
    return Tick(**fields)


async def build_tape(source: DataSource, *, max_age_s: float) -> Tape:
    """Build a strategy tape from one source, gated on its health contract.

    DOWN refuses before any fetch; a stale fetch refuses after it. Either
    refusal is :class:`FeedPaused` with the cause named. Only a healthy,
    fresh fetch becomes a tape.
    """
    health = await source.health()
    if health.status is HealthStatus.DOWN:
        detail = health.detail or f"{health.consecutive_failures} consecutive failures"
        raise FeedPaused(source.name, f"source DOWN: {detail}")
    values, freshness = await source.fetch({}, max_age_s=max_age_s)
    if not values:
        raise DataStale(f"source {source.name!r} served an empty fetch")
    if freshness.stale:
        raise FeedPaused(
            source.name,
            f"stale fetch: age {freshness.age_s}s exceeds budget {freshness.max_age_s}s",
        )
    records = [value for value in values if isinstance(value, Mapping)]
    if len(records) != len(values):
        raise FeedPaused(source.name, "fetch served a non-record value; tape refused")
    ticks = [_tick_from_record(record) for record in records]
    if ticks:
        fetched_epoch = freshness.fetched_at.timestamp()
        newest = max(tick.ts for tick in ticks)
        if newest > fetched_epoch:
            raise FeedPaused(
                source.name,
                f"future-dated tick: newest tick {newest} is after the claimed "
                f"fetch moment {fetched_epoch}",
            )
        if newest < fetched_epoch - freshness.age_s - freshness.max_age_s:
            raise FeedPaused(
                source.name,
                "records older than the source's own freshness claim: newest "
                f"tick {newest}, claimed fetch {fetched_epoch} at age "
                f"{freshness.age_s}s with budget {freshness.max_age_s}s",
            )
    return Tape.from_ticks(ticks)
