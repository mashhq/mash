"""Separate processes prove native exclusion and crash release on each OS."""

import multiprocessing
import os
from multiprocessing.connection import Connection
from pathlib import Path

import pytest
from filelock import Timeout

from mash import exporter
from mash.exporter import files


def hold(path: Path, connection: Connection, legacy: bool) -> None:
    if not legacy:
        with files.lock(path):
            connection.send("ready")
            if connection.recv() == "crash":
                os._exit(0)
        return
    # The shipped 0.1 writer used these native primitives. An old writer must
    # still exclude a new one while users upgrade their independent exporters.
    with path.open("w+b", buffering=0) as stream:
        if os.name == "nt":
            import msvcrt

            stream.write(b"\0")
            stream.seek(0)
            msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        connection.send("ready")
        connection.recv()


@pytest.mark.parametrize("legacy,crash", [(False, False), (False, True), (True, False)])
def test_other_process_excludes_writes_and_releases_after_exit(
    tmp_path: Path, legacy: bool, crash: bool
) -> None:
    context = multiprocessing.get_context("spawn")
    parent, child = context.Pipe()
    path = tmp_path / "chat.lock"
    process = context.Process(target=hold, args=(path, child, legacy))
    process.start()
    child.close()
    try:
        assert parent.poll(15), "writer did not acquire its lock"
        assert parent.recv() == "ready"
        with pytest.raises(exporter.InvalidChat, match="another writer"):
            with files.lock(path):
                pytest.fail("another process's lock was bypassed")
        parent.send("crash" if crash else "release")
        process.join(15)
        assert process.exitcode == 0
        assert path.exists(), "sidecar inode must survive lock release"
        with files.lock(path):
            if os.name != "nt" and not legacy:
                assert path.stat().st_mode & 0o777 == 0o600
    finally:
        parent.close()
        if process.is_alive():
            process.terminate()
            process.join(15)
        process.close()


def test_body_timeout_is_not_reported_as_lock_contention(tmp_path: Path) -> None:
    path = tmp_path / "chat.lock"
    with pytest.raises(Timeout):
        with files.lock(path):
            raise Timeout(str(path))
    with files.lock(path):
        pass
