"""Definition operations never read history or generate model-written sections."""

from __future__ import annotations

from datetime import UTC, datetime
from pathlib import Path
from typing import Annotated, Literal

from pydantic import Field, model_validator

from ..models import Record
from .document_models import Definition, PreparedDocument, SavedDocument
from .document_scope import resolve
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


Action = Annotated[
    ListReports
    | GetReport
    | SaveDocument
    | DeleteReport
    | DuplicateReport
    | PrepareDocument,
    Field(discriminator="action"),
]


class DocumentRequest(Record):
    operation: Literal["document"]
    request: Action


class DocumentResponse(Record):
    reports: list[SavedDocument] = Field(default_factory=list)
    prepared: PreparedDocument | None = None


def execute(request: DocumentRequest, directory: Path) -> DocumentResponse:
    store = DocumentStore(directory)
    action = request.request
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
                )
            ]
        )
    if isinstance(action, DeleteReport):
        store.delete(action.id, action.expected_revision)
        return DocumentResponse()
    return DocumentResponse(
        reports=[
            store.duplicate(
                action.id,
                action.expected_revision,
                action.name,
            )
        ]
    )
