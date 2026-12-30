"""Adapter framework for the frozen DataSource protocol (W2/U2.1).

Every WEB3 adapter in this package is a :class:`BaseDataSource` subclass that
implements one hook, ``_fetch_upstream``. The base class owns the rest of the
protocol contract, identically for every source:

- token-bucket pacing on the injected clock (``core.ratelimit.RateLimiter``);
- bounded retry: 429 honours ``Retry-After``, 5xx and transport failures back
  off exponentially with seeded jitter, other 4xx fail at once;
- a circuit breaker: ``breaker_threshold`` consecutive failed fetches open
  it for ``breaker_cooldown_s``; while open, fetches serve the last-good
  cache or raise :class:`DataStale` without touching the network;
- a last-good cache keyed by the canonical request: a failed fetch serves
  the cached value with ``Freshness.stale`` once it is past its budget, and
  raises ``DataStale`` when no cache exists (the protocol's own rule);
- one Health vocabulary: OK / DEGRADED (recent failures, still serving) /
  DOWN (breaker open, or disabled with the reason named in ``detail``).

Time comes only from the injected replay ``Clock``; nothing here reads the
host clock, sleeps on wall time, or logs a URL, header value, or key.
Upstream failures are :class:`UpstreamError`, redacted to source, kind and
status, following the tools layer's T-02 convention.
"""

from __future__ import annotations

import hashlib
import json
import random
from collections.abc import Mapping
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import Any

import httpx
from pydantic import BaseModel, ConfigDict, Field

from pumpgrok.core.datasource import Freshness, Health, HealthStatus
from pumpgrok.core.errors import DataStale, PumpgrokError
from pumpgrok.core.ratelimit import RateLimiter
from pumpgrok.replay.clock import Clock
from pumpgrok.replay.rng import make_rng

#: The five protocol source names, frozen at U2.1 (see core/datasource.py).
SOURCE_NAMES = ("solana_rpc", "pumpfun_rest", "pumpportal_ws", "jupiter", "xai_grok")


class UpstreamError(PumpgrokError):
    """One upstream failure, redacted: source, kind and status only."""

    code = "upstream_error"

    def __init__(
        self,
        source: str,
        kind: str,
        *,
        status: int | None = None,
        retry_after_s: float | None = None,
        detail: str = "",
    ) -> None:
        super().__init__(f"{source} upstream {kind} status={status} {detail}".strip())
        self.source = source
        self.kind = kind
        self.status = status
        self.retry_after_s = retry_after_s

    @property
    def retriable(self) -> bool:
        """429, 5xx and transport failures retry; other statuses fail at once."""
        if self.kind == "transport":
            return True
        if self.status is None:
            return False
        return self.status == 429 or 500 <= self.status <= 599


class SourceConfig(BaseModel):
    """Operational parameters for one source; safety shape lives in code."""

    model_config = ConfigDict(frozen=True)

    name: str
    rate_limit_key: str = ""
    enabled: bool = True
    disabled_reason: str | None = None
    requests_per_minute: float = Field(default=60.0, gt=0.0)
    burst: float | None = None
    max_attempts: int = Field(default=3, ge=1, le=10)
    backoff_base_s: float = Field(default=0.5, ge=0.0)
    backoff_max_s: float = Field(default=30.0, gt=0.0)
    breaker_threshold: int = Field(default=3, ge=1)
    breaker_cooldown_s: float = Field(default=60.0, gt=0.0)
    default_max_age_s: float = Field(default=120.0, gt=0.0)


@dataclass(slots=True)
class _CacheEntry:
    value: Any
    fetched_at: float


def canonical_key(request: Mapping[str, Any]) -> str:
    """Stable cache key for one request: sha256 of its canonical JSON."""
    try:
        text = json.dumps(request, sort_keys=True, separators=(",", ":"), default=str)
    except (TypeError, ValueError):
        text = repr(sorted(request.items()))
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


class BaseDataSource:
    """The DataSource protocol, implemented once around ``_fetch_upstream``."""

    def __init__(
        self, config: SourceConfig, clock: Clock, *, rng: random.Random | None = None
    ) -> None:
        self._config = config
        self._clock = clock
        self.name = config.name
        self.rate_limit_key = config.rate_limit_key or config.name
        self._limiter = RateLimiter(config.requests_per_minute, config.burst, clock)
        self._rng = rng if rng is not None else make_rng()
        self._cache: dict[str, _CacheEntry] = {}
        self._consecutive_failures = 0
        self._breaker_open_until: float | None = None
        self._last_failure: str | None = None

    # -- subclass hook -----------------------------------------------------

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        """Fetch one request from the upstream. Raise UpstreamError on failure."""
        raise NotImplementedError

    # -- protocol surface --------------------------------------------------

    async def fetch(self, request: Mapping[str, Any], *, max_age_s: float) -> tuple[Any, Freshness]:
        key = canonical_key(request)
        entry = self._cache.get(key)
        now = self._clock.now()
        if entry is not None and now - entry.fetched_at <= max_age_s:
            return entry.value, self._freshness(entry, max_age_s)
        if not self._config.enabled:
            return self._serve_stale_or_raise(
                entry, max_age_s, f"{self.name} disabled: {self._config.disabled_reason}"
            )
        if self._breaker_open_until is not None and now < self._breaker_open_until:
            return self._serve_stale_or_raise(
                entry, max_age_s, f"{self.name} circuit open: {self._last_failure}"
            )
        try:
            value = await self._attempt(request)
        except UpstreamError as exc:
            self._record_failure(exc)
            return self._serve_stale_or_raise(entry, max_age_s, f"{self.name} fetch failed: {exc}")
        self._cache[key] = _CacheEntry(value=value, fetched_at=self._clock.now())
        self._consecutive_failures = 0
        self._breaker_open_until = None
        self._last_failure = None
        return value, self._freshness(self._cache[key], max_age_s)

    def freshness(self, key: str) -> Freshness | None:
        entry = self._cache.get(key)
        if entry is None:
            return None
        return self._freshness(entry, self._config.default_max_age_s)

    async def health(self) -> Health:
        now = self._clock.now()
        checked = datetime.fromtimestamp(now, UTC)
        if not self._config.enabled:
            return Health(
                status=HealthStatus.DOWN,
                checked_at=checked,
                consecutive_failures=self._consecutive_failures,
                detail=f"disabled: {self._config.disabled_reason}",
            )
        if self._breaker_open_until is not None and now < self._breaker_open_until:
            return Health(
                status=HealthStatus.DOWN,
                checked_at=checked,
                consecutive_failures=self._consecutive_failures,
                breaker_open=True,
                cooldown_until=datetime.fromtimestamp(self._breaker_open_until, UTC),
                detail=self._last_failure,
            )
        if self._consecutive_failures > 0:
            return Health(
                status=HealthStatus.DEGRADED,
                checked_at=checked,
                consecutive_failures=self._consecutive_failures,
                detail=self._last_failure,
            )
        return Health(
            status=HealthStatus.OK,
            checked_at=checked,
            consecutive_failures=0,
        )

    async def aclose(self) -> None:
        """Release upstream resources. Stateless bases have nothing to close."""

    # -- internals ----------------------------------------------------------

    def _freshness(self, entry: _CacheEntry, max_age_s: float) -> Freshness:
        age = max(0.0, self._clock.now() - entry.fetched_at)
        return Freshness(
            fetched_at=datetime.fromtimestamp(entry.fetched_at, UTC),
            age_s=age,
            max_age_s=max_age_s,
        )

    def _serve_stale_or_raise(
        self, entry: _CacheEntry | None, max_age_s: float, message: str
    ) -> tuple[Any, Freshness]:
        if entry is not None:
            return entry.value, self._freshness(entry, max_age_s)
        raise DataStale(message)

    async def _attempt(self, request: Mapping[str, Any]) -> Any:
        attempts = self._config.max_attempts
        for attempt in range(1, attempts + 1):
            await self._limiter.acquire()
            try:
                return await self._fetch_upstream(request)
            except UpstreamError as exc:
                if attempt >= attempts or not exc.retriable:
                    raise
                await self._clock.sleep(self._retry_delay(exc, attempt))
        raise AssertionError("unreachable: attempt loop always returns or raises")

    def _retry_delay(self, exc: UpstreamError, attempt: int) -> float:
        if exc.retry_after_s is not None:
            return min(exc.retry_after_s, self._config.backoff_max_s)
        ceiling = min(
            self._config.backoff_base_s * (2.0 ** (attempt - 1)),
            self._config.backoff_max_s,
        )
        return ceiling + self._rng.uniform(0, ceiling)

    def _record_failure(self, exc: UpstreamError) -> None:
        self._consecutive_failures += 1
        self._last_failure = str(exc)
        if self._consecutive_failures >= self._config.breaker_threshold:
            self._breaker_open_until = self._clock.now() + self._config.breaker_cooldown_s


class HttpJsonClient:
    """Minimal JSON-over-httpx client that raises redacted UpstreamErrors."""

    def __init__(self, client: httpx.AsyncClient, *, source: str, timeout_s: float = 15.0) -> None:
        self._client = client
        self._source = source
        self._timeout_s = timeout_s

    async def get_json(
        self,
        url: str,
        *,
        params: Mapping[str, Any] | None = None,
        headers: Mapping[str, str] | None = None,
    ) -> Any:
        try:
            resp = await self._client.get(
                url, params=dict(params or {}), headers=dict(headers or {}), timeout=self._timeout_s
            )
        except httpx.HTTPError as exc:
            raise UpstreamError(self._source, "transport", detail=type(exc).__name__) from exc
        return self._decode(resp)

    async def post_json(
        self,
        url: str,
        payload: Mapping[str, Any],
        *,
        headers: Mapping[str, str] | None = None,
    ) -> Any:
        try:
            resp = await self._client.post(
                url, json=dict(payload), headers=dict(headers or {}), timeout=self._timeout_s
            )
        except httpx.HTTPError as exc:
            raise UpstreamError(self._source, "transport", detail=type(exc).__name__) from exc
        return self._decode(resp)

    def _decode(self, resp: httpx.Response) -> Any:
        if resp.status_code != 200:
            retry_after: float | None = None
            raw = resp.headers.get("retry-after")
            if raw is not None:
                try:
                    retry_after = float(raw)
                except ValueError:
                    retry_after = None
            raise UpstreamError(
                self._source, "http", status=resp.status_code, retry_after_s=retry_after
            )
        try:
            return resp.json()
        except ValueError as exc:
            raise UpstreamError(self._source, "decode") from exc
