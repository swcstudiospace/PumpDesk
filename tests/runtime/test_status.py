"""Wave 4 U4.3 — the one status surface: it answers from the status
file the runner writes, and it never presents a dead run as running."""

from __future__ import annotations

import json
from pathlib import Path

from pumpgrok.runtime.config import RuntimeConfig
from pumpgrok.runtime.runner import run_session
from pumpgrok.runtime.status import (
    RuntimeState,
    StatusSnapshot,
    collect_report,
    read_snapshot,
    render_text,
    write_snapshot,
)

MINT = "So11111111111111111111111111111111111111112"
SCALE = 1_000_000_000


def _config(tmp_path: Path) -> RuntimeConfig:
    tape_path = tmp_path / "tape.json"
    records = [
        {
            "ts": 1_700_000_000.0 + 60.0 * index,
            "mint": MINT,
            "price_lamports": price * SCALE,
            "buyers": 5,
            "buy_lamports": 10,
            "sell_lamports": 1,
        }
        for index, price in enumerate([100, 100, 120, 121])
    ]
    tape_path.write_text(json.dumps(records))
    return RuntimeConfig(
        state_dir=tmp_path / "state",
        log_dir=tmp_path / "logs",
        tape_records_path=tape_path,
        tick_interval_s=0.0,
    )


def test_no_run_recorded_reads_as_stopped(tmp_path: Path) -> None:
    config = _config(tmp_path)
    report = collect_report(config)
    assert report.recorded is False
    assert report.effective_state is RuntimeState.STOPPED
    text = render_text(report)
    assert "STOPPED" in text
    assert "no run recorded" in text


def test_surface_answers_after_a_run(tmp_path: Path) -> None:
    config = _config(tmp_path)
    outcome = run_session(config)
    assert outcome.exit_code == 0
    report = collect_report(config)
    assert report.recorded is True
    assert report.effective_state is RuntimeState.STOPPED
    snapshot = report.snapshot
    assert snapshot.strategy_id == "momentum_breakout"
    assert snapshot.fills >= 1
    assert snapshot.sources[0]["name"] == "recorded"
    assert snapshot.sources[0]["health"]["status"] == "ok"
    assert snapshot.sources[0]["freshness"]["max_age_s"] == 120.0
    text = render_text(report)
    assert "momentum_breakout" in text
    assert "source recorded: health ok" in text
    assert "bounds:" in text


def test_dead_process_is_not_presented_as_running(tmp_path: Path) -> None:
    config = _config(tmp_path)
    config.state_dir.mkdir(parents=True, exist_ok=True)
    write_snapshot(
        config.status_path,
        StatusSnapshot(
            state=RuntimeState.RUNNING,
            run_id="run-dead",
            pid=999_999,
            strategy_id="momentum_breakout",
        ),
    )
    report = collect_report(config)
    assert report.process_alive is False
    assert report.effective_state is RuntimeState.FAILED
    assert "not running" in render_text(report)


def test_snapshot_round_trips(tmp_path: Path) -> None:
    path = tmp_path / "status.json"
    snapshot = StatusSnapshot(
        state=RuntimeState.STOPPED,
        run_id="run-1",
        pid=123,
        strategy_id="momentum_breakout",
        steps_done=7,
        steps_total=9,
        fills=2,
        halted="daily_loss",
        sources=[{"name": "recorded", "health": {"status": "ok"}, "freshness": None}],
    )
    write_snapshot(path, snapshot)
    loaded = read_snapshot(path)
    assert loaded is not None
    assert loaded.state is RuntimeState.STOPPED
    assert loaded.run_id == "run-1"
    assert loaded.steps_done == 7
    assert loaded.halted == "daily_loss"
    assert loaded.sources[0]["health"]["status"] == "ok"
