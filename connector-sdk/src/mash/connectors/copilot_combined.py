"""Copilot provider server: CLI session state and editor chat together.

The packaged manifest names one executable per provider, and the Rust
reader served both Copilot source kinds from a single process, so the
Python readers do the same. Enumeration unions the CLI and chat
enumerators - their root shapes are disjoint (``events.jsonl`` files
versus ``state.vscdb`` stores) - and parsing routes on the located
path. Each half keeps its own reader; this module only routes, so the
parity-verified behaviour of both halves is unchanged.
"""

from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path

from mash.connector import Chat, ReadDiagnostics, Source, serve
from mash.connector.foundation import SourceProblem
from mash.connectors.common import Located, discover_from, read_stable
from mash.connectors.registry import register

from . import copilot_chat, copilot_cli
from .enrichment import enrich


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    yield from copilot_cli._enumerate(roots)
    yield from copilot_chat._enumerate(roots)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    if located.path.name == "state.vscdb":
        return copilot_chat._parse(located)
    return copilot_cli._parse(located)


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "copilot"), read_batch=True, read_current=True)


register(
    "copilot",
    module="mash.connectors.copilot_combined",
    rust_provider="copilot",
)


if __name__ == "__main__":
    main()
