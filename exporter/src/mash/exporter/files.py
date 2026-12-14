"""Local file ownership, persistence and a process-scoped writer lock."""

import os
import tempfile
from collections.abc import Generator
from contextlib import contextmanager
from pathlib import Path

from filelock import FileLock, Timeout

from .validation import InvalidChat


def sync_directory(path: Path) -> None:
    # Windows does not permit opening a directory through os.open. Replacement
    # there is atomic, but the SDK cannot promise directory fsync durability.
    if os.name == "nt":
        return
    descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


def regular(path: Path) -> None:
    if path.is_symlink() or path.exists() and not path.is_file():
        raise InvalidChat(f"inbox entry is not a regular file: {path.name}")


def replace(path: Path, data: bytes) -> None:
    regular(path)
    descriptor, temporary = tempfile.mkstemp(prefix=".writing-", dir=path.parent)
    try:
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
        sync_directory(path.parent)
    finally:
        Path(temporary).unlink(missing_ok=True)


@contextmanager
def lock(path: Path) -> Generator[None]:
    """Refuse concurrent writers; OS locks are released even after a crash."""
    regular(path)
    # Keep one inode for old and new SDK writers. Never fall back to a lock
    # whose stale file could survive a crash and block append recovery.
    writer = FileLock(path, mode=0o600, preserve_lock_file=True, fallback_to_soft=False)
    try:
        guard = writer.acquire(blocking=False)
    except Timeout as error:
        raise InvalidChat("another writer has this chat open") from error
    with guard:
        yield
