"""One measured context and the enabled written sections of a report."""

from pathlib import Path
from typing import Literal

from ..models import Record
from ..reflection import history
from ..reflection.models import ReflectionContext
from .document_models import Builtin, BuiltinSection, SectionId
from .month_sections import adopt
from .section_service import ReportInput, measured
from .section_store import SectionResult, SectionStore


class ReadDocument(ReportInput):
    operation: Literal["document_read"]


class SectionRead(Record):
    id: SectionId
    kind: Builtin
    result: SectionResult | None


class DocumentRead(Record):
    context: ReflectionContext
    memory_fingerprint: str | None
    sections: list[SectionRead]


def execute(request: ReadDocument, directory: Path) -> DocumentRead:
    source = history.read(
        request.dataset,
        request.period,
        exclude_subagents=request.definition.scope.exclude_subagents,
    )
    adopt(directory, request.definition, source, request.memory)
    store = SectionStore(directory)
    return DocumentRead(
        context=measured(request, source, directory),
        memory_fingerprint=None
        if request.memory is None
        else request.memory.fingerprint(),
        sections=[
            SectionRead(
                id=section.id,
                kind=section.kind,
                result=store.get(
                    request.definition, section.kind, source, request.memory
                ),
            )
            for section in request.definition.sections
            if isinstance(section, BuiltinSection) and section.enabled
        ],
    )
