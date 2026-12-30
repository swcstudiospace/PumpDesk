"""xai_grok adapter: Grok as a classified signal source (U2.6).

Grok is a *signal* source in the layer, not a market data source: its fetch
takes ``{"text": <text to classify>}`` and returns a bounded signal dict
``{"sentiment": -1..1, "confidence": 0..1, "summary": str}`` parsed from the
model's JSON reply. It lands last and blocks nothing: consumers treat its
absence exactly like any other source's DataStale.

Key posture (the wave's rule): the key is named by env-var NAME only,
``PUMPGROK_GROK__API_KEY``. Absent key = the source is disabled with that
reason named in its health and in every fetch's DataStale; no key value is
ever logged or carried in an error. With a key present, calls go to the xAI
chat-completions endpoint with the key as a bearer header.
"""

from __future__ import annotations

import json
import os
from collections.abc import Mapping
from typing import Any

import httpx
from pydantic import SecretStr

from pumpgrok.datafeed.framework import (
    BaseDataSource,
    HttpJsonClient,
    SourceConfig,
    UpstreamError,
)
from pumpgrok.replay.clock import Clock

#: Env-var NAME for the xAI key (the value is read once, here, as a SecretStr).
GROK_KEY_ENV = "PUMPGROK_GROK__API_KEY"
API_URL = "https://api.x.ai/v1/chat/completions"
DEFAULT_MODEL = "grok-4-1-fast-non-reasoning"

_SYSTEM = (
    "You classify one piece of market text. Reply with JSON only: "
    '{"sentiment": <float -1..1>, "confidence": <float 0..1>, "summary": <one sentence>}.'
)


def grok_config(environ: Mapping[str, str] | None = None) -> SourceConfig:
    """Config for the source: disabled with a named reason when the key is absent."""
    env = os.environ if environ is None else environ
    if env.get(GROK_KEY_ENV):
        return SourceConfig(name="xai_grok", requests_per_minute=30.0, default_max_age_s=300.0)
    return SourceConfig(
        name="xai_grok",
        enabled=False,
        disabled_reason=f"{GROK_KEY_ENV} not set",
        default_max_age_s=300.0,
    )


class XaiGrokSource(BaseDataSource):
    """Signal source over the xAI chat-completions endpoint."""

    def __init__(
        self,
        clock: Clock,
        *,
        client: httpx.AsyncClient | None = None,
        environ: Mapping[str, str] | None = None,
        config: SourceConfig | None = None,
        api_url: str = API_URL,
        model: str = DEFAULT_MODEL,
    ) -> None:
        env = os.environ if environ is None else environ
        super().__init__(config or grok_config(env), clock)
        self._owned = client is None
        self._client = client or httpx.AsyncClient()
        self._http = HttpJsonClient(self._client, source=self.name, timeout_s=30.0)
        self._api_key = SecretStr(env.get(GROK_KEY_ENV, ""))
        self._api_url = api_url
        self._model = model

    async def _fetch_upstream(self, request: Mapping[str, Any]) -> Any:
        text = request.get("text")
        if not isinstance(text, str) or not text.strip():
            raise UpstreamError(self.name, "request", detail="text must be a non-empty string")
        payload = {
            "model": self._model,
            "messages": [
                {"role": "system", "content": _SYSTEM},
                {"role": "user", "content": text[:4000]},
            ],
            "temperature": 0,
        }
        headers = {"authorization": f"Bearer {self._api_key.get_secret_value()}"}
        data = await self._http.post_json(self._api_url, payload, headers=headers)
        return _parse_signal(self.name, data)

    async def aclose(self) -> None:
        if self._owned:
            await self._client.aclose()


def _parse_signal(source: str, data: Any) -> dict[str, Any]:
    """Extract and validate the signal JSON from one chat-completions reply."""
    try:
        content = data["choices"][0]["message"]["content"]
        parsed = json.loads(content)
        sentiment = float(parsed["sentiment"])
        confidence = float(parsed["confidence"])
        summary = str(parsed["summary"])
    except (KeyError, IndexError, TypeError, ValueError) as exc:
        raise UpstreamError(source, "decode", detail="reply is not a signal object") from exc
    if not -1.0 <= sentiment <= 1.0 or not 0.0 <= confidence <= 1.0:
        raise UpstreamError(source, "decode", detail="signal values out of range")
    return {"sentiment": sentiment, "confidence": confidence, "summary": summary}
