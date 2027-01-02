"""Wave 4 U4.1 — the shipped systemd user unit carries the posture in
its own text, regression-locked: no enablement, no restart, bounds set,
state and log directories named. If a future edit weakens any of these,
this test is the record that it was deliberate."""

from __future__ import annotations

from pathlib import Path

UNIT_DIR = Path(__file__).resolve().parents[2] / "deploy" / "systemd" / "user"
UNIT = UNIT_DIR / "pumpgrok-paper-run.service"


def _unit_text() -> str:
    return UNIT.read_text()


def test_unit_cannot_be_enabled_and_never_restarts() -> None:
    text = _unit_text()
    headers = [line.strip() for line in text.splitlines() if line.startswith("[")]
    assert "[Install]" not in headers
    assert "Restart=no" in text


def test_unit_is_bounded_and_named() -> None:
    text = _unit_text()
    assert "CPUQuota=100%" in text
    assert "MemoryMax=1G" in text
    assert "MemoryHigh=768M" in text
    assert "TasksMax=128" in text
    assert "StateDirectory=pumpgrok-paper" in text
    assert "LogsDirectory=pumpgrok-paper" in text
    assert "TimeoutStopSec=45" in text


def test_unit_runs_the_runtime_module() -> None:
    text = _unit_text()
    exec_lines = [line for line in text.splitlines() if line.startswith("ExecStart=")]
    assert len(exec_lines) == 1
    assert "python -m pumpgrok.runtime run" in exec_lines[0]


def test_no_timer_or_watcher_ships_with_the_runtime() -> None:
    shipped = {path.name for path in UNIT_DIR.iterdir()}
    assert not any(name.endswith(".timer") for name in shipped)
    assert not any("guardian" in name or "watch" in name for name in shipped)
