"""Isolate the renderer's global access policy and bound native chart exports."""

from __future__ import annotations

import sys
import time
from typing import Literal

import orjson
from pydantic import ValidationError
from vl_convert import vl_convert

from .analysis.runtime import invoke
from .errors import AnalyticsError
from .models import Record

MAXIMUM_INPUT = 32 * 1024 * 1024
MAXIMUM_OUTPUT = 64 * 1024 * 1024


class RenderRequest(Record):
    grammar: Literal["vega", "vega-lite"]
    format: Literal["svg", "png"]
    specification: dict


def render_chart(
    specification: dict,
    *,
    grammar: Literal["vega", "vega-lite"],
    format: Literal["svg", "png"],
) -> bytes:
    """Export through a fresh renderer with a 30-second process deadline."""
    request = RenderRequest(grammar=grammar, format=format, specification=specification)
    payload = request.model_dump_json().encode()
    if len(payload) > MAXIMUM_INPUT:
        raise AnalyticsError("export_too_large", "Chart input exceeds 32 MiB.")
    try:
        output = invoke(
            [sys.executable, "-m", "mash.insights.render"],
            payload,
            deadline=time.monotonic() + 30,
            cancel_event=None,
            maximum=MAXIMUM_OUTPUT,
        )
    except AnalyticsError as error:
        if error.code == "analysis_timeout":
            raise AnalyticsError(
                "export_timeout", "Chart export exceeded 30 seconds."
            ) from error
        raise AnalyticsError("export_failed", str(error)) from error
    signature = b"<svg" if format == "svg" else b"\x89PNG\r\n\x1a\n"
    if not output.startswith(signature):
        raise AnalyticsError("export_failed", "The renderer returned an invalid image.")
    return output


def convert(request: RenderRequest) -> bytes:
    # VlConvert 2 keeps its access settings globally. This function runs only in
    # our child process so notebook callers retain their own renderer settings.
    vl_convert.configure(
        num_workers=1,
        base_url=False,
        allowed_base_urls=[],
        auto_google_fonts=False,
        google_fonts=[],
        allow_google_fonts=False,
        vega_plugins=[],
        plugin_import_domains=[],
        allow_per_request_plugins=False,
        max_v8_heap_size_mb=256,
        max_v8_execution_time_secs=20,
    )
    if request.format == "svg":
        converter = (
            vl_convert.vega_to_svg
            if request.grammar == "vega"
            else vl_convert.vegalite_to_svg
        )
        return converter(request.specification).encode()
    converter = (
        vl_convert.vega_to_png
        if request.grammar == "vega"
        else vl_convert.vegalite_to_png
    )
    return converter(request.specification, scale=2)


def main() -> None:
    try:
        payload = sys.stdin.buffer.read(MAXIMUM_INPUT + 1)
        if len(payload) > MAXIMUM_INPUT:
            raise ValueError("Chart input exceeds 32 MiB.")
        output = convert(RenderRequest.model_validate_json(payload))
        if len(output) > MAXIMUM_OUTPUT:
            raise ValueError("Chart output exceeds 64 MiB.")
    except (ValidationError, ValueError, RuntimeError) as error:
        # Renderer errors can include the specification. Keep source text private.
        message = "The chart renderer could not produce an image."
        if isinstance(error, ValidationError):
            message = "Invalid chart export request."
        sys.stderr.buffer.write(orjson.dumps({"error": {"message": message}}))
        raise SystemExit(1) from None
    sys.stdout.buffer.write(output)


if __name__ == "__main__":
    main()
