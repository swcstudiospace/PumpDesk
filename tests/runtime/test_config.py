"""Wave 4 U4.2 — runtime configuration: defaults sized to the Muse
machine, environment overrides, and fail-closed validation."""

from __future__ import annotations

from pathlib import Path

import pytest

from pumpgrok.runtime.config import ENV_PREFIX, RuntimeConfig, RuntimeConfigError


def _config(tmp_path: Path, **overrides: object) -> RuntimeConfig:
    base: dict[str, object] = {
        "state_dir": tmp_path / "state",
        "log_dir": tmp_path / "logs",
    }
    base.update(overrides)
    return RuntimeConfig(**base)  # type: ignore[arg-type]


def test_defaults_are_valid_and_machine_sized(tmp_path: Path) -> None:
    config = _config(tmp_path)
    config.validate()
    assert config.strategy_id == "momentum_breakout"
    assert config.max_steps == 500
    assert config.memory_max_bytes == 1 << 30
    assert config.cpu_quota_percent == 100
    assert config.ledger_path == config.state_dir / "paper-ledger.sqlite"
    assert config.status_path == config.state_dir / "status.json"
    # The coded strategy parameters stay inside the risk budget's cap:
    # size 50_000_000 is below the 2 percent cap on 10 SOL of paper equity.
    assert config.params_dict()["size_lamports"] < 200_000_000


def test_validate_refuses_non_positive_bounds(tmp_path: Path) -> None:
    with pytest.raises(RuntimeConfigError, match="max_steps"):
        _config(tmp_path, max_steps=0).validate()
    with pytest.raises(RuntimeConfigError, match="max_seconds"):
        _config(tmp_path, max_seconds=0.0).validate()
    with pytest.raises(RuntimeConfigError, match="tick_interval_s"):
        _config(tmp_path, tick_interval_s=-1.0).validate()
    with pytest.raises(RuntimeConfigError, match="disk_max_bytes"):
        _config(tmp_path, disk_max_bytes=0).validate()


def test_validate_refuses_unknown_strategy(tmp_path: Path) -> None:
    with pytest.raises(RuntimeConfigError, match="unknown strategy_id"):
        _config(tmp_path, strategy_id="not_a_strategy").validate()


def test_from_env_reads_overrides(tmp_path: Path) -> None:
    env = {
        ENV_PREFIX + "STATE_DIR": str(tmp_path / "s"),
        ENV_PREFIX + "LOG_DIR": str(tmp_path / "l"),
        ENV_PREFIX + "TAPE_RECORDS": str(tmp_path / "tape.json"),
        ENV_PREFIX + "MAX_STEPS": "25",
        ENV_PREFIX + "MAX_SECONDS": "60",
        ENV_PREFIX + "TICK_INTERVAL_S": "0",
    }
    config = RuntimeConfig.from_env(env)
    assert config.state_dir == tmp_path / "s"
    assert config.log_dir == tmp_path / "l"
    assert config.tape_records_path == tmp_path / "tape.json"
    assert config.max_steps == 25
    assert config.max_seconds == 60.0
    assert config.tick_interval_s == 0.0


def test_from_env_names_a_malformed_variable(tmp_path: Path) -> None:
    env = {ENV_PREFIX + "MAX_STEPS": "five hundred"}
    with pytest.raises(RuntimeConfigError, match="MAX_STEPS"):
        RuntimeConfig.from_env(env)
