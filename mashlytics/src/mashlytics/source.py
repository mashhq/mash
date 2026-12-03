"""Bounded invocation of the canonical Rust snapshot reader."""

import subprocess
import threading
from pathlib import Path

from pydantic import ValidationError

from .errors import AnalyticsError
from .models import Snapshot

MAX_SOURCE_BYTES = 256 * 1024 * 1024


def read_snapshot(
    executable: str,
    config: str | Path | None,
    *,
    database: str | Path | None = None,
    shared: bool = False,
) -> Snapshot:
    command = [executable]
    if config is not None:
        command.extend(["--config", str(config)])
    if database is not None:
        command.extend(["--db", str(database)])
    command.extend(["query", "--analytics-source"])
    if shared:
        command.append("--shared")
    timed_out = threading.Event()
    try:
        with subprocess.Popen(
            command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL
        ) as process:

            def terminate() -> None:
                timed_out.set()
                process.kill()

            timer = threading.Timer(120, terminate)
            timer.start()
            try:
                assert process.stdout is not None
                raw = process.stdout.read(MAX_SOURCE_BYTES + 1)
                if len(raw) > MAX_SOURCE_BYTES:
                    process.kill()
                    raise AnalyticsError(
                        "source_too_large", "Snapshot exceeds 256 MiB."
                    )
                process.wait()
                if timed_out.is_set():
                    raise AnalyticsError("source_timeout", "Reading silver timed out.")
                if process.returncode:
                    raise AnalyticsError(
                        "source_unavailable",
                        "Mash could not provide an analytics snapshot.",
                    )
            finally:
                timer.cancel()
                timer.join()
    except OSError as error:
        raise AnalyticsError(
            "source_unavailable", "Could not run the Mash snapshot reader."
        ) from error
    try:
        return Snapshot.model_validate_json(raw)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_snapshot", "Mash returned an incompatible snapshot."
        ) from error
