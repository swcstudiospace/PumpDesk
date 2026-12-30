"""solana_rpc adapter: the DataSource protocol over the tools-layer RpcClient (U2.2).

The existing ``tools/onchain/rpc.py`` client already implements ordered
failover, seeded retry and redacted errors; this adapter is its protocol
face, so new consumers code against DataSource and the call sites share one
client. Requests are ``{"method": <rpc method>, "params": [...]}`` and the
fetch returns the JSON-RPC ``result``.

Keyless-first (the project record states ``paid_rpc_provider: none``): the
default endpoints are public keyless RPCs. An optional key travels by the
env-var NAME ``PUMPGROK_RPC__API_KEY`` only, as a ``SecretStr`` sent by the
client as its ``x-api-key`` header; the value is never logged here.
"""

from __future__ import annotations

import os
from collections.abc import Mapping, Sequence
from typing import Any

import httpx
from pydantic import SecretStr

from pumpgrok.core.errors import DataStale
from pumpgrok.datafeed.framework import BaseDataSource, SourceConfig, UpstreamError
from pumpgrok.replay.clock import Clock
from pumpgrok.tools.onchain.rpc import RpcClient, RpcError

#: Env-var NAME for the optional RPC key (value never read anywhere but here).
RPC_KEY_ENV = "PUMPGROK_RPC__API_KEY"

#: Public keyless endpoints, in failover order.
DEFAULT_ENDPOINTS = (
    "https://api.mainnet-beta.solana.com",
    "https://solana-rpc.publicnode.com",
)


class SolanaRpcSource(BaseDataSource):
    """DataSource over one injected RpcClient (the consolidation point)."""

    def __init__(
        self,
        rpc: RpcClient,
        clock: Clock,
        *,
        config: SourceConfig | None = None,
        owned_client: httpx.AsyncClient | None = None,
    ) -> None:
        super().__init__(config or SourceConfig(name="solana_rpc", max_attempts=2), clock)
        self._rpc = rpc
        self._owned_client = owned_client

    @classmethod
    def keyless(
        cls,
        clock: Clock,
        *,
        endpoints: Sequence[str] = DEFAULT_ENDPOINTS,
        environ: Mapping[str, str] | None = None,
    ) -> SolanaRpcSource:
        """Build the keyless-first source; a named key, if present, rides along."""
        env = os.environ if environ is None else environ
        api_key = SecretStr(env.get(RPC_KEY_ENV, ""))
        client = httpx.AsyncClient()
        rpc = RpcClient(list(endpoints), client, clock, api_key=api_key)
        return cls(rpc, clock, owned_client=client)

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        method = request.get("method")
        params = request.get("params", [])
        if not isinstance(method, str) or not method:
            raise UpstreamError(self.name, "request", detail="method must be a non-empty string")
        if not isinstance(params, list):
            raise UpstreamError(self.name, "request", detail="params must be a list")
        try:
            return await self._rpc.call(method, list(params))
        except RpcError as exc:
            raise UpstreamError(self.name, "transport", detail=str(exc)) from exc
        except DataStale as exc:
            # The client raises DataStale when every endpoint returned a bad body.
            raise UpstreamError(self.name, "decode", detail=str(exc)) from exc

    async def aclose(self) -> None:
        if self._owned_client is not None:
            await self._owned_client.aclose()
            self._owned_client = None
