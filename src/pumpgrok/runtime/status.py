"""The one status surface for the Muse-machine paper runtime (U4.3).

One place answers the operator's questions: is it running, which sources
are healthy, which strategies are paper-active, what halted last and why,
and what resources it is using. The runner is the single writer of
``status.json`` in the state directory (atomic replace, never a partial
file); this module is the reader and renderer. The per-source entries
carry the frozen Wave 2 protocol shapes unchanged — the source's own
:class:`~pumpgrok.core.datasource.Health` and
:class:`~pumpgrok.core.datasource.Freshness` serialised as served, never
re-modelled into a second vocabulary (the plan's collision-five ruling).

The runtime states are the plan's: STOPPED, STARTING, RUNNING, DEGRADED,
STOPPING, FAILED. A status file whose recorded process is gone renders
that fact plainly — the surface never presents a dead run as running.
"""

from __future__ import annotations

import enum
import json
import os
import resource
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from pumpgrok.runtime.config import RuntimeConfig

__all__ = [
    "ResourceUsage",
    "RuntimeState",
    "StatusReport",
    "StatusSnapshot",
    "collect_report",
    "read_snapshot",
    "render_text",
    "self_resources",
    "state_dir_bytes",
    "write_snapshot",
]


class RuntimeState(enum.StrEnum):
    STOPPED = "STOPPED"
    STARTING = "STARTING"
    RUNNING = "RUNNING"
    DEGRADED = "DEGRADED"
    STOPPING = "STOPPING"
    FAILED = "FAILED"


@dataclass(frozen=True)
class ResourceUsage:
    """Process resource usage, measured — never estimated."""

    rss_bytes: int
    cpu_seconds: float
    cgroup_memory_bytes: int | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "rss_bytes": self.rss_bytes,
            "cpu_seconds": self.cpu_seconds,
            "cgroup_memory_bytes": self.cgroup_memory_bytes,
        }


def self_resources() -> ResourceUsage:
    """The calling process's own usage (the runner reports itself)."""
    usage = resource.getrusage(resource.RUSAGE_SELF)
    cgroup: int | None = None
    try:
        cgroup = int(Path("/sys/fs/cgroup/memory.current").read_text().strip())
    except (OSError, ValueError):
        cgroup = None
    return ResourceUsage(
        rss_bytes=int(usage.ru_maxrss) * 1024,
        cpu_seconds=float(usage.ru_utime + usage.ru_stime),
        cgroup_memory_bytes=cgroup,
    )


def process_resources(pid: int) -> ResourceUsage | None:
    """A live process's usage from /proc, or None when it is gone."""
    try:
        text = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return None
    # comm (field 2) may contain spaces/parens; everything after the
    # closing paren is fields 3..: state=0, utime=11, stime=12, rss=21.
    try:
        fields = text[text.rfind(")") + 1 :].split()
        rss_bytes = int(fields[21]) * os.sysconf("SC_PAGE_SIZE")
        cpu_seconds = (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    except (ValueError, IndexError):
        return None
    return ResourceUsage(rss_bytes=rss_bytes, cpu_seconds=cpu_seconds, cgroup_memory_bytes=None)


def state_dir_bytes(path: Path) -> int:
    """Total bytes under the state directory (the disk bound's measure)."""
    total = 0
    if not path.exists():
        return 0
    for entry in path.rglob("*"):
        try:
            if entry.is_file():
                total += entry.stat().st_size
        except OSError:
            continue
    return total


@dataclass
class StatusSnapshot:
    """The status file's content: one run, completely described."""

    state: RuntimeState = RuntimeState.STOPPED
    run_id: str | None = None
    pid: int | None = None
    strategy_id: str | None = None
    started_at: str | None = None
    updated_at: str | None = None
    finished_at: str | None = None
    steps_done: int = 0
    steps_total: int = 0
    fills: int = 0
    refusals: int = 0
    halted: str | None = None
    stop_cause: str | None = None
    failure_cause: str | None = None
    detail: str | None = None
    sources: list[dict[str, Any]] = field(default_factory=list)
    equity_lamports: int | None = None
    final_equity_lamports: int | None = None
    ledger_events: int = 0
    resources: dict[str, Any] | None = None
    bounds: dict[str, Any] | None = None

    def to_dict(self) -> dict[str, Any]:
        return {
            "state": str(self.state),
            "run_id": self.run_id,
            "pid": self.pid,
            "strategy_id": self.strategy_id,
            "started_at": self.started_at,
            "updated_at": self.updated_at,
            "finished_at": self.finished_at,
            "steps_done": self.steps_done,
            "steps_total": self.steps_total,
            "fills": self.fills,
            "refusals": self.refusals,
            "halted": self.halted,
            "stop_cause": self.stop_cause,
            "failure_cause": self.failure_cause,
            "detail": self.detail,
            "sources": self.sources,
            "equity_lamports": self.equity_lamports,
            "final_equity_lamports": self.final_equity_lamports,
            "ledger_events": self.ledger_events,
            "resources": self.resources,
            "bounds": self.bounds,
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> StatusSnapshot:
        snapshot = cls()
        for key, value in data.items():
            if key == "state":
                snapshot.state = RuntimeState(str(value))
            elif key in snapshot.__dataclass_fields__:
                setattr(snapshot, key, value)
        # Fail closed on a corrupt/hand-edited file: arbitrary JSON types
        # propagated into typed fields must not reach callers.
        int_fields = ("steps_done", "steps_total", "fills", "refusals", "ledger_events")
        optional_int_fields = ("pid", "equity_lamports", "final_equity_lamports")
        str_fields = (
            "run_id",
            "strategy_id",
            "started_at",
            "updated_at",
            "finished_at",
            "halted",
            "stop_cause",
            "failure_cause",
            "detail",
        )

        def _is_int(value: Any) -> bool:
            return isinstance(value, int) and not isinstance(value, bool)

        for name in int_fields:
            if not _is_int(getattr(snapshot, name)):
                raise ValueError(f"status field {name!r} must be an integer")
        for name in optional_int_fields:
            value = getattr(snapshot, name)
            if value is not None and not _is_int(value):
                raise ValueError(f"status field {name!r} must be an integer or null")
        for name in str_fields:
            value = getattr(snapshot, name)
            if value is not None and not isinstance(value, str):
                raise ValueError(f"status field {name!r} must be a string or null")
        if not isinstance(snapshot.sources, list) or not all(
            isinstance(item, dict) for item in snapshot.sources
        ):
            raise ValueError("status field 'sources' must be a list of objects")
        for name in ("resources", "bounds"):
            value = getattr(snapshot, name)
            if value is not None and not isinstance(value, dict):
                raise ValueError(f"status field {name!r} must be an object or null")
        return snapshot


def write_snapshot(path: Path, snapshot: StatusSnapshot) -> None:
    """Write the status file atomically: a reader never sees a torn file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(snapshot.to_dict(), indent=2, sort_keys=True) + "\n")
    os.replace(tmp, path)


def read_snapshot(path: Path) -> StatusSnapshot | None:
    """The recorded snapshot, or None when no run has ever recorded one."""
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError):
        return None
    if not isinstance(data, dict):
        return None
    try:
        return StatusSnapshot.from_dict(data)
    except (ValueError, TypeError, AttributeError, OverflowError):
        return None


@dataclass(frozen=True)
class StatusReport:
    """The status surface's answer: the snapshot plus live truth."""

    snapshot: StatusSnapshot
    process_alive: bool
    live_resources: ResourceUsage | None
    state_dir_bytes: int
    recorded: bool

    @property
    def effective_state(self) -> RuntimeState:
        """The recorded state, corrected by whether the process exists."""
        active = {
            RuntimeState.STARTING,
            RuntimeState.RUNNING,
            RuntimeState.DEGRADED,
            RuntimeState.STOPPING,
        }
        if self.snapshot.state in active and not self.process_alive:
            return RuntimeState.FAILED
        return self.snapshot.state


def collect_report(config: RuntimeConfig) -> StatusReport:
    """Read the status surface for the configured state directory."""
    snapshot = read_snapshot(config.status_path)
    recorded = snapshot is not None
    if snapshot is None:
        snapshot = StatusSnapshot(detail="no run recorded")
    alive = False
    live: ResourceUsage | None = None
    if snapshot.pid is not None:
        try:
            os.kill(snapshot.pid, 0)
            alive = True
            live = process_resources(snapshot.pid)
        except OSError:
            alive = False
    return StatusReport(
        snapshot=snapshot,
        process_alive=alive,
        live_resources=live,
        state_dir_bytes=state_dir_bytes(config.state_dir),
        recorded=recorded,
    )


def _lamports(value: int | None) -> str:
    return "-" if value is None else f"{value} lamports"


def _source_lines(snap: StatusSnapshot) -> list[str]:
    lines = []
    for source in snap.sources:
        health = source.get("health") or {}
        freshness = source.get("freshness") or {}
        lines.append(
            f"  source {source.get('name')}: health {health.get('status')}"
            f" (failures {health.get('consecutive_failures')})"
            f" freshness age {freshness.get('age_s')}s"
            f" of budget {freshness.get('max_age_s')}s"
        )
    return lines


def _cause_lines(snap: StatusSnapshot) -> list[str]:
    lines = []
    if snap.halted is not None:
        lines.append(f"  last halt: {snap.halted}")
    if snap.stop_cause is not None:
        lines.append(f"  stop cause: {snap.stop_cause}")
    if snap.failure_cause is not None:
        lines.append(f"  failure cause: {snap.failure_cause}")
    if snap.detail is not None:
        lines.append(f"  detail: {snap.detail}")
    return lines


def _resource_lines(report: StatusReport) -> list[str]:
    snap = report.snapshot
    lines = []
    if report.live_resources is not None:
        live = report.live_resources
        lines.append(f"  resources (live): rss {live.rss_bytes} bytes cpu {live.cpu_seconds:.2f}s")
    elif snap.resources is not None:
        lines.append(
            f"  resources (recorded): rss {snap.resources.get('rss_bytes')} bytes"
            f" cpu {snap.resources.get('cpu_seconds')}s"
        )
    if snap.bounds is not None:
        lines.append(
            f"  bounds: memory <={snap.bounds.get('memory_max_bytes')} bytes"
            f" cpu <={snap.bounds.get('cpu_quota_percent')}%"
            f" disk <={snap.bounds.get('disk_max_bytes')} bytes"
            f" (state dir now {report.state_dir_bytes} bytes)"
        )
    return lines


def render_text(report: StatusReport) -> str:
    """The glanceable operator rendering of the status surface."""
    snap = report.snapshot
    lines = [f"pumpgrok paper runtime: {report.effective_state}"]
    if snap.state != report.effective_state:
        lines.append(f"  recorded state {snap.state}, but the process is not running")
    if snap.run_id is not None:
        lines.append(f"  run: {snap.run_id} (pid {snap.pid})")
    if snap.strategy_id is not None:
        lines.append(f"  strategy: {snap.strategy_id} (paper)")
    lines.append(
        f"  steps: {snap.steps_done}/{snap.steps_total}"
        f"  fills: {snap.fills}  refusals: {snap.refusals}"
        f"  ledger events: {snap.ledger_events}"
    )
    lines.append(
        f"  equity: {_lamports(snap.equity_lamports)}"
        f"  final: {_lamports(snap.final_equity_lamports)}"
    )
    lines += _source_lines(snap)
    lines += _cause_lines(snap)
    lines += _resource_lines(report)
    if snap.started_at is not None:
        lines.append(f"  started: {snap.started_at}  updated: {snap.updated_at}")
    if snap.finished_at is not None:
        lines.append(f"  finished: {snap.finished_at}")
    return "\n".join(lines)
