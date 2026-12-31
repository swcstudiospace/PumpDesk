"""Muse-machine runtime for supervised bounded paper runs (Wave 4).

Three units, one surface each:

* U4.1 — the systemd user units under ``deploy/systemd/user/`` start and
  stop this package's runner; nothing else starts it, and nothing
  restarts it (stopped stays stopped).
* U4.2 — :mod:`pumpgrok.runtime.config` carries the operational bounds
  (steps, seconds, memory, CPU, disk, state and log locations) and the
  runner enforces the ledger-first restart reconcile: a ledger whose
  hash chain does not verify refuses the run.
* U4.3 — :mod:`pumpgrok.runtime.status` is the one status surface:
  running state, per-source Health/Freshness in the frozen protocol
  shapes, paper-active strategy, last halt and cause, resource usage.

Paper only, by construction: the runner drives the Wave 3 paper session
over a recorded corpus and never imports the live execution path.
"""

from __future__ import annotations

from pumpgrok.runtime.config import RuntimeConfig, RuntimeConfigError
from pumpgrok.runtime.runner import RunOutcome, run_session
from pumpgrok.runtime.status import (
    RuntimeState,
    StatusReport,
    StatusSnapshot,
    collect_report,
    render_text,
)

__all__ = [
    "RunOutcome",
    "RuntimeConfig",
    "RuntimeConfigError",
    "RuntimeState",
    "StatusReport",
    "StatusSnapshot",
    "collect_report",
    "render_text",
    "run_session",
]
