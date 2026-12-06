"""Typed requests to the configured Mash service through the CLI."""

from typing import Literal

from .analysis.models import AnalysisOptions
from .models import QueryScope, Record, Source


class AnalysisQuery(Record):
    operation: Literal["analysis"] = "analysis"
    nodes: list[str] | None = None
    request: AnalysisOptions


class SourceRequest(Record):
    operation: Literal["source"] = "source"
    nodes: list[str] | None = None
    selection: QueryScope | None = None


class RevisionRequest(Record):
    operation: Literal["revision"] = "revision"
    nodes: list[str] | None = None


class Revision(Record):
    source_revision: str
    sources: list[Source]
