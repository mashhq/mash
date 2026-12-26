"""Push watching for the serve loop: a stamp poll over the configured roots.

The host subscribes with ``watch_push`` once a connector advertises it. The
connector answers ``watching`` and from then on emits ``changed`` frames
between its other replies whenever the configured roots move; the host
relays them out of band and debounces. ``watch_stopped`` ends the
subscription (the host then treats the connector as needing a restart).

Change detection reuses the reader's own discovery: every source a reader
reports carries its source stamp (for the built-in readers, the
``mash.connectors.common`` ``WireStamp`` projected onto the wire Source:
checkpoint revision, size, activity time). A poll re-runs discovery and
compares those stamps with the last observation, so "changed" means
exactly what the host's next scan would see as different.
"""

import stat
import threading
from collections.abc import Callable
from pathlib import Path
from typing import BinaryIO

from .connector import Discover, _send

WATCH_INTERVAL = 2.0

type Snapshot = tuple[frozenset[tuple[str, str, int | None, int | None]], bool]


def watchable(roots: tuple[Path, ...]) -> bool:
    """Whether every root is a plain file or directory the poll can stamp.

    A root that does not exist yet is watchable: its appearance is a change
    the poll observes. Anything else (a FIFO, socket or device) is not.
    """

    for root in roots:
        try:
            mode = root.stat().st_mode
        except FileNotFoundError:
            continue
        except OSError:
            return False
        if not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)):
            return False
    return True


def snapshot(discover: Discover, roots: tuple[Path, ...]) -> Snapshot:
    """The source stamps discovery reports for the roots, as one value."""

    sources, complete = discover(roots)
    return (
        frozenset(
            (source.key, source.revision, source.size_bytes, source.activity_ns)
            for source in sources
        ),
        complete,
    )


class PushWatch:
    """One ``watch_push`` subscription: a daemon thread polling stamps.

    Every callback and every frame write, here and in the serve loop, runs
    under ``lock``, so a poll never races a scan or read and a ``changed``
    frame never lands inside another frame.
    """

    def __init__(
        self,
        writer: BinaryIO,
        lock: threading.Lock,
        discover: Discover,
        roots: Callable[[], tuple[Path, ...] | None],
        interval: float,
    ) -> None:
        self._writer = writer
        self._lock = lock
        self._discover = discover
        self._roots = roots
        self._interval = interval
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None

    @property
    def active(self) -> bool:
        return self._thread is not None and self._thread.is_alive()

    def start(self) -> None:
        self._thread = threading.Thread(
            target=self._run,
            name="mash-connector-watch",
            daemon=True,
        )
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()
        if self._thread is not None:
            self._thread.join()

    def _emit(self, kind: str) -> bool:
        try:
            _send(self._writer, {"type": kind})
            self._writer.flush()
        except (OSError, ValueError):
            # The host closed the pipe; the serve loop sees the same EOF.
            return False
        return True

    def _observe(self) -> tuple[tuple[Path, ...], Snapshot] | None:
        """Stamp the current roots, or end the watch and return None."""

        roots = self._roots()
        if roots is None or not watchable(roots):
            self._emit("watch_stopped")
            return None
        try:
            return roots, snapshot(self._discover, roots)
        except Exception:  # noqa: BLE001 - end the watch, not the connector.
            self._emit("watch_stopped")
            return None

    def _run(self) -> None:
        # Baseline first, under the lock, so every later poll compares
        # against stamps taken after `watching` reached the host.
        with self._lock:
            if self._stop.is_set():
                return
            observed = self._observe()
            if observed is None:
                return
            watched, last = observed
        while not self._stop.wait(self._interval):
            with self._lock:
                if self._stop.is_set():
                    return
                observed = self._observe()
                if observed is None:
                    return
                roots, current = observed
                if roots != watched:
                    # Reconfigured: the host rescans the new roots itself;
                    # re-baseline instead of reporting the root swap.
                    watched, last = roots, current
                    continue
                if current != last:
                    last = current
                    if not self._emit("changed"):
                        return
