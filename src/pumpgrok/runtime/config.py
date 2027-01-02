"""Configuration for the Muse-machine paper runtime (Wave 4, U4.2).

The runtime's operational parameters live here as configuration, sized to
the Muse machine by default (a small shared VM, ~1.5 vCPU, ~8 GiB, per
the Wave 1 census). Safety parameters do NOT live here: sizing and the
daily-loss halt are the risk budget's coded constants (Wave 3), and this
module never overrides them — it only bounds the machine the paper
session runs on: how many steps, how long, how much memory, CPU and disk
the run may consume, and where its state and logs live.

Every value is overridable through the environment under the
``PUMPGROK_RUNTIME__`` prefix (the systemd unit sets the state and log
directories and the run bounds that way). Validation is fail-closed: a
bound that is not positive, a directory that cannot be named, or a
strategy id the registry does not know is a configuration error, never a
default silently widened.
"""

from __future__ import annotations

import math
import os
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path

from pumpgrok.strategies.registry import is_known_strategy

__all__ = ["ENV_PREFIX", "RuntimeConfig", "RuntimeConfigError"]

ENV_PREFIX = "PUMPGROK_RUNTIME__"

#: The unit file's MemoryMax, mirrored here so the status surface can
#: report the bound the kernel enforces next to the usage it measures.
DEFAULT_MEMORY_MAX_BYTES = 1 << 30
#: The unit file's CPUQuota, mirrored the same way.
DEFAULT_CPU_QUOTA_PERCENT = 100
#: State-directory growth bound: ledger + status + tape must stay inside
#: this on a shared machine; a breach stops the run loudly (U4.2).
DEFAULT_DISK_MAX_BYTES = 512 << 20


class RuntimeConfigError(ValueError):
    """A runtime configuration value is missing, malformed or unsafe."""


def _default_state_dir() -> Path:
    return Path.home() / ".local" / "state" / "pumpgrok-paper"


@dataclass(frozen=True)
class RuntimeConfig:
    """One bounded paper run's operational configuration."""

    state_dir: Path
    log_dir: Path
    tape_records_path: Path | None = None
    strategy_id: str = "momentum_breakout"
    strategy_params: tuple[tuple[str, int], ...] = (
        ("breakout_bps", 1000),
        ("size_lamports", 50_000_000),
    )
    max_steps: int = 500
    max_seconds: float = 900.0
    tick_interval_s: float = 0.25
    max_age_s: float = 120.0
    memory_max_bytes: int = DEFAULT_MEMORY_MAX_BYTES
    cpu_quota_percent: int = DEFAULT_CPU_QUOTA_PERCENT
    disk_max_bytes: int = DEFAULT_DISK_MAX_BYTES

    @property
    def ledger_path(self) -> Path:
        return self.state_dir / "paper-ledger.sqlite"

    @property
    def status_path(self) -> Path:
        return self.state_dir / "status.json"

    def params_dict(self) -> dict[str, int]:
        return dict(self.strategy_params)

    def _validate_durations(self) -> None:
        for name, value in (
            ("max_seconds", self.max_seconds),
            ("tick_interval_s", self.tick_interval_s),
            ("max_age_s", self.max_age_s),
        ):
            if not math.isfinite(value):
                raise RuntimeConfigError(f"{name} must be finite, got {value!r}")
        if self.max_seconds <= 0:
            raise RuntimeConfigError(f"max_seconds must be > 0, got {self.max_seconds}")
        if self.tick_interval_s < 0:
            raise RuntimeConfigError(f"tick_interval_s must be >= 0, got {self.tick_interval_s}")
        if self.max_age_s <= 0:
            raise RuntimeConfigError(f"max_age_s must be > 0, got {self.max_age_s}")

    def _validate_bounds(self) -> None:
        for name, value in (
            ("memory_max_bytes", self.memory_max_bytes),
            ("cpu_quota_percent", self.cpu_quota_percent),
            ("disk_max_bytes", self.disk_max_bytes),
        ):
            if value <= 0:
                raise RuntimeConfigError(f"{name} must be > 0, got {value}")

    def validate(self) -> None:
        """Refuse an unsafe configuration, naming the offending field."""
        if self.max_steps < 1:
            raise RuntimeConfigError(f"max_steps must be >= 1, got {self.max_steps}")
        self._validate_durations()
        self._validate_bounds()
        if not is_known_strategy(self.strategy_id):
            raise RuntimeConfigError(f"unknown strategy_id: {self.strategy_id!r}")

    @classmethod
    def from_env(cls, env: Mapping[str, str] | None = None) -> RuntimeConfig:
        """Build the configuration from PUMPGROK_RUNTIME__* variables.

        Absent variables take the defaults sized to the Muse machine; a
        present but malformed variable is a configuration error naming
        the variable, never a silent fallback.
        """
        source = os.environ if env is None else env

        def text(key: str) -> str | None:
            value = source.get(ENV_PREFIX + key)
            return value if value not in (None, "") else None

        def integer(key: str, default: int) -> int:
            raw = text(key)
            if raw is None:
                return default
            try:
                return int(raw)
            except ValueError:
                raise RuntimeConfigError(
                    f"{ENV_PREFIX}{key} must be an integer, got {raw!r}"
                ) from None

        def floating(key: str, default: float) -> float:
            raw = text(key)
            if raw is None:
                return default
            try:
                return float(raw)
            except ValueError:
                raise RuntimeConfigError(
                    f"{ENV_PREFIX}{key} must be a number, got {raw!r}"
                ) from None

        state_raw = text("STATE_DIR")
        state_dir = Path(state_raw).expanduser() if state_raw else _default_state_dir()
        log_raw = text("LOG_DIR")
        log_dir = Path(log_raw).expanduser() if log_raw else state_dir / "logs"
        tape_raw = text("TAPE_RECORDS")
        strategy_raw = text("STRATEGY_ID")
        config = cls(
            state_dir=state_dir,
            log_dir=log_dir,
            tape_records_path=Path(tape_raw).expanduser() if tape_raw else None,
            strategy_id=strategy_raw if strategy_raw else "momentum_breakout",
            max_steps=integer("MAX_STEPS", 500),
            max_seconds=floating("MAX_SECONDS", 900.0),
            tick_interval_s=floating("TICK_INTERVAL_S", 0.25),
            max_age_s=floating("MAX_AGE_S", 120.0),
            memory_max_bytes=integer("MEMORY_MAX_BYTES", DEFAULT_MEMORY_MAX_BYTES),
            cpu_quota_percent=integer("CPU_QUOTA_PERCENT", DEFAULT_CPU_QUOTA_PERCENT),
            disk_max_bytes=integer("DISK_MAX_BYTES", DEFAULT_DISK_MAX_BYTES),
        )
        config.validate()
        return config
