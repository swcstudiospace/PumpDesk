"""Framework contract tests (W2/U2.1): pacing, retry, breaker, stale cache.

A scripted toy source drives the base class; a tick clock makes every wait
deterministic (sleep advances virtual time and returns at once).
"""

from __future__ import annotations

from collections.abc import AsyncIterator, Mapping
from contextlib import AbstractAsyncContextManager, asynccontextmanager
from typing import Any

import pytest

from pumpgrok.core.datasource import HealthStatus
from pumpgrok.core.errors import DataStale
from pumpgrok.datafeed.framework import (
    SOURCE_NAMES,
    BaseDataSource,
    SourceConfig,
    UpstreamError,
    canonical_key,
)


class TickClock:
    """Clock protocol double: sleep advances virtual time instantly."""

    def __init__(self, start: float = 1_000.0) -> None:
        self._now = start
        self.slept: list[float] = []

    def now(self) -> float:
        return self._now

    def monotonic(self) -> float:
        return self._now

    def utc_iso(self) -> str:
        return "2026-12-30T00:00:00Z"

    async def sleep(self, seconds: float) -> None:
        self.slept.append(seconds)
        self._now += seconds

    def advance(self, seconds: float) -> None:
        self._now += seconds

    def timeout(self, seconds: float) -> AbstractAsyncContextManager[None]:
        @asynccontextmanager
        async def _ctx() -> AsyncIterator[None]:
            yield

        return _ctx()


class ToySource(BaseDataSource):
    """Scripted upstream: each entry is a value to return or an error to raise."""

    def __init__(self, config: SourceConfig, clock: TickClock, script: list[Any]) -> None:
        super().__init__(config, clock)
        self._script = list(script)
        self.calls = 0

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        self.calls += 1
        if not self._script:
            raise UpstreamError(self.name, "transport", detail="script exhausted")
        item = self._script.pop(0)
        if isinstance(item, BaseException):
            raise item
        return item


def _config(**overrides: Any) -> SourceConfig:
    base: dict[str, Any] = {"name": "solana_rpc", "requests_per_minute": 6000.0}
    base.update(overrides)
    return SourceConfig(**base)


def test_source_names_match_the_frozen_protocol() -> None:
    assert SOURCE_NAMES == ("solana_rpc", "pumpfun_rest", "pumpportal_ws", "jupiter", "xai_grok")


def test_canonical_key_is_order_insensitive() -> None:
    assert canonical_key({"b": 2, "a": 1}) == canonical_key({"a": 1, "b": 2})
    assert canonical_key({"a": 1}) != canonical_key({"a": 2})


async def test_fetch_success_then_cache_within_budget() -> None:
    clock = TickClock()
    src = ToySource(_config(), clock, [{"slot": 7}])
    value, fresh = await src.fetch({"method": "getSlot"}, max_age_s=60.0)
    assert value == {"slot": 7}
    assert fresh.stale is False
    value2, _ = await src.fetch({"method": "getSlot"}, max_age_s=60.0)
    assert value2 == {"slot": 7}
    assert src.calls == 1  # second fetch served from cache, no upstream call
    health = await src.health()
    assert health.status is HealthStatus.OK


async def test_failure_serves_stale_cache_and_degrades() -> None:
    clock = TickClock()
    err = UpstreamError("solana_rpc", "http", status=400)  # non-retriable
    src = ToySource(_config(), clock, [{"slot": 7}, err])
    await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    clock.advance(30.0)  # past the budget: next fetch must go upstream
    value, fresh = await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    assert value == {"slot": 7}
    assert fresh.stale is True
    health = await src.health()
    assert health.status is HealthStatus.DEGRADED
    assert health.consecutive_failures == 1


async def test_failure_without_cache_raises_data_stale() -> None:
    clock = TickClock()
    src = ToySource(_config(), clock, [UpstreamError("solana_rpc", "transport")])
    with pytest.raises(DataStale):
        await src.fetch({"method": "getSlot"}, max_age_s=10.0)


async def test_429_honours_retry_after_then_succeeds() -> None:
    clock = TickClock()
    limited = UpstreamError("solana_rpc", "http", status=429, retry_after_s=2.0)
    src = ToySource(_config(), clock, [limited, {"slot": 9}])
    value, _ = await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    assert value == {"slot": 9}
    assert src.calls == 2
    assert 2.0 in clock.slept  # the Retry-After delay, on the injected clock


async def test_breaker_opens_down_then_recovers_after_cooldown() -> None:
    clock = TickClock()
    cfg = _config(breaker_threshold=2, breaker_cooldown_s=30.0, max_attempts=1)
    down = UpstreamError("solana_rpc", "transport")
    src = ToySource(cfg, clock, [down, down, {"slot": 11}])
    for _ in range(2):
        with pytest.raises(DataStale):
            await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    health = await src.health()
    assert health.status is HealthStatus.DOWN
    assert health.breaker_open is True
    with pytest.raises(DataStale):
        await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    assert src.calls == 2  # breaker open: no upstream call during cooldown
    clock.advance(31.0)
    value, _ = await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    assert value == {"slot": 11}
    assert (await src.health()).status is HealthStatus.OK


async def test_disabled_source_names_its_reason() -> None:
    clock = TickClock()
    cfg = _config(enabled=False, disabled_reason="PUMPGROK_GROK__API_KEY not set")
    src = ToySource(cfg, clock, [{"unused": True}])
    with pytest.raises(DataStale) as caught:
        await src.fetch({"q": "x"}, max_age_s=10.0)
    assert "PUMPGROK_GROK__API_KEY not set" in str(caught.value)
    assert src.calls == 0
    health = await src.health()
    assert health.status is HealthStatus.DOWN
    assert health.detail is not None and "PUMPGROK_GROK__API_KEY" in health.detail


async def test_freshness_lookup_by_cache_key() -> None:
    clock = TickClock()
    src = ToySource(_config(), clock, [{"slot": 3}])
    assert src.freshness(canonical_key({"method": "getSlot"})) is None
    await src.fetch({"method": "getSlot"}, max_age_s=10.0)
    found = src.freshness(canonical_key({"method": "getSlot"}))
    assert found is not None and found.stale is False


async def test_pacing_waits_on_the_injected_clock() -> None:
    clock = TickClock()
    cfg = _config(requests_per_minute=60.0, burst=1.0)  # one token, 1/s refill
    src = ToySource(cfg, clock, [{"a": 1}, {"b": 2}])
    await src.fetch({"k": "a"}, max_age_s=10.0)
    await src.fetch({"k": "b"}, max_age_s=10.0)
    assert clock.slept  # the second upstream call waited for a token
    assert sum(clock.slept) >= 1.0
