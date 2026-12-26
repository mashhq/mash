"""Private, single-attempt process and artifact operations for fleet rollout."""

import hashlib
import json
import os
import shutil
import subprocess
import tempfile
from dataclasses import asdict, dataclass
from pathlib import Path


class Failure(RuntimeError):
    """The operation failed or its outcome needs inspection; never retry it."""


class StartFailed(Failure):
    """The candidate's start process was definitely not created."""


class CommandFailed(Failure):
    """A command returned an unsuccessful exit code, not a timeout or signal."""


def sync_directory(path: Path) -> None:
    descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


def replace(path: Path, data: bytes) -> None:
    descriptor, name = tempfile.mkstemp(dir=path.parent, prefix=".rollout-")
    try:
        with os.fdopen(descriptor, "wb") as output:
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
        os.replace(name, path)
        sync_directory(path.parent)
    finally:
        Path(name).unlink(missing_ok=True)


@dataclass(frozen=True)
class Record:
    step: str
    state: str


class Operations:
    def __init__(self, job: Path):
        # A new job is mandatory; an earlier uncertain job is never resumed.
        job.mkdir(mode=0o700)
        sync_directory(job.parent)
        self.job = job
        self.sequence = 0

    def record(self, step: str, state: str) -> None:
        replace(
            self.job / "state.json", json.dumps(asdict(Record(step, state))).encode()
        )

    def command(
        self,
        step: str,
        arguments: list[str],
        timeout: float = 600,
        *,
        check: bool = True,
    ) -> subprocess.CompletedProcess[bytes]:
        self.sequence += 1
        self.record(step, "started")
        output_path = self.job / f"{self.sequence:03d}-{step}.stdout"
        error_path = self.job / f"{self.sequence:03d}-{step}.stderr"
        with output_path.open("xb") as output, error_path.open("xb") as error:
            try:
                completed = subprocess.run(
                    ["env", "-u", "MASH_NODE_TOKEN", *arguments],
                    stdin=subprocess.DEVNULL,
                    stdout=output,
                    stderr=error,
                    timeout=timeout,
                    check=False,
                )
            except subprocess.TimeoutExpired as cause:
                self.record(step, "unknown")
                raise Failure(f"{step} timed out; inspect the retained job") from cause
        if output_path.stat().st_size > 1_048_576:
            self.record(step, "unknown")
            raise Failure(f"{step} exceeded its output bound")
        result = subprocess.CompletedProcess(
            arguments, completed.returncode, output_path.read_bytes(), b""
        )
        self.record(step, "succeeded" if result.returncode == 0 else "failed")
        if check and result.returncode != 0:
            if result.returncode < 0:
                raise Failure(f"{step} was interrupted; inspect the retained job")
            raise CommandFailed(f"{step} failed; inspect the retained job")
        return result

    def report(
        self, step: str, arguments: list[str], timeout: float = 600
    ) -> dict[str, object]:
        result = self.command(step, arguments, timeout)
        try:
            value = json.loads(result.stdout)
        except ValueError as cause:
            raise Failure(f"{step} returned invalid JSON") from cause
        if not isinstance(value, dict):
            raise Failure(f"{step} did not return an object")
        return value

    def start(self, program: Path) -> subprocess.Popen:
        self.record("candidate-start", "started")
        with (
            (self.job / "candidate-start.stdout").open("xb") as output,
            (self.job / "candidate-start.stderr").open("xb") as error,
        ):
            try:
                process = subprocess.Popen(
                    ["env", "-u", "MASH_NODE_TOKEN", str(program), "services", "start"],
                    stdin=subprocess.DEVNULL,
                    stdout=output,
                    stderr=error,
                )
            except OSError as cause:
                raise StartFailed(
                    "candidate start process could not be created"
                ) from cause
        replace(
            self.job / "candidate-start.json", json.dumps({"pid": process.pid}).encode()
        )
        return process


def digest(path: Path, *, executable: bool) -> str:
    if (
        path.is_symlink()
        or not path.is_file()
        or (executable and not os.access(path, os.X_OK))
    ):
        raise Failure("release artifact is missing or has an invalid file type or mode")
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def stage(mash: Path, server: Path, releases: Path, revision: str) -> Path:
    """Stage the binaries and their readers as a single immutable release."""
    files = {Path("mash"): (mash, True), Path("mash-server"): (server, True)}
    layout = {Path("."): {"mash", "mash-server"}}
    readers = Path("connectors/agent-readers")
    source_readers = mash.parent / readers
    if source_readers.exists() or source_readers.is_symlink():
        if source_readers.is_symlink() or source_readers.parent.is_symlink():
            raise Failure("candidate reader package contains a symlink")
        files[readers / "mash-agent-connector"] = (
            source_readers / "mash-agent-connector",
            True,
        )
        files[readers / "mash-agent-connector-py"] = (
            source_readers / "mash-agent-connector-py",
            True,
        )
        files[readers / "connectors.toml"] = (source_readers / "connectors.toml", False)
        layout[Path(".")].add("connectors")
        layout[readers.parent] = {"agent-readers"}
        layout[readers] = {
            "mash-agent-connector",
            "mash-agent-connector-py",
            "connectors.toml",
        }
    hashes = {
        name: digest(source, executable=executable)
        for name, (source, executable) in files.items()
    }
    releases.mkdir(mode=0o700, parents=True, exist_ok=True)
    target = releases / revision
    if target.exists() or target.is_symlink():
        for name, entries in layout.items():
            folder = target / name
            if (
                folder.is_symlink()
                or not folder.is_dir()
                or {entry.name for entry in folder.iterdir()} != entries
            ):
                raise Failure("candidate release directory is invalid")
        if any(
            digest(target / name, executable=executable) != hashes[name]
            for name, (_, executable) in files.items()
        ):
            raise Failure("candidate release already exists with different artifacts")
        return target / "mash"
    with tempfile.TemporaryDirectory(dir=releases, prefix=".candidate-") as directory:
        candidate = Path(directory)
        for name, (source, executable) in files.items():
            destination = candidate / name
            destination.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            with source.open("rb") as incoming, destination.open("xb") as outgoing:
                shutil.copyfileobj(incoming, outgoing, 64 * 1024)
                outgoing.flush()
                os.fchmod(outgoing.fileno(), source.stat().st_mode & 0o777)
                os.fsync(outgoing.fileno())
            if digest(destination, executable=executable) != hashes[name]:
                raise Failure("candidate artifact changed while staging")
        for name in reversed(layout):
            sync_directory(candidate / name)
        candidate.rename(target)
    sync_directory(releases)
    return target / "mash"


def point(launch: Path, program: Path, expected: Path) -> None:
    """Atomically switch the existing launch symlink; never replace a file."""
    if not launch.is_symlink():
        raise Failure("native deployment requires an existing launch symlink")
    if launch.resolve(strict=True) != expected:
        raise Failure("launch pointer changed during deployment")
    descriptor, name = tempfile.mkstemp(dir=launch.parent, prefix=".mash-pointer-")
    os.close(descriptor)
    temporary = Path(name)
    temporary.unlink()
    try:
        temporary.symlink_to(program)
        os.replace(temporary, launch)
        sync_directory(launch.parent)
    finally:
        temporary.unlink(missing_ok=True)
