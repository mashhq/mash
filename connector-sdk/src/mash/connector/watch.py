"""Push watch for the serve loop: a stamp poll over the configured roots.

The host subscribes with ``watch_push``; the connector acknowledges with
``watching`` and from then on emits ``changed`` on the same pipe that carries
scan and read replies whenever a file stamp under a configured root moves (a
file appears, disappears, or changes size or modification time). The host
coalesces and debounces those events and reconciles with a scan, so the
watcher only has to be prompt and never miss a change; it does not say what
changed. When the watcher can no longer observe its roots it emits
``watch_stopped`` once and ends, which wakes the host to reconnect.

Stamps are taken with :func:`mash.connectors.common.stamp_plain_file`, the
same ``SourceStamp::file`` size + mtime stamp the built-in readers fold into
their source revisions, so a moved source stamp is always a moved file stamp.
"""

import os
import stat
import threading
from collections.abc import Callable
from pathlib import Path

from .connector import Sink, _send
from .models import JSON

DEFAULT_INTERVAL = 1.0

type Snapshot = dict[str, tuple[int, int] | str]


class LockedWriter:
    """A writer shared by the serve loop and the watcher thread.

    Each frame is one ``write`` call, so holding the lock per call keeps a
    ``changed`` frame from landing inside a reply frame.
    """

    def __init__(self, inner: Sink) -> None:
        self._inner = inner
        self._lock = threading.Lock()

    def write(self, data: bytes, /) -> object:
        with self._lock:
            return self._inner.write(data)

    def flush(self) -> object:
        with self._lock:
            return self._inner.flush()


def plain_roots(roots: tuple[Path, ...]) -> bool:
    """True when every root is a regular file, a directory, or absent.

    An absent root is watched for its appearance. Anything else (a socket,
    FIFO or device) cannot be stamp-polled, so the subscription is refused.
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
    """Stamp every regular file under the roots, keyed by path."""

    from mash.connectors.common import stamp_plain_file

    stamps: Snapshot = {}

    def stamp(path: Path) -> None:
        try:
            observed = stamp_plain_file(path)
        except FileNotFoundError:
            return
        stamps[str(path)] = (observed.size_bytes, observed.modified_ns)

    def unreadable(error: OSError) -> None:
        # A directory that cannot be listed is part of the observation: it
        # stays "unreadable" until it can be listed again.
        if not isinstance(error, FileNotFoundError):
            stamps[str(error.filename)] = "unreadable"

    for root in roots:
        try:
            mode = root.stat().st_mode
        except FileNotFoundError:
            stamps[str(root)] = "absent"
            continue
        if stat.S_ISREG(mode):
            stamp(root)
            continue
        if not stat.S_ISDIR(mode):
            raise OSError(f"watched root is not a file or directory: {root}")
        for directory, _, files in os.walk(root, onerror=unreadable):
            for name in files:
                path = Path(directory, name)
                try:
                    if not stat.S_ISREG(path.stat().st_mode):
                        continue
                except OSError:
                    continue
                stamp(path)
    return stamps


class Watcher:
    """One push subscription: a polling thread that reports stamp moves."""

    def __init__(
        self,
        writer: Sink,
        roots: tuple[Path, ...],
        *,
        interval: float = DEFAULT_INTERVAL,
        observe: Callable[[tuple[Path, ...]], Snapshot] = snapshot,
    ) -> None:
        self._writer = writer
        self._interval = interval
        self._observe = observe
        self._lock = threading.Lock()
        self._roots = roots
        # The baseline is taken before the subscription is acknowledged, so
        # any change after `watching` reaches the host is reported.
        self._baseline = observe(roots)
        self._stopping = threading.Event()
        self._thread = threading.Thread(
            target=self._run, name="mash-watch-push", daemon=True
        )

    def start(self) -> None:
        self._thread.start()

    @property
    def alive(self) -> bool:
        return self._thread.is_alive() and not self._stopping.is_set()

    def retarget(self, roots: tuple[Path, ...]) -> None:
        """Follow a reconfiguration; the host rescans after `configured`."""

        baseline = self._observe(roots)
        with self._lock:
            self._roots = roots
            self._baseline = baseline

    def stop(self) -> None:
        self._stopping.set()
        if self._thread.is_alive() and self._thread is not threading.current_thread():
            self._thread.join()

    def _emit(self, event: dict[str, JSON]) -> bool:
        try:
            _send(self._writer, event)
            self._writer.flush()
        except (OSError, ValueError):
            # The host closed the pipe (or the stream is closed): nobody is
            # listening, so the subscription simply ends.
            return False
        return True

    def _run(self) -> None:
        while not self._stopping.wait(self._interval):
            with self._lock:
                roots = self._roots
                baseline = self._baseline
            try:
                current = self._observe(roots)
            except Exception:  # noqa: BLE001 - a lost watch is reported, not fatal.
                self._stopping.set()
                self._emit({"type": "watch_stopped"})
                return
            with self._lock:
                if self._roots is not roots or self._baseline is not baseline:
                    continue  # retargeted while polling; the new baseline wins.
                self._baseline = current
            if current != baseline and not self._emit({"type": "changed"}):
                self._stopping.set()
                return
