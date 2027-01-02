"""``python -m pumpgrok.runtime`` — the unit's ExecStart entry point."""

from __future__ import annotations

from pumpgrok.runtime.runner import main

if __name__ == "__main__":
    raise SystemExit(main())
