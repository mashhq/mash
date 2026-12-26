#!/usr/bin/env python3
"""Build ``mash-agent-connector-py``, the Python connector readers as one file.

The readers package stages a single executable per reader kind. The
Python connectors need an interpreter plus two natively compiled
dependencies (blake3, pydantic-core), so the build packs the connector
SDK and its locked dependencies into a zipapp whose ``__main__.py``
(``packaging/connectors/agent-readers/python-main.py``) extracts the
archive to a content-addressed cache on first run and serves from
there. The archive is built deterministically - fixed entry timestamps
and order - so rebuilding the same source yields the same bytes, which
the rollout's identical-artifact check relies on.

The dependency wheels are resolved for the build machine's Python and
platform; the native rollout builds on the node class it deploys, so
build there (``tools/stage-connector-readers.sh`` does).
"""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent
BOOTSTRAP = REPOSITORY / "packaging/connectors/agent-readers/python-main.py"
SDK = REPOSITORY / "connector-sdk"
def _shebang() -> bytes:
    # Pin the interpreter that resolved the dependencies: an ambient
    # PATH lookup could find a Python whose ABI rejects the bundled
    # native extensions.
    return f"#!{sys.executable}\n".encode("utf-8")
FIXED_TIME = (1980, 1, 1, 0, 0, 0)


def _run(*arguments: str) -> None:
    subprocess.run(arguments, check=True)


# Installer bookkeeping that names the build machine's paths or cache
# state; dropping it (and its RECORD lines) keeps rebuilds byte-identical.
_UNSTABLE = {"direct_url.json", "uv_cache.json"}


def _stable_record(data: bytes) -> bytes:
    lines = [
        line
        for line in data.decode("utf-8").splitlines()
        if line.split(",", 1)[0].rsplit("/", 1)[-1] not in _UNSTABLE
    ]
    return ("\n".join(lines) + "\n").encode("utf-8")


def _assemble(site: Path, staging: Path) -> None:
    for entry in sorted(site.rglob("*")):
        if entry.is_dir():
            continue
        relative = entry.relative_to(site)
        if "__pycache__" in relative.parts or relative.suffix == ".pyc":
            continue
        if entry.name in _UNSTABLE:
            continue
        destination = staging / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        if entry.name == "RECORD" and entry.parent.name.endswith(".dist-info"):
            destination.write_bytes(_stable_record(entry.read_bytes()))
        else:
            shutil.copyfile(entry, destination)
    shutil.copyfile(BOOTSTRAP, staging / "__main__.py")


def _pack(staging: Path, output: Path) -> None:
    entries = sorted(
        (entry for entry in staging.rglob("*") if entry.is_file()),
        key=lambda entry: entry.relative_to(staging).as_posix(),
    )
    with output.open("wb") as raw:
        raw.write(_shebang())
        with zipfile.ZipFile(raw, "w", zipfile.ZIP_DEFLATED) as bundle:
            for entry in entries:
                info = zipfile.ZipInfo(
                    entry.relative_to(staging).as_posix(), date_time=FIXED_TIME
                )
                mode = 0o755 if entry.stat().st_mode & 0o111 else 0o644
                info.external_attr = mode << 16
                info.create_system = 3
                bundle.writestr(info, entry.read_bytes())
    output.chmod(0o755)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="where to write the executable")
    arguments = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="connector-python-") as temporary:
        work = Path(temporary)
        wheels = work / "wheels"
        wheels.mkdir()
        _run("uv", "build", "--wheel", "--out-dir", str(wheels), str(SDK))
        wheel = next(wheels.glob("*.whl"))
        site = work / "site"
        _run(
            "uv",
            "pip",
            "install",
            "--target",
            str(site),
            "--python",
            sys.executable,
            str(wheel),
        )
        staging = work / "staging"
        staging.mkdir()
        _assemble(site, staging)
        arguments.output.parent.mkdir(parents=True, exist_ok=True)
        _pack(staging, arguments.output)


if __name__ == "__main__":
    main()
