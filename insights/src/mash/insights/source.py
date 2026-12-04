"""Bounded invocation of the canonical Rust snapshot reader."""

from __future__ import annotations

import subprocess
import threading
import time
from pathlib import Path
from typing import TYPE_CHECKING

import orjson
from pydantic import ValidationError

from .errors import AnalyticsError
from .models import Snapshot

if TYPE_CHECKING:
    from .analysis.models import AnalysisOptions

MAX_SOURCE_BYTES = 256 * 1024 * 1024


def read_snapshot(
    executable: str,
    config: str | Path | None,
    *,
    database: str | Path | None = None,
    shared: bool = False,
    analysis: AnalysisOptions | None = None,
    deadline: float | None = None,
    cancel_event: threading.Event | None = None,
) -> Snapshot:
    command = [executable]
    if config is not None:
        command.extend(["--config", str(config)])
    if database is not None:
        command.extend(["--db", str(database)])
    command.extend(
        ["query", "--analytics-selection" if analysis else "--analytics-source"]
    )
    if shared:
        command.append("--shared")
    if analysis is not None:
        from .analysis.runtime import invoke

        selection = analysis.selection.model_dump(mode="json")
        selection["start"] = (
            int(analysis.selection.start.timestamp() * 1000)
            if analysis.selection.start
            else None
        )
        selection["end"] = (
            int(analysis.selection.end.timestamp() * 1000)
            if analysis.selection.end
            else None
        )
        payload = orjson.dumps({**selection, "text": analysis.text})
        if len(payload) > 60 * 1024:
            raise AnalyticsError(
                "selection_too_large",
                "The selection exceeds 60 KiB. "
                "Select fewer references or use project and date filters.",
            )
        raw = invoke(
            command,
            payload,
            deadline=deadline or time.monotonic() + 120,
            cancel_event=cancel_event,
            maximum=MAX_SOURCE_BYTES,
        )
        try:
            return Snapshot.model_validate_json(raw)
        except ValidationError as error:
            raise AnalyticsError(
                "invalid_snapshot", "Mash returned an incompatible snapshot."
            ) from error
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
