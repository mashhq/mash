"""Definition operations never read history or generate model-written sections."""

from __future__ import annotations

import hashlib
from datetime import UTC, datetime
from pathlib import Path
from typing import Annotated, Literal

from pydantic import Field, model_validator

from ..models import Record
from .document_models import (
    Definition,
    MonthPreset,
    PreparedDocument,
    SavedDocument,
    require_question_periods,
)
from .document_scope import CalendarMonth, resolve
from .document_store import DocumentStore
from .models import DeleteReport, DuplicateReport, GetReport, ListReports, ReportId


class SaveDocument(Record):
    action: Literal["save"]
    definition: Definition
    id: ReportId | None = None
    expected_revision: Annotated[int, Field(ge=1)] | None = None

    @model_validator(mode="after")
    def revision_for_existing(self) -> SaveDocument:
        if (self.id is None) != (self.expected_revision is None):
            raise ValueError("Updating a report requires its id and revision.")
        return self


class PrepareDocument(Record):
    action: Literal["prepare"]
    id: ReportId
    expected_revision: Annotated[int, Field(ge=1)]


class PrepareMonth(Record):
    action: Literal["month"]
    preset: MonthPreset


Action = Annotated[
    ListReports
    | GetReport
    | SaveDocument
    | DeleteReport
    | DuplicateReport
    | PrepareDocument
    | PrepareMonth,
    Field(discriminator="action"),
]


class DocumentRequest(Record):
    operation: Literal["document"]
    request: Action
    question_periods: bool = False


class DocumentResponse(Record):
    reports: list[SavedDocument] = Field(default_factory=list)
    prepared: PreparedDocument | None = None


def execute(request: DocumentRequest, directory: Path) -> DocumentResponse:
    response = _execute(request, directory)
    reports = response.reports + (
        [response.prepared.report] if response.prepared else []
    )
    for report in reports:
        require_question_periods(report.definition, request.question_periods)
    return response


def _execute(request: DocumentRequest, directory: Path) -> DocumentResponse:
    action = request.request
    if isinstance(action, PrepareMonth):
        return DocumentResponse(prepared=prepare_month(action.preset))
    store = DocumentStore(directory)
    if isinstance(action, ListReports):
        return DocumentResponse(reports=store.list())
    if isinstance(action, GetReport):
        return DocumentResponse(reports=[store.get(action.id)])
    if isinstance(action, PrepareDocument):
        report = store.get(action.id, action.expected_revision)
        period = resolve(
            report.definition.period, report.definition.time_zone, datetime.now(UTC)
        )
        return DocumentResponse(
            prepared=PreparedDocument(
                report=report,
                period=period,
                scope_key=report.definition.scope_key(period),
            )
        )
    if isinstance(action, SaveDocument):
        return DocumentResponse(
            reports=[
                store.save(
                    action.definition,
                    identifier=action.id,
                    expected_revision=action.expected_revision,
                    question_periods=request.question_periods,
                )
            ]
        )
    if isinstance(action, DeleteReport):
        store.delete(action.id, action.expected_revision)
        return DocumentResponse()
    require_question_periods(
        store.get(action.id, action.expected_revision).definition,
        request.question_periods,
    )
    return DocumentResponse(
        reports=[
            store.duplicate(
                action.id,
                action.expected_revision,
                action.name,
            )
        ]
    )


def prepare_month(preset: MonthPreset) -> PreparedDocument:
    """A preset is a definition, not an implicit settings or saved-report write."""
    definition = Definition(
        name="Your month",
        time_zone=preset.time_zone,
        period=CalendarMonth(month=preset.month),
    )
    period = resolve(definition.period, definition.time_zone, datetime.now(UTC))
    key = definition.scope_key(period)
    return PreparedDocument(
        report=SavedDocument(
            id=hashlib.sha256(f"month-preset-v1:{key}".encode()).hexdigest()[:32],
            revision=1,
            created_at=period.start,
            updated_at=period.start,
            definition=definition,
        ),
        period=period,
        scope_key=key,
        preset=preset,
    )
