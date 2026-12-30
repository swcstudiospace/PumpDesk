"""Adapter fault-injection tests (W2/U2.2-U2.6).

Every adapter is driven through scripted transports: down (transport error),
slow/rate-limited (429 + Retry-After), garbage (undecodable or wrong-shape
payloads) and, for xai_grok, key absent. HTTP adapters run over
httpx.MockTransport; the portal adapter over a scripted FrameSource.
"""

from __future__ import annotations

import asyncio
import json
from collections.abc import AsyncIterator, Mapping
from contextlib import AbstractAsyncContextManager, asynccontextmanager
from typing import Any

import httpx
import pytest

from pumpgrok.core.datasource import HealthStatus
from pumpgrok.core.errors import DataStale
from pumpgrok.datafeed.source_grok import GROK_KEY_ENV, XaiGrokSource
from pumpgrok.datafeed.source_jupiter import JupiterSource
from pumpgrok.datafeed.source_portal import PumpPortalSource
from pumpgrok.datafeed.source_pumpfun import PumpfunRestSource
from pumpgrok.datafeed.source_rpc import SolanaRpcSource
from pumpgrok.tools.onchain.rpc import RpcClient

MINT = "So11111111111111111111111111111111111111112"
USDC = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"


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


def _client(handler: Any) -> httpx.AsyncClient:
    return httpx.AsyncClient(transport=httpx.MockTransport(handler))


# -- solana_rpc (U2.2) -------------------------------------------------------


def _rpc_source(handler: Any, clock: TickClock) -> SolanaRpcSource:
    client = _client(handler)
    rpc = RpcClient(["https://rpc.invalid"], client, clock)
    return SolanaRpcSource(rpc, clock, owned_client=client)


async def test_rpc_fetch_returns_result() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        body = json.loads(request.content)
        assert body["method"] == "getSlot"
        return httpx.Response(200, json={"jsonrpc": "2.0", "id": 1, "result": 4242})

    src = _rpc_source(handler, TickClock())
    value, fresh = await src.fetch({"method": "getSlot", "params": []}, max_age_s=30.0)
    assert value == 4242
    assert fresh.stale is False
    await src.aclose()


async def test_rpc_down_without_cache_is_data_stale() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(500, json={"error": "boom"})

    src = _rpc_source(handler, TickClock())
    with pytest.raises(DataStale):
        await src.fetch({"method": "getSlot", "params": []}, max_age_s=30.0)
    await src.aclose()


async def test_rpc_garbage_body_is_data_stale() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(200, text="this is not json")

    src = _rpc_source(handler, TickClock())
    with pytest.raises(DataStale):
        await src.fetch({"method": "getSlot", "params": []}, max_age_s=30.0)
    await src.aclose()


async def test_rpc_keyless_sends_no_key_header_and_named_key_does() -> None:
    from pumpgrok.datafeed.source_rpc import RPC_KEY_ENV

    clock = TickClock()
    keyless = SolanaRpcSource.keyless(clock, endpoints=["https://rpc.invalid"], environ={})
    assert keyless._rpc._headers() == {}
    await keyless.aclose()
    named = SolanaRpcSource.keyless(
        clock, endpoints=["https://rpc.invalid"], environ={RPC_KEY_ENV: "test-only"}
    )
    headers = named._rpc._headers()
    assert set(headers) == {"x-api-key"}  # the header NAME; the value is never asserted or logged
    await named.aclose()


# -- pumpfun_rest (U2.3) -----------------------------------------------------


async def test_pumpfun_coin_fetch() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        assert request.url.path == f"/coins/{MINT}"
        return httpx.Response(200, json={"mint": MINT, "name": "Example", "symbol": "EX"})

    clock = TickClock()
    src = PumpfunRestSource(clock, client=_client(handler))
    value, _ = await src.fetch({"kind": "coin", "mint": MINT}, max_age_s=30.0)
    assert value["symbol"] == "EX"
    await src.aclose()


async def test_pumpfun_429_backoff_then_success() -> None:
    calls = {"n": 0}

    def handler(request: httpx.Request) -> httpx.Response:
        calls["n"] += 1
        if calls["n"] == 1:
            return httpx.Response(429, headers={"retry-after": "1"}, json={})
        return httpx.Response(200, json=[{"mint": MINT}])

    clock = TickClock()
    src = PumpfunRestSource(clock, client=_client(handler))
    value, _ = await src.fetch({"kind": "coins", "limit": 5}, max_age_s=30.0)
    assert value == [{"mint": MINT}]
    assert calls["n"] == 2
    assert 1.0 in clock.slept
    await src.aclose()


async def test_pumpfun_garbage_shape_is_data_stale() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(200, json=["not", "a", "coin"])

    clock = TickClock()
    src = PumpfunRestSource(clock, client=_client(handler))
    with pytest.raises(DataStale):
        await src.fetch({"kind": "coin", "mint": MINT}, max_age_s=30.0)
    await src.aclose()


async def test_pumpfun_down_serves_stale_cache() -> None:
    state = {"down": False}

    def handler(request: httpx.Request) -> httpx.Response:
        if state["down"]:
            return httpx.Response(503, json={})
        return httpx.Response(200, json={"mint": MINT, "symbol": "EX"})

    clock = TickClock()
    src = PumpfunRestSource(clock, client=_client(handler))
    await src.fetch({"kind": "coin", "mint": MINT}, max_age_s=10.0)
    state["down"] = True
    clock.advance(60.0)
    value, fresh = await src.fetch({"kind": "coin", "mint": MINT}, max_age_s=10.0)
    assert value["symbol"] == "EX"
    assert fresh.stale is True
    assert (await src.health()).status is HealthStatus.DEGRADED
    await src.aclose()


# -- pumpportal_ws (U2.4) ----------------------------------------------------


class FakeFrameSource:
    """Scripted FrameSource: frames, then scripted errors, then silence."""

    def __init__(self, script: list[Any], *, block_when_empty: bool = False) -> None:
        self._script = list(script)
        self._block_when_empty = block_when_empty
        self.reconnects = 0

    async def next_frame(self) -> object:
        await asyncio.sleep(0)  # a real socket always yields; the fake must too
        if not self._script:
            if self._block_when_empty:
                await asyncio.sleep(3600)  # a live socket's silence; cancelled by aclose
            raise TimeoutError("silence")
        item = self._script.pop(0)
        if isinstance(item, BaseException):
            raise item
        return item

    async def reconnect(self) -> None:
        self.reconnects += 1


async def test_portal_frames_flow_to_fetch_and_cursor() -> None:
    clock = TickClock()
    frames = FakeFrameSource(
        [
            {"mint": MINT, "signature": "sig1", "txType": "create"},
            {"mint": MINT, "signature": "sig2", "txType": "trade"},
        ]
    )
    src = PumpPortalSource(clock, frames)
    assert await src.pump_once() is True
    assert await src.pump_once() is True
    value, _ = await src.fetch({"mint": MINT}, max_age_s=30.0)
    assert [f["signature"] for f in value["frames"]] == ["sig1", "sig2"]
    assert src.cursor == "sig2"
    assert (await src.health()).status is HealthStatus.OK


async def test_portal_reconnect_records_gap_never_fabricates() -> None:
    clock = TickClock()
    frames = FakeFrameSource(
        [
            {"mint": MINT, "signature": "sig1", "txType": "create"},
            ConnectionError("socket closed"),
            {"mint": MINT, "signature": "sig9", "txType": "trade"},
        ]
    )
    src = PumpPortalSource(clock, frames)
    await src.pump_once()
    assert await src.pump_once() is False  # the disconnect
    assert frames.reconnects == 1
    assert len(src.gaps) == 1
    assert src.gaps[0].last_signature == "sig1"
    await src.pump_once()
    value, _ = await src.fetch({"mint": MINT}, max_age_s=30.0)
    # Only the two genuinely observed frames exist; nothing was interpolated.
    assert [f["signature"] for f in value["frames"]] == ["sig1", "sig9"]


async def test_portal_silence_is_down_and_fetch_raises() -> None:
    clock = TickClock()
    frames = FakeFrameSource([], block_when_empty=True)
    src = PumpPortalSource(clock, frames, down_after_s=30.0)
    await src.start()
    clock.advance(60.0)  # started 60 s ago, no frame ever: beyond the DOWN budget
    assert (await src.health()).status is HealthStatus.DOWN
    with pytest.raises(DataStale):
        await src.fetch({"mint": MINT}, max_age_s=30.0)
    await src.aclose()


async def test_portal_unseen_mint_is_data_stale() -> None:
    clock = TickClock()
    src = PumpPortalSource(clock, FakeFrameSource([{"mint": MINT, "signature": "s"}]))
    await src.pump_once()
    with pytest.raises(DataStale):
        await src.fetch({"mint": USDC}, max_age_s=30.0)


# -- jupiter (U2.5) ----------------------------------------------------------

_QUOTE = {
    "inputMint": MINT,
    "outputMint": USDC,
    "inAmount": "1000000",
    "outAmount": "250000",
    "otherAmountThreshold": "247500",
    "slippageBps": 50,
    "priceImpact": "1.5",
    "routePlan": [{"swapInfo": {"label": "Raydium"}, "percent": 100}],
    "router": "metis",
    "requestId": "req-1",
}


async def test_jupiter_quote_maps_price_impact_ratio() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(200, json=_QUOTE)

    clock = TickClock()
    src = JupiterSource(clock, client=_client(handler))
    value, _ = await src.fetch(
        {"input_mint": MINT, "output_mint": USDC, "amount": 1_000_000, "slippage_bps": 50},
        max_age_s=15.0,
    )
    assert value["outAmount"] == "250000"
    assert value["priceImpactRatio"] == pytest.approx(0.015)  # v2 points -> ratio
    assert "raw" not in value
    await src.aclose()


async def test_jupiter_refusal_is_data_stale() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(400, json={"error": "bad pair"})

    clock = TickClock()
    src = JupiterSource(clock, client=_client(handler))
    with pytest.raises(DataStale):
        await src.fetch(
            {"input_mint": MINT, "output_mint": USDC, "amount": 10, "slippage_bps": 50},
            max_age_s=15.0,
        )
    await src.aclose()


# -- xai_grok (U2.6) ---------------------------------------------------------


async def test_grok_absent_key_disables_with_named_reason() -> None:
    clock = TickClock()
    src = XaiGrokSource(clock, environ={})
    with pytest.raises(DataStale) as caught:
        await src.fetch({"text": "to the moon"}, max_age_s=60.0)
    assert GROK_KEY_ENV in str(caught.value)
    health = await src.health()
    assert health.status is HealthStatus.DOWN
    assert health.detail is not None and GROK_KEY_ENV in health.detail
    await src.aclose()


async def test_grok_present_key_parses_signal() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        assert request.headers["authorization"].startswith("Bearer ")
        content = json.dumps({"sentiment": 0.5, "confidence": 0.8, "summary": "bullish"})
        return httpx.Response(
            200, json={"choices": [{"message": {"content": content}}]}
        )

    clock = TickClock()
    src = XaiGrokSource(clock, client=_client(handler), environ={GROK_KEY_ENV: "test-only"})
    value, _ = await src.fetch({"text": "dev doxxed, volume spiking"}, max_age_s=60.0)
    assert value == {"sentiment": 0.5, "confidence": 0.8, "summary": "bullish"}
    await src.aclose()


async def test_grok_garbage_reply_is_data_stale() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        return httpx.Response(200, json={"choices": [{"message": {"content": "no json here"}}]})

    clock = TickClock()
    src = XaiGrokSource(clock, client=_client(handler), environ={GROK_KEY_ENV: "test-only"})
    with pytest.raises(DataStale):
        await src.fetch({"text": "anything"}, max_age_s=60.0)
    await src.aclose()


async def test_grok_out_of_range_signal_is_data_stale() -> None:
    def handler(request: httpx.Request) -> httpx.Response:
        content = json.dumps({"sentiment": 7.0, "confidence": 0.5, "summary": "impossible"})
        return httpx.Response(200, json={"choices": [{"message": {"content": content}}]})

    clock = TickClock()
    src = XaiGrokSource(clock, client=_client(handler), environ={GROK_KEY_ENV: "test-only"})
    with pytest.raises(DataStale):
        await src.fetch({"text": "anything"}, max_age_s=60.0)
    await src.aclose()


def test_adapters_satisfy_the_frozen_protocol_shape() -> None:
    """Structural check: every adapter carries the protocol's members."""
    from pumpgrok.core.datasource import DataSource

    clock = TickClock()
    sources: list[Any] = [
        _rpc_source(lambda r: httpx.Response(200, json={}), clock),
        PumpfunRestSource(clock, client=_client(lambda r: httpx.Response(200, json={}))),
        PumpPortalSource(clock, FakeFrameSource([])),
        JupiterSource(clock, client=_client(lambda r: httpx.Response(200, json={}))),
        XaiGrokSource(clock, environ={}),
    ]
    for src in sources:
        assert isinstance(src, DataSource), type(src)
        assert src.name in ("solana_rpc", "pumpfun_rest", "pumpportal_ws", "jupiter", "xai_grok")


async def test_portal_background_loop_smoke() -> None:
    """start()/aclose() drive the pump without manual pump_once calls."""
    clock = TickClock()
    frames = FakeFrameSource([{"mint": MINT, "signature": "bg1", "txType": "create"}])
    src = PumpPortalSource(clock, frames)
    await src.start()
    for _ in range(50):
        if src.cursor == "bg1":
            break
        await asyncio.sleep(0)
    await src.aclose()
    assert src.cursor == "bg1"
