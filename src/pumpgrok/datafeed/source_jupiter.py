"""jupiter adapter: the DataSource protocol over the quote-only Jupiter tool (U2.5).

Consolidates the desk's Jupiter reads behind the protocol by wrapping
``tools/market/jupiter.py``'s ``get_quote`` (Swap V2 order, no taker, quote
only - this module inherits that module's hard rule: no /execute, /build or
/submit path exists here). Requests are
``{"input_mint", "output_mint", "amount", "slippage_bps"}`` and the fetch
returns the tool's mapped quote shape (without the raw payload).

The wrapped tool already maps transport and HTTP failures to
``{"ok": False}``; the adapter surfaces that as one UpstreamError, so the
framework's cache/breaker semantics apply uniformly. A refused quote is not
retried by the framework (the tool's own failure shape carries no status),
which is recorded here rather than hidden.
"""

from __future__ import annotations

from collections.abc import Mapping
from typing import Any

import httpx
from pydantic import SecretStr

from pumpgrok.datafeed.framework import BaseDataSource, SourceConfig, UpstreamError
from pumpgrok.replay.clock import Clock
from pumpgrok.tools.market.jupiter import get_quote, resolve_api_key


class JupiterSource(BaseDataSource):
    """DataSource over the quote-only Jupiter Swap V2 order endpoint."""

    def __init__(
        self,
        clock: Clock,
        *,
        client: httpx.AsyncClient | None = None,
        api_key: SecretStr | None = None,
        config: SourceConfig | None = None,
    ) -> None:
        super().__init__(
            config
            or SourceConfig(
                name="jupiter",
                requests_per_minute=60.0,
                default_max_age_s=15.0,
            ),
            clock,
        )
        self._owned = client is None
        self._client = client or httpx.AsyncClient()
        self._api_key = api_key if api_key is not None else resolve_api_key()

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        input_mint = request.get("input_mint")
        output_mint = request.get("output_mint")
        amount = request.get("amount")
        slippage_bps = request.get("slippage_bps", 50)
        if not isinstance(input_mint, str) or not input_mint:
            raise UpstreamError(self.name, "request", detail="input_mint required")
        if not isinstance(output_mint, str) or not output_mint:
            raise UpstreamError(self.name, "request", detail="output_mint required")
        if not isinstance(amount, int) or amount <= 0:
            raise UpstreamError(self.name, "request", detail="amount must be a positive int")
        if not isinstance(slippage_bps, int) or slippage_bps < 0:
            raise UpstreamError(self.name, "request", detail="slippage_bps must be an int >= 0")
        result = await get_quote(
            input_mint,
            output_mint,
            amount,
            slippage_bps,
            self._client,
            api_key=self._api_key,
        )
        if not result.get("ok"):
            raise UpstreamError(self.name, "upstream", detail="quote refused")
        return {key: value for key, value in result.items() if key not in ("ok", "raw")}

    async def aclose(self) -> None:
        if self._owned:
            await self._client.aclose()
