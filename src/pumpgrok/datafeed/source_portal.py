"""pumpportal_ws adapter: the PumpPortal stream as a DataSource (U2.4).

The serve loop's PortalFeed keeps owning event publication; this adapter is
the protocol face of the same stream for composable consumers. It pumps an
injected ``FrameSource`` (the resync seam the feed already uses) into a
bounded per-mint frame cache:

- ``fetch({"mint": m})`` returns the mint's observed frames plus the cursor
  (the last signature seen for it);
- ``fetch({"kind": "recent"})`` returns the newest frames across mints.

Cursor/sequence discipline: the cursor is the last signature observed per
subscription stream. A disconnect forces a reconnect; the frames between
the last observed signature and the resubscription are *unrecoverable*, so
the adapter records a :class:`GapEvent` and never interpolates or invents
frames. Silence is health, not data: no frame inside ``down_after_s`` makes
the source DOWN, and fetches then raise DataStale (or serve the stale
cache) with the cause in the message, so consumers halt on a named reason.
"""

from __future__ import annotations

import asyncio
import contextlib
from collections import deque
from collections.abc import Awaitable, Callable, Mapping
from dataclasses import dataclass
from datetime import UTC, datetime
from typing import Any

from pumpgrok.core.datasource import Health, HealthStatus
from pumpgrok.datafeed.framework import BaseDataSource, SourceConfig, UpstreamError
from pumpgrok.datafeed.resync import FrameSource
from pumpgrok.replay.clock import Clock

_MAX_FRAMES_PER_MINT = 64
_MAX_GAPS = 128
_MAX_MINTS = 512


@dataclass(frozen=True, slots=True)
class GapEvent:
    """One unrecoverable stream gap, recorded at the reconnect that exposed it."""

    stream: str
    detected_at: float
    last_signature: str | None
    detail: str


class PumpPortalSource(BaseDataSource):
    """DataSource over an injected PumpPortal frame source."""

    def __init__(
        self,
        clock: Clock,
        frames: FrameSource,
        *,
        config: SourceConfig | None = None,
        on_reconnect: Callable[[], Awaitable[None]] | None = None,
        stale_after_s: float = 60.0,
        down_after_s: float = 120.0,
    ) -> None:
        super().__init__(
            config
            or SourceConfig(
                name="pumpportal_ws",
                requests_per_minute=6000.0,
                default_max_age_s=30.0,
            ),
            clock,
        )
        self._frames = frames
        self._on_reconnect = on_reconnect
        self._stale_after_s = stale_after_s
        self._down_after_s = down_after_s
        self._by_mint: dict[str, deque[dict[str, Any]]] = {}
        self._cursor_by_mint: dict[str, str] = {}
        self._recent: deque[dict[str, Any]] = deque(maxlen=_MAX_FRAMES_PER_MINT * 4)
        self._cursor: str | None = None
        self._last_frame_at: float | None = None
        self._gaps: deque[GapEvent] = deque(maxlen=_MAX_GAPS)
        self._task: asyncio.Task[None] | None = None
        self._started_at: float | None = None
        self.malformed = 0

    @property
    def cursor(self) -> str | None:
        """The last signature observed on the stream, or None before any frame."""
        return self._cursor

    @property
    def gaps(self) -> tuple[GapEvent, ...]:
        """Recorded unrecoverable gaps, oldest first."""
        return tuple(self._gaps)

    async def start(self) -> None:
        """Start the background pump. Idempotent."""
        if self._started_at is None:
            self._started_at = self._clock.now()
        if self._task is None:
            self._task = asyncio.create_task(self._pump_loop())

    async def aclose(self) -> None:
        if self._task is not None:
            self._task.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await self._task
            self._task = None

    async def pump_once(self) -> bool:
        """Consume one frame. False on silence or after a recorded reconnect."""
        try:
            frame = await self._frames.next_frame()
        except TimeoutError:
            return False
        except ConnectionError:
            await self._record_reconnect("connection lost")
            return False
        if not isinstance(frame, dict):
            self.malformed += 1
            return True
        self._last_frame_at = self._clock.now()
        signature = frame.get("signature")
        mint = frame.get("mint")
        if isinstance(signature, str) and signature:
            self._cursor = signature
            if isinstance(mint, str) and mint:
                self._cursor_by_mint[mint] = signature
        self._recent.append(frame)
        if isinstance(mint, str) and mint:
            if mint not in self._by_mint and len(self._by_mint) >= _MAX_MINTS:
                oldest = next(iter(self._by_mint))
                del self._by_mint[oldest]
                self._cursor_by_mint.pop(oldest, None)
            bucket = self._by_mint.setdefault(mint, deque(maxlen=_MAX_FRAMES_PER_MINT))
            bucket.append(frame)
        return True

    async def _pump_loop(self) -> None:
        while True:
            try:
                progressed = await self.pump_once()
            except asyncio.CancelledError:
                raise
            except Exception:
                progressed = False
            if not progressed:
                await asyncio.sleep(0.1)

    async def _record_reconnect(self, detail: str) -> None:
        self._gaps.append(
            GapEvent(
                stream=self.name,
                detected_at=self._clock.now(),
                last_signature=self._cursor,
                detail=detail,
            )
        )
        await self._frames.reconnect()
        if self._on_reconnect is not None:
            await self._on_reconnect()

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        if self._silent_beyond(self._down_after_s):
            raise UpstreamError(self.name, "transport", detail="stream silent beyond budget")
        if request.get("kind") == "recent":
            return {"kind": "recent", "frames": list(self._recent), "cursor": self._cursor}
        mint = request.get("mint")
        if not isinstance(mint, str) or not mint:
            raise UpstreamError(self.name, "request", detail="mint or kind=recent required")
        frames = list(self._by_mint.get(mint, ()))
        if not frames:
            raise UpstreamError(self.name, "upstream", detail=f"no frames observed mint={mint}")
        cursor = self._cursor_by_mint.get(mint)
        if cursor is None and frames:
            last_sig = frames[-1].get("signature")
            cursor = last_sig if isinstance(last_sig, str) and last_sig else None
        return {"mint": mint, "frames": frames, "cursor": cursor}

    async def health(self) -> Health:
        base = await super().health()
        now = self._clock.now()
        checked = datetime.fromtimestamp(now, UTC)
        if self._last_frame_at is None:
            if self._silent_beyond(self._down_after_s):
                status = HealthStatus.DOWN
                detail = "no frame since start"
            else:
                status = HealthStatus.DEGRADED
                detail = "awaiting first frame"
        elif self._silent_beyond(self._down_after_s):
            status = HealthStatus.DOWN
            detail = f"stream silent for {now - self._last_frame_at:.0f}s"
        elif self._silent_beyond(self._stale_after_s):
            status = HealthStatus.DEGRADED
            detail = f"no frame for {now - self._last_frame_at:.0f}s"
        else:
            status = HealthStatus.OK
            detail = None
        if base.status is HealthStatus.DOWN:
            status = HealthStatus.DOWN
            detail = base.detail
        elif base.status is HealthStatus.DEGRADED and status is HealthStatus.OK:
            status = HealthStatus.DEGRADED
            detail = base.detail
        return Health(
            status=status,
            checked_at=checked,
            consecutive_failures=base.consecutive_failures,
            breaker_open=base.breaker_open,
            cooldown_until=base.cooldown_until,
            detail=detail,
        )

    def _silent_beyond(self, seconds: float) -> bool:
        if self._last_frame_at is None:
            if self._started_at is None:
                return False
            return self._clock.now() - self._started_at > seconds
        return self._clock.now() - self._last_frame_at > seconds
