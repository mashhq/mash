"""Discover upstream releases and verify synthetic native history with Mash."""

from __future__ import annotations

import argparse
import hashlib
import json  # GitHub, release feeds and the connector use JSON. Keep CI dependency-free.
import platform
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Final
from urllib.request import urlopen

from connector_canary_capture import CaptureUnavailable, capture, uses_fixture_model
from connector_canary_catalog import CHANNELS, VERSION, Channel
from connector_canary_model import FIXTURE_CHANNELS
from connector_canary_read import CanaryFailure, Snapshot, snapshot, verify

ROOT = Path(__file__).resolve().parents[1]
RUST_PROTOCOL = ROOT / "crates/mash-model/src/platform/connector.rs"
MAX_FEED = 4 * 1024 * 1024
SCHEMA: Final = 1


@dataclass(frozen=True)
class Release:
    channel: str
    reader: str
    version: str
    capture: str
    cache: str


@dataclass(frozen=True)
class Result:
    schema: int
    channel: str
    reader: str
    version: str
    system: str
    status: str
    detail: str


def valid_version(value: object) -> str:
    if not isinstance(value, str) or not VERSION.fullmatch(value):
        raise ValueError("Expected the publisher's bounded version identifier")
    return value


def release(name: str, channel: Channel, version: str | None) -> Release:
    if version is None:
        with urlopen(channel.feed, timeout=15) as response:
            data = response.read(MAX_FEED + 1)
        if len(data) > MAX_FEED:
            raise ValueError("Release feed exceeds its size bound")
        try:
            document = json.loads(data)
        except ValueError:
            document = data.decode("utf-8").strip()
        if channel.version_list and isinstance(document, list) and document:
            version = valid_version(document[0])
        elif not channel.version_list and isinstance(document, dict):
            version = valid_version(document.get("version"))
        elif not channel.version_list and isinstance(document, str):
            # A publisher that serves the current version as a bare document
            # (Grok Build's /latest) rather than a JSON publication.
            version = valid_version(document.strip())
        else:
            raise ValueError("Release feed did not contain the expected publication")
    version = valid_version(version)
    capture_kind = (
        "fixture" if name in FIXTURE_CHANNELS else channel.credential or "manual"
    )
    cache_material = f"{name}\0{version}"
    if capture_kind == "fixture":
        cache_material += "\0fixture"
    digest = hashlib.sha256(cache_material.encode()).hexdigest()[:20]
    return Release(name, channel.reader, version, capture_kind, digest)


def discover(selected: str | None, version: str | None) -> int:
    names = [selected] if selected else list(CHANNELS)
    if version is not None and selected is None:
        raise ValueError("Specify a channel to use an exact version")
    versions = []
    failures = []
    with ThreadPoolExecutor(max_workers=6) as pool:
        pending = {
            name: pool.submit(release, name, CHANNELS[name], version) for name in names
        }
        for name, result in pending.items():
            try:
                versions.append(asdict(result.result()))
            except (OSError, ValueError):
                failures.append(name)
    print(
        json.dumps(
            {"include": versions, "unreachable": failures}, separators=(",", ":")
        )
    )
    return 0 if versions else 1


def protocol_version() -> int:
    match = re.search(
        r"^pub const PROTOCOL_VERSION: u16 = (\d+);$",
        RUST_PROTOCOL.read_text(encoding="utf-8"),
        flags=re.MULTILINE,
    )
    if not match:
        raise ValueError("Unable to find the connector protocol version")
    return int(match[1])


def copy_roots(roots: list[Path], destination: Path) -> list[Path]:
    # Some readers derive source-local IDs from the path. Restore both
    # revisions under the same staging paths before comparing their IDs.
    destination.mkdir(mode=0o700)
    staged = []
    for root in roots:
        if not root.exists() or root.is_symlink():
            raise CaptureUnavailable("Fixture root is missing or is a symbolic link")
        target = destination / root.name
        if target.exists():
            raise CaptureUnavailable("Synthetic fixture roots must have distinct names")
        if root.is_dir():
            if any(path.is_symlink() for path in root.rglob("*")):
                raise CaptureUnavailable("Synthetic fixture contains a symbolic link")
            shutil.copytree(root, target)
        else:
            shutil.copyfile(root, target)
        staged.append(target)
    return staged


def inspect(args: argparse.Namespace) -> Result:
    channel = CHANNELS[args.channel]
    version = valid_version(args.version)
    reader = args.reader.resolve(strict=True)
    wire = protocol_version()

    def observe(roots: list[Path]) -> Snapshot:
        if not all(root.exists() for root in roots):
            raise CanaryFailure(
                "Capture did not produce the supported native storage root"
            )
        return snapshot(reader, channel.reader, roots, wire)

    def preserve(stage: str, roots: list[Path]) -> None:
        if args.keep is None:
            return
        path = args.keep / stage
        path.mkdir(mode=0o700)
        # These are private local diagnostics. Do not follow links or publish
        # the files without minimizing and reviewing the fixture.
        for root in roots:
            if root.is_dir():
                shutil.copytree(root, path / root.name, symlinks=True)

    try:
        if args.command == "verify":
            if sorted(path.name for path in args.before) != sorted(
                path.name for path in args.after
            ):
                raise CaptureUnavailable(
                    "Both fixture revisions must use the same root names"
                )
            with TemporaryDirectory(prefix="connector-canary-replay-") as directory:
                staging = Path(directory) / "sources"
                before = observe(copy_roots(args.before, staging))
                shutil.rmtree(staging)
                after = observe(copy_roots(args.after, staging))
        else:
            snapshots = []
            if args.keep is not None:
                args.keep.mkdir(mode=0o700)

            def first(roots: list[Path]) -> None:
                preserve("before", roots)
                snapshots.append(observe(roots))

            with TemporaryDirectory(prefix="connector-canary-") as directory:
                roots = capture(args.channel, channel, version, Path(directory), first)
                preserve("after", roots)
                before, after = snapshots[0], observe(roots)
        verify(before, after, records_tools=channel.records_tools)
        status, detail = (
            "passed",
            "Retained both turns and stable native session and message IDs",
        )
        if args.command == "capture" and uses_fixture_model(args.channel, channel):
            detail += " using the fixture model"
    except CaptureUnavailable as error:
        status, detail = "capture_unavailable", str(error)
    except CanaryFailure as error:
        status, detail = "reader_failure", str(error)
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError):
        status, detail = (
            "reader_failure",
            "Reader output or execution could not be verified",
        )
    return Result(
        SCHEMA, args.channel, channel.reader, version, platform.system(), status, detail
    )


def blocked(args: argparse.Namespace) -> Result:
    channel = CHANNELS[args.channel]
    requirement = (
        channel.credential or "a synthetic capture from the matching desktop release"
    )
    return Result(
        SCHEMA,
        args.channel,
        channel.reader,
        valid_version(args.version),
        platform.system(),
        "capture_unavailable",
        f"Capture requires {requirement}",
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    poll = commands.add_parser("releases", help="read the current stable release feeds")
    poll.add_argument("--channel", choices=CHANNELS)
    poll.add_argument("--version", type=valid_version)
    for command in ("capture", "verify", "blocked"):
        probe = commands.add_parser(command)
        probe.add_argument("channel", choices=CHANNELS)
        probe.add_argument("version", type=valid_version)
        probe.add_argument("--output", type=Path)
        if command != "blocked":
            probe.add_argument("--reader", type=Path, required=True)
        if command == "capture":
            probe.add_argument(
                "--keep",
                type=Path,
                help="copy synthetic native roots into a new private directory",
            )
        if command == "verify":
            probe.add_argument("--before", type=Path, nargs="+", required=True)
            probe.add_argument("--after", type=Path, nargs="+", required=True)
    args = parser.parse_args()
    if args.command == "releases":
        return discover(args.channel, args.version)
    result = blocked(args) if args.command == "blocked" else inspect(args)
    document = json.dumps(asdict(result), indent=2) + "\n"
    if args.output is not None:
        args.output.write_text(document, encoding="utf-8")
    sys.stdout.write(document)
    return {"passed": 0, "capture_unavailable": 3, "reader_failure": 4}[result.status]


if __name__ == "__main__":
    sys.exit(main())
