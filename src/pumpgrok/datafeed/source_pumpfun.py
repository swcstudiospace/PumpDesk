"""pumpfun_rest adapter: pump.fun frontend REST as a DataSource (U2.3).

A peer of the existing datafeed portal path: the websocket serve loop keeps
owning the live stream, while this adapter serves request/response reads of
the same venue over ``https://frontend-api.pump.fun``:

- ``{"kind": "coin", "mint": <mint>}`` - one coin's current state;
- ``{"kind": "coins", "limit": n, "offset": n}`` - the newest-coins listing.

The public frontend API is aggressively rate-limited, so the defaults are
conservative (30 requests/minute, 429 honoured via the framework's
Retry-After handling). Payloads are returned as decoded; a non-object coin
payload or a non-list listing is a decode failure, never a guessed shape.
"""

from __future__ import annotations

from collections.abc import Mapping
from typing import Any
from urllib.parse import quote

import httpx

from pumpgrok.datafeed.framework import (
    BaseDataSource,
    HttpJsonClient,
    SourceConfig,
    UpstreamError,
)
from pumpgrok.replay.clock import Clock

BASE_URL = "https://frontend-api.pump.fun"
_MAX_LIMIT = 200


class PumpfunRestSource(BaseDataSource):
    """DataSource over the pump.fun frontend REST API."""

    def __init__(
        self,
        clock: Clock,
        *,
        client: httpx.AsyncClient | None = None,
        config: SourceConfig | None = None,
        base_url: str = BASE_URL,
    ) -> None:
        super().__init__(
            config
            or SourceConfig(
                name="pumpfun_rest",
                requests_per_minute=30.0,
                default_max_age_s=30.0,
            ),
            clock,
        )
        self._owned = client is None
        self._client = client or httpx.AsyncClient()
        self._http = HttpJsonClient(self._client, source=self.name)
        self._base_url = base_url.rstrip("/")

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        kind = request.get("kind")
        if kind == "coin":
            mint = request.get("mint")
            if not isinstance(mint, str) or not mint:
                raise UpstreamError(self.name, "request", detail="coin needs a mint")
            data = await self._http.get_json(f"{self._base_url}/coins/{quote(mint, safe='')}")
            if not isinstance(data, dict):
                raise UpstreamError(self.name, "decode", detail="coin payload is not an object")
            return data
        if kind == "coins":
            limit = request.get("limit", 50)
            offset = request.get("offset", 0)
            if type(limit) is not int or type(offset) is not int:
                raise UpstreamError(self.name, "request", detail="limit/offset must be ints")
            params = {
                "offset": max(0, offset),
                "limit": min(max(1, limit), _MAX_LIMIT),
                "sort": "created_timestamp",
                "order": "DESC",
                "includeNsfw": "true",
            }
            data = await self._http.get_json(f"{self._base_url}/coins", params=params)
            if not isinstance(data, list):
                raise UpstreamError(self.name, "decode", detail="listing payload is not a list")
            return data
        raise UpstreamError(self.name, "request", detail=f"unknown kind {kind!r}")

    async def aclose(self) -> None:
        if self._owned:
            await self._client.aclose()
