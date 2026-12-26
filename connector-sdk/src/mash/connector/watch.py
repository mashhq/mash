"""Push watch: poll source stamps under the configured roots.

The host subscribes with ``watch_push``. The connector answers ``watching``
and from then on may put a ``changed`` frame between any two replies; the
host relays it, debounces, and schedules a pass. ``watch_stopped`` ends the
subscription from the connector side: the host stops trusting the watch
and reconnects on its next pass (``crates/mash-ingest/src/connector.rs``,
``crates/mash-protocol/src/connectors/output.rs``).

The SDK has no native change notifications, so the watch polls. Every
interval it stamps each file under the roots with the built-in readers'
plain-file stamp (``SourceStamp::file``: size and mtime) and reports one
``changed`` when any stamp moved or a file appeared or disappeared. A
session store's WAL is a file under the same roots, so its writes move the
snapshot too. Only regular files and directories can be stamped this way;
any other root refuses the subscription.
"""

import stat
import threading
from collections.abc import Callable, Iterable
from pathlib import Path

from .foundation import SourceProblem, walk_roots
from .models import JSON

WATCH_INTERVAL = 1.0

type Snapshot = dict[str, tuple[int, int]]
type Send = Callable[[dict[str, JSON]], None]


def plain_roots(roots: Iterable[Path]) -> bool:
    """Whether every root is a regular file, a directory, or not there yet.

    A missing root is watchable: its appearance moves the snapshot.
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


def snapshot(roots: Iterable[Path]) -> Snapshot:
    """Stamp every file under the roots: path to (size, mtime)."""

    # mash.connectors builds on this package, so import it at call time.
    from mash.connectors.common import stamp_plain_file

    stamps: Snapshot = {}
    for item in walk_roots(roots, lambda _path, _explicit: True):
        if isinstance(item, SourceProblem):
            # An unreadable or missing directory has no stamps; it moves the
            # snapshot when it becomes readable.
            continue
        try:
            stamp = stamp_plain_file(item)
        except OSError:
            # Removed between the walk and the stat: absent from this pass.
            continue
        stamps[str(item)] = (stamp.size_bytes, stamp.modified_ns)
    return stamps


class PushWatch:
    """One ``watch_push`` subscription, polled on a daemon thread.

    The baseline is taken before ``watching`` is answered, so any change
    after the host subscribed is reported. ``send`` must write one whole
    frame and flush it; serve serializes it with its own replies.
    """

    def __init__(
        self,
        roots: tuple[Path, ...],
        send: Send,
        *,
        interval: float = WATCH_INTERVAL,
    ) -> None:
        self._roots = roots
        self._send = send
        self._interval = interval
        self._stopped = threading.Event()
        self._baseline = snapshot(roots)
        self._thread = threading.Thread(
            target=self._run, name="mash-watch-push", daemon=True
        )

    def start(self) -> None:
        self._thread.start()

    def retarget(self, roots: tuple[Path, ...]) -> None:
        """Watch new roots; the next poll reports the difference as a change."""

        self._roots = roots

    def stop(self) -> None:
        self._stopped.set()
        if self._thread.is_alive():
            # A host that stopped reading must not hang shutdown on a write.
            self._thread.join(timeout=self._interval + 1)

    def _run(self) -> None:
        while not self._stopped.wait(self._interval):
            roots = self._roots
            try:
                current = snapshot(roots) if plain_roots(roots) else None
            except Exception:  # noqa: BLE001 - the watch ends, the reader lives.
                current = None
            if current is None:
                # The roots can no longer be stamped: end the subscription so
                # the host stops trusting it and reconnects.
                self._notify({"type": "watch_stopped"})
                return
            if current != self._baseline:
                self._baseline = current
                if not self._notify({"type": "changed"}):
                    return

    def _notify(self, event: dict[str, JSON]) -> bool:
        if self._stopped.is_set():
            return False
        try:
            self._send(event)
        except (OSError, ValueError):
            # The host closed the pipe; there is nobody left to tell.
            self._stopped.set()
            return False
        return True
