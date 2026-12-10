"""Killable model workers and the installed Rust embedding boundary."""

import os
import subprocess
import sys
import threading
import time
from pathlib import Path

import orjson
from pydantic import BaseModel, ConfigDict, ValidationError

from ..errors import AnalyticsError
from ..models import Failure
from .models import AnalysisRequest, EmbeddingBatch, PreparedAnalysis
from .results import RESULT, AnalysisResult


class CommandError(BaseModel):
    model_config = ConfigDict(extra="ignore", strict=True)
    kind: str = "analysis_worker"
    message: str


class CommandFailure(BaseModel):
    model_config = ConfigDict(extra="ignore", strict=True)
    error: CommandError


def invoke(
    command: list[str],
    payload: bytes,
    *,
    deadline: float,
    cancel_event: threading.Event | None,
    maximum: int,
) -> bytes:
    """Terminate native computation on deadline/cancellation and reap the child."""
    if cancel_event is not None and cancel_event.is_set():
        raise AnalyticsError("cancelled", "Analysis was cancelled.")
    environment = {
        **os.environ,
        "OPENBLAS_NUM_THREADS": "1",
        "OMP_NUM_THREADS": "1",
        "MKL_NUM_THREADS": "1",
    }
    try:
        with subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=environment,
        ) as process:
            output = bytearray()
            errors = bytearray()
            overflow = threading.Event()

            def read_output() -> None:
                assert process.stdout is not None
                output.extend(process.stdout.read(maximum + 1))
                if len(output) > maximum:
                    overflow.set()
                    process.kill()

            def write_input() -> None:
                assert process.stdin is not None
                try:
                    process.stdin.write(payload)
                    process.stdin.close()
                except (BrokenPipeError, OSError):
                    pass  # The worker may exit before reading a rejected request.

            def read_errors() -> None:
                # Diagnostics are kept up to 64 KiB for a failure's message;
                # the rest is drained, never counted against the answer.
                assert process.stderr is not None
                errors.extend(process.stderr.read(64 * 1024))
                while process.stderr.read(64 * 1024):
                    pass

            reader = threading.Thread(target=read_output)
            writer = threading.Thread(target=write_input)
            error_reader = threading.Thread(target=read_errors)
            reader.start()
            writer.start()
            error_reader.start()
            try:
                while True:
                    if cancel_event is not None and cancel_event.is_set():
                        raise AnalyticsError("cancelled", "Analysis was cancelled.")
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        raise AnalyticsError(
                            "analysis_timeout", "Analysis reached its time limit."
                        )
                    try:
                        process.wait(timeout=min(remaining, 0.05))
                        break
                    except subprocess.TimeoutExpired:
                        continue
                reader.join()
                writer.join()
                error_reader.join()
                if overflow.is_set():
                    raise AnalyticsError(
                        "result_too_large", "Analysis output exceeds its byte limit."
                    )
                if process.returncode:
                    try:
                        failure = CommandFailure.model_validate_json(output or errors)
                    except ValidationError:
                        failure = None
                    if failure is not None:
                        raise AnalyticsError(failure.error.kind, failure.error.message)
                    raise AnalyticsError(
                        "analysis_worker", "The analysis worker exited unsuccessfully."
                    )
                return bytes(output)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                reader.join()
                writer.join()
                error_reader.join()
    except OSError as error:
        raise AnalyticsError(
            "analysis_unavailable", "Could not start the analytical worker."
        ) from error


def run(
    request: AnalysisRequest,
    *,
    deadline: float,
    cancel_event: threading.Event | None = None,
) -> AnalysisResult:
    maximum = max(
        request.request.limits.max_response_bytes,
        request.request.limits.max_text_bytes * 2 + 8_000_000,
    )
    output = invoke(
        [sys.executable, "-m", "mash.insights.analysis.worker"],
        request.model_dump_json().encode(),
        deadline=deadline,
        cancel_event=cancel_event,
        maximum=maximum,
    )
    response = orjson.loads(output)
    if response.get("ok") is False:
        failure = Failure.model_validate(response)
        raise AnalyticsError(failure.error.code, failure.error.message)
    return RESULT.validate_json(orjson.dumps(response["result"]))


def embed(
    prepared: PreparedAnalysis,
    *,
    executable: str,
    config: str | Path | None,
    device: str,
    deadline: float,
    cancel_event: threading.Event | None = None,
) -> EmbeddingBatch:
    command = [executable]
    if config is not None:
        command.extend(["--config", str(config)])
    command.extend(["query", "--analytics-embeddings"])
    inputs = [*prepared.units, *prepared.guidance]
    if (
        len(inputs) > 10_000
        or sum(len(item.content.encode()) for item in inputs) > 8_000_000
    ):
        raise AnalyticsError(
            "analysis_budget",
            "Selected units and guidance exceed the embedding budget "
            "of 10,000 texts or 8 MB; narrow or sample.",
        )
    payload = orjson.dumps(
        {
            "texts": [
                {"fingerprint": unit.fingerprint, "content": unit.content}
                for unit in inputs
            ],
            "device": device,
        }
    )
    output = invoke(
        command,
        payload,
        deadline=deadline,
        cancel_event=cancel_event,
        maximum=256 * 1024 * 1024,
    )
    try:
        return EmbeddingBatch.model_validate_json(output)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_embeddings", "Mash returned incompatible embeddings."
        ) from error
