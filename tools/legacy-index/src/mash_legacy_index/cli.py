"""`mash-legacy-convert`: turn a Mash 0.3 index into a directory for `mash import`."""

import os
import sqlite3
from pathlib import Path

import click
import orjson

from .convert import convert

HISTORY = "history.jsonl"
MANIFEST = "manifest.json"


def default_index() -> Path:
    return Path.home() / ".mash" / "mash.sqlite3"


@click.command()
@click.argument("directory", type=click.Path(path_type=Path))
@click.option(
    "--index",
    type=click.Path(exists=True, dir_okay=False, path_type=Path),
    default=default_index,
    show_default="~/.mash/mash.sqlite3",
    help="The Mash 0.3 index to read. It is opened read-only.",
)
@click.option(
    "--attachments-dir",
    type=click.Path(exists=True, file_okay=False, path_type=Path),
    help="Retained attachment files. Defaults to the index's own .attachments folder.",
)
def main(directory: Path, index: Path, attachments_dir: Path | None) -> None:
    """Write the history and memory of a Mash 0.3 index to a new private DIRECTORY.

    Import it into a Mash service with `mash import DIRECTORY`. The directory
    holds your chats in full: keep it private and delete it once imported.
    """
    if attachments_dir is None:
        beside = index.with_name(index.name + ".attachments")
        attachments_dir = beside if beside.is_dir() else None
    try:
        os.mkdir(directory, 0o700)
    except FileExistsError as error:
        raise click.ClickException(f"{directory} already exists; name a new directory") from error
    try:
        manifest, report = convert(index, directory / HISTORY, attachments_dir)
        path = directory / MANIFEST
        with os.fdopen(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb") as file:
            file.write(orjson.dumps(manifest.model_dump(), option=orjson.OPT_INDENT_2))
            file.flush()
            os.fsync(file.fileno())
    except (ValueError, sqlite3.Error, OSError) as error:
        for name in (HISTORY, MANIFEST):
            (directory / name).unlink(missing_ok=True)
        directory.rmdir()
        raise click.ClickException(str(error)) from error
    click.echo(
        orjson.dumps(
            {"directory": str(directory), "manifest": manifest.model_dump(), "report": report}
        ).decode()
    )
    click.echo(
        f"Converted {manifest.chats} chats and {manifest.messages} messages. "
        f"Next: mash import {directory}",
        err=True,
    )
