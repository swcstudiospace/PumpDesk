"""U3.3 differential parity: old Python strategies vs the Rattle host.

Drives the Python strategies (imported from src/pumpgrok) and the
compiled pd-strategies host over identical tick streams and asserts the
emitted intent lists are identical — strategy id, side, mint,
size_lamports and the exact reason string — and that invalid
definitions are refused by both sides (Python ValueError, host nonzero
exit).

The suite skips cleanly unless the host can be built or found: when
PD_RATTLE_LIB_DIR is set (or the estate default path exists) and the
rattle wrapper is present, a session fixture builds strategies/
pd-strategies via strategies/build.sh. On CI there is no Rattle
toolchain and every test here skips, like the estate's GSD_TOOLS
pattern. On Texas the suite must run un-skipped.
"""

from __future__ import annotations

import json
import os
import subprocess
from dataclasses import asdict, replace
from pathlib import Path
from typing import Any

import pytest

from pumpgrok.strategies.allocation import Allocation
from pumpgrok.strategies.base import bounds_for
from pumpgrok.strategies.flow import (
    BondingCurveMomentumStrategy,
    BuyerAccelerationStrategy,
    CombinedFlowStrategy,
    TradeFlowImbalanceStrategy,
)
from pumpgrok.strategies.mean_reversion import MeanReversionStrategy
from pumpgrok.strategies.momentum_breakout import MomentumBreakoutStrategy
from pumpgrok.strategies.new_launch_sniper import NewLaunchSniperStrategy
from pumpgrok.strategies.runtime import StrategyRuntime
from pumpgrok.strategies.tape import Tape, Tick, load_tape

REPO = Path(__file__).resolve().parents[2]
STRATEGIES_DIR = REPO / "strategies"
DEFAULT_LIB_DIR = Path(
    "/data/dev/scratch/pumpdesk-actuarial-rewrite-2027-01-02/"
    "gsd-pstack-rattle/rattle/bazel-bin/external/rattle+/library"
)
DEFAULT_RATTLE = Path("/data/dev/rattle/bin/rattle")
DEFAULT_RUNNER = Path("/data/dev/rattle/bin/run-x86-64-v3")
FIXTURES = REPO / "tests" / "fixtures" / "replay"

FACTORIES: dict[str, Any] = {
    "momentum_breakout": MomentumBreakoutStrategy,
    "mean_reversion": MeanReversionStrategy,
    "new_launch_sniper": NewLaunchSniperStrategy,
    "trade_flow_imbalance": TradeFlowImbalanceStrategy,
    "buyer_acceleration": BuyerAccelerationStrategy,
    "bonding_curve_momentum": BondingCurveMomentumStrategy,
    "combined_flow": CombinedFlowStrategy,
}


@pytest.fixture(scope="session")
def host_bin() -> Path:
    """Build (or find) the pd-strategies binary; skip when impossible."""
    override = os.environ.get("PD_STRATEGIES_BIN")
    if override and Path(override).exists():
        return Path(override)
    binary = STRATEGIES_DIR / "pd-strategies"
    if binary.exists() and os.environ.get("PD_STRATEGIES_REBUILD") != "1":
        return binary
    lib_dir = Path(os.environ.get("PD_RATTLE_LIB_DIR", str(DEFAULT_LIB_DIR)))
    rattle = Path(os.environ.get("PD_RATTLE", str(DEFAULT_RATTLE)))
    if not (lib_dir.exists() and rattle.exists() and (STRATEGIES_DIR / "build.sh").exists()):
        pytest.skip("no Rattle toolchain available to build pd-strategies")
    env = dict(os.environ)
    env["PD_RATTLE_LIB_DIR"] = str(lib_dir)
    env["PD_RATTLE"] = str(rattle)
    proc = subprocess.run(
        ["sh", str(STRATEGIES_DIR / "build.sh")],
        capture_output=True,
        text=True,
        timeout=1200,
        env=env,
        check=False,
    )
    if proc.returncode != 0 or not binary.exists():
        pytest.skip(f"pd-strategies build failed: {proc.stderr[-500:]}")
    return binary


def _runner() -> list[str]:
    configured = os.environ.get("PD_RATTLE_RUNNER")
    if configured:
        return configured.split()
    if DEFAULT_RUNNER.exists():
        return [str(DEFAULT_RUNNER)]
    return []


def _host_run(host_bin: Path, sid: str, params: Any, ticks: list[Tick], tmp_path: Path) -> Any:
    params_file = tmp_path / "params.json"
    params_file.write_text(json.dumps(params), encoding="utf-8")
    ticks_file = tmp_path / "ticks.jsonl"
    ticks_file.write_text(
        "".join(json.dumps(asdict(tick)) + "\n" for tick in ticks), encoding="utf-8"
    )
    return subprocess.run(
        [*_runner(), str(host_bin), sid, str(params_file), str(ticks_file)],
        capture_output=True,
        text=True,
        timeout=300,
        check=False,
    )


def _host_intents(host_bin: Path, sid: str, params: Any, ticks: list[Tick], tmp_path: Path) -> list:
    proc = _host_run(host_bin, sid, params, ticks, tmp_path)
    assert proc.returncode == 0, f"host refused a valid run: {proc.stderr}"
    return [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]


def _python_intents(sid: str, params: dict, ticks: list[Tick]) -> list:
    strategy = FACTORIES[sid](params)
    allocation = Allocation(10**12, {sid: 10**12})
    runtime = StrategyRuntime(Tape.from_ticks(list(ticks)), {sid: strategy}, allocation)
    return [
        {
            "strategy_id": intent.strategy_id,
            "side": intent.side,
            "mint": intent.mint,
            "size_lamports": intent.size_lamports,
            "reason": intent.reason,
        }
        for intent in runtime.run()
    ]


def assert_parity(
    host_bin: Path, sid: str, params: dict, ticks: list[Tick], tmp_path: Path
) -> list:
    expected = _python_intents(sid, params, ticks)
    actual = _host_intents(host_bin, sid, params, ticks, tmp_path)
    assert actual == expected
    return expected


# ------------------------------------------------------------ fixtures ---


def test_fixture_breakout(host_bin: Path, tmp_path: Path) -> None:
    ticks = list(load_tape(FIXTURES / "strat-breakout").ticks)
    intents = assert_parity(host_bin, "momentum_breakout", {"breakout_bps": 1000}, ticks, tmp_path)
    assert len(intents) == 1
    assert intents[0]["mint"] == "BreakMint1111111111111111111111111111111"


def test_fixture_launch(host_bin: Path, tmp_path: Path) -> None:
    ticks = list(load_tape(FIXTURES / "strat-launch").ticks)
    intents = assert_parity(
        host_bin, "new_launch_sniper", {"max_age_seconds": 600}, ticks, tmp_path
    )
    assert len(intents) == 1
    assert intents[0]["mint"] == "LaunchMint2222222222222222222222222222222"


def test_fixture_reversion(host_bin: Path, tmp_path: Path) -> None:
    ticks = list(load_tape(FIXTURES / "strat-reversion").ticks)
    intents = assert_parity(host_bin, "mean_reversion", {"deviation_bps": 1000}, ticks, tmp_path)
    assert len(intents) == 1
    assert intents[0]["mint"] == "RevMint333333333333333333333333333333333"


# ------------------------------------------------------- momentum_breakout ---


def test_breakout_boundary_and_below(host_bin: Path, tmp_path: Path) -> None:
    params = {"breakout_bps": 1000}
    below = [Tick(1.0, "M", 100_000), Tick(2.0, "M", 109_999)]
    at = [Tick(1.0, "M", 100_000), Tick(2.0, "M", 110_000)]
    assert assert_parity(host_bin, "momentum_breakout", params, below, tmp_path) == []
    assert len(assert_parity(host_bin, "momentum_breakout", params, at, tmp_path)) == 1


def test_breakout_fires_once_and_per_mint(host_bin: Path, tmp_path: Path) -> None:
    params = {"breakout_bps": 1000}
    ticks = [
        Tick(1.0, "M", 100_000),
        Tick(2.0, "M", 120_000),
        Tick(3.0, "M", 200_000),
        Tick(3.5, "N", 50_000),
        Tick(4.0, "N", 60_000),
    ]
    intents = assert_parity(host_bin, "momentum_breakout", params, ticks, tmp_path)
    assert [i["mint"] for i in intents] == ["M", "N"]


def test_breakout_no_fire_flat_and_custom_size(host_bin: Path, tmp_path: Path) -> None:
    flat = [Tick(1.0, "M", 100_000), Tick(2.0, "M", 100_000), Tick(3.0, "M", 99_000)]
    assert assert_parity(host_bin, "momentum_breakout", {"breakout_bps": 100}, flat, tmp_path) == []
    params = {"breakout_bps": 100, "size_lamports": 200_000_000}
    ticks = [Tick(1.0, "M", 100_000), Tick(2.0, "M", 120_000)]
    intents = assert_parity(host_bin, "momentum_breakout", params, ticks, tmp_path)
    assert [i["size_lamports"] for i in intents] == [200_000_000]


# --------------------------------------------------------- mean_reversion ---


def _reversion_ticks(third: int) -> list[Tick]:
    return [Tick(1.0, "M", 10_000), Tick(2.0, "M", 10_100), Tick(3.0, "M", third)]


def test_reversion_boundary_and_below(host_bin: Path, tmp_path: Path) -> None:
    params = {"deviation_bps": 1000}
    assert assert_parity(host_bin, "mean_reversion", params, _reversion_ticks(9046), tmp_path) == []
    fired = assert_parity(host_bin, "mean_reversion", params, _reversion_ticks(9045), tmp_path)
    assert len(fired) == 1


def test_reversion_short_history_and_fire_once(host_bin: Path, tmp_path: Path) -> None:
    params = {"deviation_bps": 1000}
    assert (
        assert_parity(host_bin, "mean_reversion", params, _reversion_ticks(1)[:1], tmp_path) == []
    )
    assert (
        assert_parity(host_bin, "mean_reversion", params, _reversion_ticks(1)[:2], tmp_path) == []
    )
    ticks = [
        Tick(1.0, "M", 10_000),
        Tick(2.0, "M", 10_100),
        Tick(3.0, "M", 9_000),
        Tick(4.0, "M", 5_000),
    ]
    assert len(assert_parity(host_bin, "mean_reversion", params, ticks, tmp_path)) == 1


# ------------------------------------------------------- new_launch_sniper ---


def test_sniper_age_bound(host_bin: Path, tmp_path: Path) -> None:
    params = {"max_age_seconds": 600}
    at = [Tick(700.0, "M", 1000, created_ts=100.0)]
    past = [Tick(701.0, "M", 1000, created_ts=100.0)]
    assert len(assert_parity(host_bin, "new_launch_sniper", params, at, tmp_path)) == 1
    assert assert_parity(host_bin, "new_launch_sniper", params, past, tmp_path) == []


def test_sniper_missing_created_and_fire_once(host_bin: Path, tmp_path: Path) -> None:
    params = {"max_age_seconds": 600}
    no_created = [Tick(150.0, "M", 1000), Tick(160.0, "M", 1000)]
    assert assert_parity(host_bin, "new_launch_sniper", params, no_created, tmp_path) == []
    twice = [Tick(150.0, "M", 1000, created_ts=100.0), Tick(160.0, "M", 1000, created_ts=100.0)]
    assert len(assert_parity(host_bin, "new_launch_sniper", params, twice, tmp_path)) == 1
    # Creation in the future clamps the age to 0.0, inside a zero window.
    future = [Tick(50.0, "M", 1000, created_ts=100.0)]
    fired = assert_parity(host_bin, "new_launch_sniper", {"max_age_seconds": 0}, future, tmp_path)
    assert len(fired) == 1
    assert fired[0]["reason"] == "early window age 0.0s <= 0s"


# ---------------------------------------------------- trade_flow_imbalance ---


def _flow_tick(ts: int, buy: int, sell: int) -> Tick:
    return Tick(ts, "A", 1, buy_lamports=buy, sell_lamports=sell)


def test_imbalance_boundary_below_and_fire_once(host_bin: Path, tmp_path: Path) -> None:
    params = {"window_seconds": 30, "imbalance_bps": 3000}
    base = [_flow_tick(0, 0, 9999), _flow_tick(10, 10, 0), _flow_tick(20, 0, 7)]
    assert assert_parity(host_bin, "trade_flow_imbalance", params, base, tmp_path) == []
    below = [*base, _flow_tick(30, 2, 0)]
    assert assert_parity(host_bin, "trade_flow_imbalance", params, below, tmp_path) == []
    at = [*base, _flow_tick(30, 3, 0), _flow_tick(40, 100, 0)]
    intents = assert_parity(host_bin, "trade_flow_imbalance", params, at, tmp_path)
    assert len(intents) == 1
    assert intents[0]["reason"] == "buy imbalance 3000bps"


def test_imbalance_gap_clears_and_missing_amounts_clear(host_bin: Path, tmp_path: Path) -> None:
    params = {"window_seconds": 30, "imbalance_bps": 3000}
    gapped = [
        _flow_tick(0, 100, 0),
        _flow_tick(10, 100, 0),
        _flow_tick(20, 100, 0),
        _flow_tick(100, 100, 0),
        _flow_tick(110, 100, 0),
    ]
    assert assert_parity(host_bin, "trade_flow_imbalance", params, gapped, tmp_path) == []
    missing = [_flow_tick(0, 100, 0), Tick(15, "A", 1), _flow_tick(30, 100, 0)]
    assert assert_parity(host_bin, "trade_flow_imbalance", params, missing, tmp_path) == []
    zero = [_flow_tick(t, 0, 0) for t in range(40)]
    assert assert_parity(host_bin, "trade_flow_imbalance", params, zero, tmp_path) == []


# ------------------------------------------------------ buyer_acceleration ---


@pytest.mark.parametrize(
    ("counts", "fires"),
    [
        ([1, 2, 3, 4, 9], True),
        ([1, 2, 3, 4, 7], True),  # extra exactly at the threshold of 2
        ([1, 2, 3, 4, 6], False),  # extra one below the threshold
        ([1, 4, 3, 4, 9], False),  # buyer-count decrease resets
        ([1, None, 3, 4, 9], False),  # missing buyers clears the window
    ],
)
def test_acceleration_cases(host_bin: Path, counts: list, fires: bool, tmp_path: Path) -> None:
    params = {"window_seconds": 30, "extra_buyers": 2}
    ticks = [Tick(i * 15, "A", 1, buyers=n) for i, n in enumerate(counts)]
    intents = assert_parity(host_bin, "buyer_acceleration", params, ticks, tmp_path)
    assert (len(intents) == 1) is fires


def test_acceleration_gap_then_refire_window(host_bin: Path, tmp_path: Path) -> None:
    params = {"window_seconds": 30, "extra_buyers": 2}
    gapped = [Tick(i * 15, "A", 1, buyers=n) for i, n in enumerate([1, 2, 3, 4, 6])]
    gapped += [Tick(100 + i * 15, "A", 1, buyers=n) for i, n in enumerate([1, 2, 3, 4, 9])]
    intents = assert_parity(host_bin, "buyer_acceleration", params, gapped, tmp_path)
    assert len(intents) == 1  # only the post-gap full two-window span fires


# ------------------------------------------------- bonding_curve_momentum ---


def test_curve_threshold_exactness(host_bin: Path, tmp_path: Path) -> None:
    params = {"window_seconds": 30, "progress_bps": 50}
    start = Tick(0, "A", 1, curve_progress=0.1)
    middle = Tick(15, "A", 100, curve_progress=0.103)
    at = Tick(30, "A", 1, curve_progress=0.105)
    intents = assert_parity(
        host_bin, "bonding_curve_momentum", params, [start, middle, at], tmp_path
    )
    assert len(intents) == 1
    assert intents[0]["reason"] == "curve advanced 50bps"
    # 0.10499 is 49.9bps of progress: Decimal truncation gives 49, no fire.
    below = replace(at, curve_progress=0.10499)
    assert (
        assert_parity(host_bin, "bonding_curve_momentum", params, [start, middle, below], tmp_path)
        == []
    )
    for value in (None, 0.09, 1.0):
        changed = replace(at, curve_progress=value)
        assert (
            assert_parity(
                host_bin, "bonding_curve_momentum", params, [start, middle, changed], tmp_path
            )
            == []
        )


# ------------------------------------------------------------ combined_flow ---


def _combined_ticks() -> list[Tick]:
    return [
        Tick(
            t,
            "A",
            price,
            buyers=count,
            curve_progress=curve,
            buy_lamports=500_000_000,
            sell_lamports=100_000_000,
        )
        for t, count, price, curve in [
            (0, 1, 10000, 0.10),
            (15, 2, 10000, 0.10),
            (30, 3, 10000, 0.10),
            (45, 4, 10100, 0.101),
            (60, 7, 10350, 0.105),
        ]
    ]


def test_combined_fires_and_partial_signals_do_not(host_bin: Path, tmp_path: Path) -> None:
    params = {
        "window_seconds": 30,
        "imbalance_bps": 3000,
        "extra_buyers": 2,
        "progress_bps": 50,
        "min_buy_lamports": 1000000000,
        "min_move_bps": 350,
    }
    ticks = _combined_ticks()
    intents = assert_parity(host_bin, "combined_flow", params, ticks, tmp_path)
    assert len(intents) == 1
    assert intents[0]["reason"] == "flow 6666bps, extra buyers 2, curve 50bps, move 350bps"
    last = ticks[-1]
    for bad in [
        replace(last, buyers=6),
        replace(last, buyers=2),
        replace(last, price_lamports=10349),
        replace(last, curve_progress=0.1049),
        replace(last, buy_lamports=499_999_999),
        replace(last, sell_lamports=900_000_000),
        replace(last, curve_progress=1),
        replace(last, buyers=None),
    ]:
        assert assert_parity(host_bin, "combined_flow", params, [*ticks[:-1], bad], tmp_path) == []


def test_combined_gap_clears(host_bin: Path, tmp_path: Path) -> None:
    params = {
        "window_seconds": 30,
        "imbalance_bps": 3000,
        "extra_buyers": 2,
        "progress_bps": 50,
        "min_buy_lamports": 1000000000,
        "min_move_bps": 350,
    }

    def rich(t: int) -> Tick:
        return Tick(
            t,
            "A",
            t + 1,
            buyers=t * t,
            curve_progress=t / 100,
            buy_lamports=100,
            sell_lamports=0,
        )

    ticks = [rich(0), rich(25), rich(50), rich(75)]
    assert assert_parity(host_bin, "combined_flow", params, ticks, tmp_path) == []


# ------------------------------------------------------ definition refusals ---


INVALID_DEFINITIONS: list[tuple[str, Any]] = [
    ("momentum_breakout", {}),
    ("momentum_breakout", {"breakout_bps": 10001}),
    ("momentum_breakout", {"breakout_bps": -1}),
    ("momentum_breakout", {"breakout_bps": 1.5}),
    ("momentum_breakout", {"breakout_bps": "100"}),
    ("momentum_breakout", {"breakout_bps": True}),
    ("momentum_breakout", {"breakout_bps": 100, "size_lamports": 0}),
    ("momentum_breakout", {"breakout_bps": 100, "size_lamports": 1.5}),
    ("mean_reversion", {}),
    ("mean_reversion", {"deviation_bps": 10001}),
    ("new_launch_sniper", {}),
    ("new_launch_sniper", {"max_age_seconds": 86401}),
    ("new_launch_sniper", {"max_age_seconds": -1}),
    ("trade_flow_imbalance", {"window_seconds": 30}),
    ("trade_flow_imbalance", {"window_seconds": 30, "imbalance_bps": 3000, "other": 1}),
    ("trade_flow_imbalance", {"window_seconds": 1, "imbalance_bps": 3000}),
    ("trade_flow_imbalance", {"window_seconds": 601, "imbalance_bps": 3000}),
    ("trade_flow_imbalance", {"window_seconds": True, "imbalance_bps": 3000}),
    ("trade_flow_imbalance", {"window_seconds": 30, "imbalance_bps": 0}),
    ("buyer_acceleration", {"window_seconds": 30}),
    ("buyer_acceleration", {"window_seconds": 30, "extra_buyers": 0}),
    ("bonding_curve_momentum", {"window_seconds": 30}),
    ("bonding_curve_momentum", {"window_seconds": 30, "progress_bps": 0}),
    (
        "combined_flow",
        {
            "window_seconds": 30,
            "imbalance_bps": 3000,
            "extra_buyers": 2,
            "progress_bps": 50,
            "min_buy_lamports": 1000000000,
        },
    ),
    (
        "combined_flow",
        {
            "window_seconds": 30,
            "imbalance_bps": 3000,
            "extra_buyers": 2,
            "progress_bps": 50,
            "min_buy_lamports": 0,
            "min_move_bps": 350,
        },
    ),
    (
        "combined_flow",
        {
            "window_seconds": 30,
            "imbalance_bps": 3000,
            "extra_buyers": 2,
            "progress_bps": 50,
            "min_buy_lamports": 100000000001,
            "min_move_bps": 350,
        },
    ),
]


@pytest.mark.parametrize(("sid", "params"), INVALID_DEFINITIONS)
def test_invalid_definitions_refused_by_both(
    host_bin: Path, sid: str, params: Any, tmp_path: Path
) -> None:
    with pytest.raises(ValueError):
        FACTORIES[sid](params)
    proc = _host_run(host_bin, sid, params, [], tmp_path)
    assert proc.returncode != 0
    assert proc.stderr.strip() != ""


def test_unknown_id_refused_by_both(host_bin: Path, tmp_path: Path) -> None:
    with pytest.raises(ValueError):
        bounds_for("no_such_strategy")
    proc = _host_run(host_bin, "no_such_strategy", {}, [], tmp_path)
    assert proc.returncode != 0


def test_valid_definitions_accepted(host_bin: Path, tmp_path: Path) -> None:
    valid = {
        "momentum_breakout": {"breakout_bps": 0},
        "mean_reversion": {"deviation_bps": 10000},
        "new_launch_sniper": {"max_age_seconds": 86400},
        "trade_flow_imbalance": {"window_seconds": 2, "imbalance_bps": 1},
        "buyer_acceleration": {"window_seconds": 600, "extra_buyers": 10000},
        "bonding_curve_momentum": {"window_seconds": 30, "progress_bps": 50},
        "combined_flow": {
            "window_seconds": 30,
            "imbalance_bps": 3000,
            "extra_buyers": 2,
            "progress_bps": 50,
            "min_buy_lamports": 1000000000,
            "min_move_bps": 350,
        },
    }
    for sid, params in valid.items():
        FACTORIES[sid](params)
        proc = _host_run(host_bin, sid, params, [], tmp_path)
        assert proc.returncode == 0, f"{sid}: {proc.stderr}"
        assert proc.stdout == ""


def test_legacy_screening_refuses_tick_mode(host_bin: Path, tmp_path: Path) -> None:
    # The Python side has no tick strategy for this id: no declared
    # bounds and no entry in the tick-strategy module map.
    assert bounds_for("legacy_screening") == {}
    proc = _host_run(host_bin, "legacy_screening", {}, [], tmp_path)
    assert proc.returncode != 0
    assert "pd-replay" in proc.stderr
    proc = _host_run(host_bin, "legacy_screening", {"surprise": 1}, [], tmp_path)
    assert proc.returncode != 0
