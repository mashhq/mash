"""An explicit one-shot export; no source writes, daemon or service connection."""

import sqlite3
from pathlib import Path

import click
from mash import exporter
from pydantic import BaseModel, Field

from . import source
from .convert import convert


class Failure(BaseModel):
    session: str
    reason: str


class Report(BaseModel):
    exported_chats: int = 0
    exported_records: int = 0
    skipped_metadata_rows: int = 0
    failures: list[Failure] = Field(default_factory=list)


def export_profile(profile: Path, inbox: Path, name: str) -> Report:
    origins = source.origins(profile)
    report = Report()
    with source.snapshot(profile) as db:
        sessions = source.sessions(db)
        parents = {session.id: session for session in sessions}
        writer = exporter.Inbox(name, root=inbox)
        for session in sessions:
            try:
                chat, skipped = convert(
                    session,
                    source.messages(db, session.id),
                    origins.get(session.id),
                    parents,
                )
                writer.write(chat, complete=True)
            except source.SourceError as error:
                report.failures.append(Failure(session=session.id, reason=str(error)))
                continue
            except exporter.InvalidChat:
                # Validation errors may include source text. Keep the report
                # useful without copying conversation bodies into logs.
                report.failures.append(
                    Failure(
                        session=session.id, reason="chat violates the inbox contract"
                    )
                )
                continue
            report.exported_chats += 1
            report.exported_records += len(chat.messages)
            report.skipped_metadata_rows += skipped
    return report


@click.command()
@click.option(
    "--profile",
    type=click.Path(path_type=Path, exists=True, file_okay=False),
    required=True,
    help="The one Hermes profile containing state.db and sessions/.",
)
@click.option(
    "--inbox",
    type=click.Path(path_type=Path, file_okay=False),
    required=True,
    help="Mash's inbox root; the exporter gets its own child directory.",
)
@click.option("--name", default="hermes-engineer", show_default=True)
def main(profile: Path, inbox: Path, name: str) -> None:
    """Export Hermes Engineer's saved conversations; Mash indexes them separately."""
    try:
        report = export_profile(profile, inbox, name)
    except (OSError, sqlite3.Error, source.SourceError, exporter.InvalidChat) as error:
        raise click.ClickException(
            "export could not read its source or write its inbox"
        ) from error
    click.echo(report.model_dump_json())
    if report.failures:
        raise click.exceptions.Exit(1)
