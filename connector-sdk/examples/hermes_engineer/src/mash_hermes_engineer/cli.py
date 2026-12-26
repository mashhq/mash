"""Serve one Hermes profile's saved conversations over Mash's connector pipe."""

import hashlib
import sqlite3
from dataclasses import dataclass
from os import stat_result
from pathlib import Path

import click
from mash import connector
from pydantic import ValidationError

from . import source
from .convert import convert


@dataclass(frozen=True)
class Revision:
    value: str
    activity_ns: int

    def observation(self, key: str) -> connector.Source:
        return connector.Source(
            key=key, revision=self.value, activity_ns=self.activity_ns
        )


def revision(profile: Path) -> Revision:
    database = (profile / "state.db").stat()
    files: list[stat_result | None] = [database]
    for path in (profile / "state.db-wal", profile / "sessions" / "sessions.json"):
        try:
            files.append(path.stat())
        except FileNotFoundError:
            files.append(None)
    signature = tuple(
        (stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns, stat.st_ctime_ns)
        if stat is not None
        else None
        for stat in files
    )
    return Revision(
        hashlib.sha256(repr(signature).encode()).hexdigest(),
        max(stat.st_mtime_ns for stat in files if stat is not None),
    )


def profile_root(roots: tuple[Path, ...]) -> Path:
    if len(roots) != 1:
        raise connector.InvalidChat("configure exactly one Hermes profile")
    return roots[0]


@dataclass(frozen=True)
class Catalog:
    profile: Path
    revision: Revision
    sessions: dict[str, source.Session]
    origins: dict[str, source.Origin]


class Reader:
    def __init__(self) -> None:
        self.catalog: Catalog | None = None

    def discover(self, roots: tuple[Path, ...]) -> tuple[list[connector.Source], bool]:
        profile = profile_root(roots)
        self.catalog = None
        before = revision(profile)
        try:
            with source.snapshot(profile) as db:
                sessions = {session.id: session for session in source.sessions(db)}
                origins = source.origins(profile)
            observed = [before.observation(session) for session in sessions]
        except (source.SourceError, sqlite3.Error, ValidationError) as error:
            raise connector.InvalidChat(
                "could not read Hermes session metadata"
            ) from error
        if revision(profile) != before:
            return [], False
        self.catalog = Catalog(profile, before, sessions, origins)
        return observed, True

    def read(
        self, roots: tuple[Path, ...], offered: connector.Source
    ) -> tuple[connector.Source, connector.Chat | None, connector.ReadDiagnostics]:
        profile = profile_root(roots)
        before = revision(profile)
        actual = before.observation(offered.key)
        if actual != offered:
            return actual, None, connector.ReadDiagnostics()
        catalog = self.catalog
        if (
            catalog is None
            or catalog.profile != profile
            or catalog.revision != before
            or offered.key not in catalog.sessions
        ):
            raise connector.InvalidChat("read a Hermes session from the current scan")
        try:
            with source.snapshot(profile) as db:
                chat = convert(
                    catalog.sessions[offered.key],
                    source.messages(db, offered.key),
                    catalog.origins.get(offered.key),
                    catalog.sessions,
                )
        except (source.SourceError, sqlite3.Error, ValidationError):
            # A session with records this connector cannot interpret is a
            # partial read, not a hard failure: report it through the
            # diagnostics and publish nothing for the session, so the host
            # keeps the last revision it could read whole.
            diagnostics = connector.ReadDiagnostics()
            diagnostics.record(
                provider="hermes-engineer",
                source=str(profile / "state.db"),
                line=0,
                column=0,
                category="data",
            )
            return revision(profile).observation(offered.key), None, diagnostics
        after = revision(profile)
        return (
            after.observation(offered.key),
            chat if after == before else None,
            connector.ReadDiagnostics(),
        )


@click.command()
def main() -> None:
    """Read Hermes history using the roots provided by Mash over stdin."""
    reader = Reader()
    connector.serve(reader.discover, reader.read)
