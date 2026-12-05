"""Bounded calls to Mash's authenticated service through its typed CLI."""

import threading
import time
from pathlib import Path

from pydantic import BaseModel, TypeAdapter, ValidationError

from .analysis.runtime import invoke
from .errors import AnalyticsError

MAX_REQUEST_BYTES = 1024 * 1024
MAX_RESPONSE_BYTES = 256 * 1024 * 1024


def request[Result](
    payload: BaseModel,
    response: TypeAdapter[Result],
    *,
    executable: str,
    config: str | Path | None,
    timeout_ms: int = 120_000,
    max_bytes: int = MAX_RESPONSE_BYTES,
    cancel_event: threading.Event | None = None,
) -> Result:
    command = [executable]
    if config is not None:
        command.extend(["--config", str(config)])
    command.extend(["query", "--insights-request"])
    encoded = payload.model_dump_json().encode()
    if len(encoded) > MAX_REQUEST_BYTES:
        raise AnalyticsError("request_too_large", "Insights request exceeds 1 MiB.")
    try:
        raw = invoke(
            command,
            encoded,
            deadline=time.monotonic() + timeout_ms / 1000,
            cancel_event=cancel_event,
            maximum=min(max_bytes, MAX_RESPONSE_BYTES),
        )
    except AnalyticsError as error:
        if error.code == "analysis_unavailable":
            raise AnalyticsError("source_unavailable", "Could not run Mash.") from error
        raise
    try:
        return response.validate_json(raw)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_response", "Mash returned an incompatible Insights response."
        ) from error
