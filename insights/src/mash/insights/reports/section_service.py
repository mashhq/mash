"""Read or validate one report section against the host's scoped history."""

from __future__ import annotations

from datetime import UTC, datetime
from pathlib import Path
from typing import Annotated, Literal

from pydantic import Field, model_validator

from ..errors import AnalyticsError
from ..models import Dataset, Record
from ..reflection import context, history
from ..reflection.memory import MemoryRows
from ..reflection.models import InterruptedChat, Period, ReflectionContext
from ..reflection.writeup_models import Generator
from .document_models import Builtin, Definition
from .reflections import ReflectionStore
from .section_drafts import Draft, Provenance
from .section_store import SectionResult, SectionStore


class ReportInput(Record):
    definition: Definition
    period: Period
    dataset: Dataset
    memory: MemoryRows | None = None
    interruptions: list[InterruptedChat] | None = None


class SectionRequest(ReportInput):
    operation: Literal["document_section"]
    kind: Builtin
    draft: Draft | None = None
    model: Annotated[str, Field(min_length=1, max_length=200)] | None = None
    expected_history_fingerprint: str | None = None
    expected_memory_fingerprint: str | None = None
    expected_source_revision: str | None = None

    @model_validator(mode="after")
    def selected_section(self) -> SectionRequest:
        if (self.draft is None) != (self.model is None):
            raise ValueError("A written section needs its generating model.")
        if (self.draft is None) != (self.expected_history_fingerprint is None):
            raise ValueError("A written section needs the history the model was shown.")
        if (self.draft is None) != (self.expected_source_revision is None):
            raise ValueError("A written section needs its source revision.")
        if self.draft is not None and self.draft.kind != self.kind:
            raise ValueError("The draft must be the requested section.")
        return self


def execute(request: SectionRequest, directory: Path) -> SectionResult | None:
    source = history.read(
        request.dataset,
        request.period,
        exclude_subagents=request.definition.scope.exclude_subagents,
    )
    store = SectionStore(directory)
    if request.draft is None:
        return store.get(request.definition, request.kind, source, request.memory)
    memory_fingerprint = (
        None if request.memory is None else request.memory.fingerprint()
    )
    if (
        source.fingerprint() != request.expected_history_fingerprint
        or request.dataset.source_revision != request.expected_source_revision
        or memory_fingerprint != request.expected_memory_fingerprint
    ):
        raise AnalyticsError(
            "report_history_changed",
            "The report's evidence changed while this section was written. "
            "Reload it before generating again.",
        )
    facts = measured(request, source, directory)
    saved = store.save(
        request.definition,
        request.draft,
        Provenance(
            period=request.period,
            source_revision=request.dataset.source_revision,
            generated_by=Generator(via="mashy", model=request.model),
            generated_at=datetime.now(UTC).isoformat(),
        ),
        source,
        facts,
        request.memory,
    )
    return SectionResult(state="current", saved=saved)


def measured(
    request: ReportInput, source: history.PeriodHistory, directory: Path
) -> ReflectionContext:
    """Use kept scoring without calling a model or losing paid scores on retry."""
    scope = request.definition.scope
    scores = ReflectionStore(directory, scope).scores(scope.nodes, request.period)
    return context.build(
        source,
        request.interruptions,
        None if scores is None else scores.pushback,
        request.memory,
    )
