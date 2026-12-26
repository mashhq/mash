"""Codex provider server: rollout files and the paginated store together.

The packaged manifest names one executable per provider, and the Rust
reader served both Codex source kinds from a single process, so the
Python readers do the same. Enumeration unions the rollout and store
enumerators - their root shapes are disjoint (``.jsonl`` rollout files
versus ``thread_history_1.sqlite``) - and parsing routes on the located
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

from . import codex, codex_store
from .enrichment import enrich


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    yield from codex._enumerate(roots)
    yield from codex_store._enumerate(roots)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    if located.path.name == "thread_history_1.sqlite":
        return codex_store._parse(located)
    return codex._parse(located)


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "codex"), read_batch=True, read_current=True)


register(
    "codex",
    module="mash.connectors.codex_combined",
    rust_provider="codex",
)


if __name__ == "__main__":
    main()
