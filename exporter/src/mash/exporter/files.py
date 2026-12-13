"""Local file ownership, persistence and a process-scoped writer lock."""

import os
import tempfile
from collections.abc import Generator
from contextlib import contextmanager
from pathlib import Path

from .models import InvalidChat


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
    descriptor = os.open(path, os.O_RDWR | os.O_CREAT, 0o600)
    with os.fdopen(descriptor, "r+b", buffering=0) as stream:
        if os.name == "nt":
            import msvcrt

            if stream.seek(0, os.SEEK_END) == 0:
                stream.write(b"\0")
            stream.seek(0)
            try:
                msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
            except OSError as error:
                raise InvalidChat("another writer has this chat open") from error
            try:
                yield
            finally:
                stream.seek(0)
                msvcrt.locking(stream.fileno(), msvcrt.LK_UNLCK, 1)
        else:
            import fcntl

            try:
                fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise InvalidChat("another writer has this chat open") from error
            try:
                yield
            finally:
                fcntl.flock(stream, fcntl.LOCK_UN)
