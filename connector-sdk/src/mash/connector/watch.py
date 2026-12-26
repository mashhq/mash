"""Push watch for the serve loop: a stamp-poll over the configured roots.

Mash sends ``watch_push`` to a reader that advertises the capability in its
hello (``crates/mash-ingest/src/connector.rs``: ``Request::WatchPush``,
``Hello.watch_push``).  The reader answers ``watching`` once the watch is
attached and then emits ``changed`` on the same pipe as its scan and read
replies whenever something under its roots moves; ``watch_stopped`` ends a
subscription the reader can no longer keep.  The host coalesces, debounces
and reconciles, so a ``changed`` only has to mean "a pass may find work".

The SDK has no filesystem notifications to lean on, so it polls: every
interval it stamps each configured root with the same source-stamp
machinery the built-in readers checkpoint with
(:mod:`mash.connectors.common`) and emits ``changed`` when any stamp moved,
appeared or vanished.  A file root is stamped as a session store, so a WAL
sidecar beside it counts; a directory root stamps every file beneath it.
"""

from __future__ import annotations

import os
import stat
import threading
from collections.abc import Callable
from pathlib import Path
from typing import TYPE_CHECKING, BinaryIO, cast

from .connector import _send

if TYPE_CHECKING:
    from mash.connectors.common import WireStamp

# Default poll period. The host debounces bursts itself, so this only bounds
# how stale a push can be, not how often a pass runs.
WATCH_INTERVAL = 1.0

type Snapshot = dict[str, WireStamp | None]


class WatchRefused(Exception):
    """The configured roots cannot be watched by stamping."""


def plain_roots(roots: tuple[Path, ...]) -> bool:
    """Whether every root is a plain file, a directory, or not there yet.

    A missing root is watchable (its appearance is a change); a root that
    exists as anything else (socket, FIFO, device) has no stamp to poll.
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


def snapshot(roots: tuple[Path, ...]) -> Snapshot:
    """Stamp every file the roots cover, keyed by path.

    Files that vanish or turn unreadable mid-walk are recorded as absent
    (``None``) rather than failing the poll: the next poll sees them settle.
    """

    # Imported here: mash.connectors.common imports mash.connector, so a
    # module-level import would make the two packages' import order matter.
    from mash.connectors.common import stamp_plain_file, stamp_session_store

    stamps: Snapshot = {}
    for root in roots:
        try:
            mode = root.stat().st_mode
        except OSError:
            stamps[str(root)] = None
            continue
        if stat.S_ISREG(mode):
            try:
                stamps[str(root)] = stamp_session_store(root)
            except OSError:
                stamps[str(root)] = None
            continue
        if not stat.S_ISDIR(mode):
            stamps[str(root)] = None
            continue
        for directory, dirnames, filenames in os.walk(root, followlinks=False):
            dirnames.sort()
            for name in sorted(filenames):
                path = Path(directory) / name
                try:
                    stamps[str(path)] = stamp_plain_file(path)
                except OSError:
                    stamps[str(path)] = None
    return stamps


class StampWatch:
    """A background stamp-poll that reports through ``emit``.

    ``emit`` is called with ``"changed"`` or ``"watch_stopped"`` and returns
    ``False`` once the connection is closing, which ends the poll.  The
    baseline is taken before :meth:`start` returns so that every change
    after the ``watching`` acknowledgement is reported.
    """

    def __init__(
        self,
        roots: tuple[Path, ...],
        emit: Callable[[str], bool],
        *,
        interval: float = WATCH_INTERVAL,
    ) -> None:
        if not plain_roots(roots):
            raise WatchRefused("watch roots must be plain files or directories")
        self._roots = roots
        self._emit = emit
        self._interval = interval
        self._lock = threading.Lock()
        self._baseline = snapshot(roots)
        self._stop = threading.Event()
        self._thread = threading.Thread(
            target=self._run, name="mash-connector-watch", daemon=True
        )

    def start(self) -> None:
        self._thread.start()

    def retarget(self, roots: tuple[Path, ...]) -> None:
        """Follow a reconfiguration: watch the new roots from a new baseline."""

        baseline = snapshot(roots)
        with self._lock:
            self._roots = roots
            self._baseline = baseline

    def stop(self, *, join: bool = True) -> None:
        """End the poll; ``join`` waits for an in-flight stamp to finish."""

        self._stop.set()
        if (
            join
            and self._thread.is_alive()
            and self._thread is not threading.current_thread()
        ):
            self._thread.join(timeout=self._interval + 5.0)

    def poll(self) -> bool:
        """Stamp once; emit ``changed`` if anything moved. False ends the watch."""

        with self._lock:
            roots = self._roots
        current = snapshot(roots)
        with self._lock:
            if roots is not self._roots:
                # Retargeted while stamping; the new baseline already stands.
                return True
            moved = current != self._baseline
            self._baseline = current
        if moved:
            return self._emit("changed")
        return True

    def _run(self) -> None:
        while not self._stop.wait(self._interval):
            try:
                if not self.poll():
                    return
            except Exception:  # noqa: BLE001 - a broken watch ends, not the reader.
                # The protocol's way to end a subscription the reader cannot
                # keep: the host marks it lost and a later pass reconciles.
                self._emit("watch_stopped")
                return


class SharedPipe:
    """The connector's output, shared by the serve loop and a poll thread.

    Each frame reaches the pipe in one ``write`` (see ``connector._write``),
    and writes are serialised here, so a ``changed`` lands between frames,
    never inside one.  Once closed, nothing more reaches the pipe.
    """

    def __init__(self, raw: BinaryIO) -> None:
        self.raw = raw
        self.lock = threading.RLock()
        self.closed = False

    def write(self, data: bytes) -> int:
        with self.lock:
            if self.closed:
                raise ValueError("connector output is closed")
            return self.raw.write(data)

    def flush(self) -> None:
        with self.lock:
            if not self.closed:
                self.raw.flush()


class Subscription:
    """The serve loop's push-watch subscription over a :class:`SharedPipe`."""

    def __init__(self, pipe: SharedPipe, interval: float) -> None:
        self._pipe = pipe
        # The frame helpers take a binary stream; the pipe is one by duck type.
        self._writer = cast(BinaryIO, pipe)
        self._interval = interval
        self.watch: StampWatch | None = None

    def subscribe(self, roots: tuple[Path, ...]) -> None:
        """Answer ``watch_push``: attach the stamp-poll, then acknowledge it."""

        writer = self._writer
        with self._pipe.lock:
            if self.watch is not None:
                # Already subscribed: the running poll keeps reporting.
                _send(writer, {"type": "watching"})
                return
            holder: list[StampWatch] = []
            try:
                watch = StampWatch(
                    roots,
                    lambda kind: self._emit(holder[0], kind),
                    interval=self._interval,
                )
            except (WatchRefused, OSError):
                # The host reads this as "no push watch" and keeps polling.
                _send(writer, {"type": "failed", "reason": "invalid_configuration"})
                return
            holder.append(watch)
            self.watch = watch
            # Acknowledged before the poll thread exists, so `watching`
            # always precedes the first `changed`.
            _send(writer, {"type": "watching"})
            watch.start()

    def reconfigure(self, roots: tuple[Path, ...]) -> None:
        """Follow new roots, or end the subscription if they cannot be stamped."""

        with self._pipe.lock:
            watch = self.watch
            if watch is None:
                return
            if plain_roots(roots):
                watch.retarget(roots)
                return
            self.watch = None
            watch.stop(join=False)
            _send(self._writer, {"type": "watch_stopped"})

    def close(self) -> None:
        """End the subscription with the connection; nothing is written after."""

        with self._pipe.lock:
            self._pipe.closed = True
            watch, self.watch = self.watch, None
        if watch is not None:
            watch.stop(join=True)

    def _emit(self, watch: StampWatch, kind: str) -> bool:
        with self._pipe.lock:
            if self._pipe.closed or self.watch is not watch:
                return False
            try:
                _send(self._writer, {"type": kind})
                self._pipe.flush()
            except (OSError, ValueError):
                # The host closed the pipe; the serve loop will see EOF.
                return False
            if kind == "watch_stopped":
                self.watch = None
            return True
