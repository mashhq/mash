"""Embed source provenance in portable chart files."""

import struct
import zlib
from html import escape

import orjson

from .analysis.models import AnalysisProvenance
from .models import Provenance


def svg_metadata(svg: str, provenance: Provenance | AnalysisProvenance) -> str:
    metadata = escape(orjson.dumps(provenance.model_dump(mode="json")).decode())
    position = svg.index(">") + 1
    return (
        svg[:position]
        + f'<metadata id="mash.insights">{metadata}</metadata>'
        + svg[position:]
    )


def png_metadata(png: bytes, provenance: Provenance | AnalysisProvenance) -> bytes:
    # PNG iTXt carries UTF-8 metadata without converting international labels.
    payload = b"mash.insights\0\0\0\0\0" + orjson.dumps(
        provenance.model_dump(mode="json")
    )
    kind = b"iTXt"
    chunk = struct.pack(">I", len(payload)) + kind + payload
    chunk += struct.pack(">I", zlib.crc32(kind + payload))
    # The converter emits the mandatory 13-byte IHDR first (33 bytes with framing).
    return png[:33] + chunk + png[33:]
