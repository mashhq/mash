"""Entry point of the Python connector readers (``mash-agent-connector-py``).

This file is packed as the ``__main__.py`` of a zipapp that bundles the
connector SDK and its dependencies into a single executable file (see
``tools/build-connector-python.py``). Native extensions cannot be
imported from inside a zip archive, so the first run extracts the
archive to a cache directory named by the archive's own SHA-256 and
every later run reuses that tree; the connector then serves from the
extracted copy. Extraction is race-safe: concurrent first runs extract
to private staging directories and the rename into place is atomic, so
a process either sees the complete tree or extracts its own.
"""

from __future__ import annotations

import hashlib
import os
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

_MARKER = ".mash-connector-extracted"


def _archive() -> Path:
    candidate = Path(sys.path[0]).resolve()
    if not candidate.is_file():
        raise SystemExit("mash-agent-connector-py must run as a packed zipapp")
    return candidate


def _cache_home() -> Path:
    override = os.environ.get("XDG_CACHE_HOME")
    if override:
        return Path(override)
    return Path.home() / ".cache"


def _extracted_tree() -> Path:
    archive = _archive()
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    target = _cache_home() / "mash" / "agent-connector-py" / digest
    if (target / _MARKER).exists():
        return target
    target.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=f"{target.name}.", dir=target.parent))
    try:
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(staging)
        (staging / _MARKER).write_text("extracted\n", encoding="utf-8")
        try:
            os.rename(staging, target)
        except OSError:
            # Another connector process extracted the same archive
            # first; its tree is identical, so use it.
            if not (target / _MARKER).exists():
                raise
            shutil.rmtree(staging, ignore_errors=True)
    except BaseException:
        shutil.rmtree(staging, ignore_errors=True)
        raise
    return target


def main() -> None:
    tree = _extracted_tree()
    sys.path.insert(0, str(tree))
    from mash.connectors.__main__ import main as dispatch

    dispatch()


if __name__ == "__main__":
    main()
