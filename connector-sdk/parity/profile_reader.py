"""Profile one Python connector in-process: where the wall time goes.

Drives the connector's own discover/read (the same functions serve()
dispatches to) under cProfile against a staged or real root, and
separately measures the process-level costs the parity driver sees:
interpreter spawn, import of the dispatcher, and a hello-only session.
"""

from __future__ import annotations

import cProfile
import importlib
import io
import pstats
import subprocess
import sys
import time
from pathlib import Path

from mash.connectors.registry import load as load_connectors
from parity.driver import run_reader


def _in_process(spec_name: str, root: Path) -> tuple[float, str]:
    spec = load_connectors()[spec_name]
    module = importlib.import_module(spec.module)
    started = time.perf_counter()
    profile = cProfile.Profile()
    profile.enable()
    sources, _complete = module.discover((root,))
    chats = 0
    for source in sources:
        _source, chat, _diag = module.read((root,), source)
        chats += chat is not None
    profile.disable()
    elapsed = time.perf_counter() - started
    stream = io.StringIO()
    pstats.Stats(profile, stream=stream).sort_stats("cumulative").print_stats(18)
    return elapsed, stream.getvalue()


def _spawn_phases(spec_name: str, module: str) -> dict[str, float]:
    python = sys.executable
    phases: dict[str, float] = {}
    started = time.perf_counter()
    subprocess.run([python, "-c", "pass"], check=True, capture_output=True)
    phases["bare interpreter spawn"] = time.perf_counter() - started
    started = time.perf_counter()
    subprocess.run(
        [python, "-c", "import mash.connectors"],
        check=True,
        capture_output=True,
    )
    phases["import mash.connectors"] = time.perf_counter() - started
    started = time.perf_counter()
    subprocess.run(
        [python, "-m", "mash.connectors", "nonsense"],
        check=False,
        capture_output=True,
    )
    phases["dispatcher boot (usage exit)"] = time.perf_counter() - started
    started = time.perf_counter()
    subprocess.run(
        [python, "-c", f"import {module}"],
        check=True,
        capture_output=True,
    )
    phases[f"import {module}"] = time.perf_counter() - started
    return phases


def main() -> int:
    spec_name, root = sys.argv[1], Path(sys.argv[2])
    spec = load_connectors()[spec_name]
    print(f"== spawn phases ({spec_name}) ==")
    for phase, seconds in _spawn_phases(spec_name, spec.module).items():
        print(f"  {phase:38} {seconds:6.3f}s")
    print(f"== driver end-to-end on {root} ==")
    python = sys.executable
    run = run_reader([python, "-m", spec.module], [root])
    print(
        f"  wall {run.wall_seconds:.3f}s sources={len(run.scan.sources)} "
        f"complete={run.scan.complete} transport_error={run.transport_error}"
    )
    print("== in-process discover+read (cProfile) ==")
    elapsed, stats = _in_process(spec_name, root)
    print(f"  wall {elapsed:.3f}s")
    print("\n".join(stats.splitlines()[4:30]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
