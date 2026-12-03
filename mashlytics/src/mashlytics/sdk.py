"""Public Python session API."""

import threading
from pathlib import Path
from types import TracebackType
from typing import Self

from pydantic import TypeAdapter

from .engine import Engine
from .errors import AnalyticsError
from .models import Limits, Scalar, Snapshot, validate_parameters
from .result import QueryResult
from .schema import Table, describe_schema
from .source import read_snapshot

PARAMETERS = TypeAdapter(dict[str, Scalar])


class Session:
    """An immutable source snapshot with serialized read-only query execution."""

    def __init__(self, snapshot: Snapshot):
        self._engine = Engine(snapshot)

    def __enter__(self) -> Self:
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_value: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self.close()

    def close(self) -> None:
        self._engine.close()

    def tables(self) -> list[str]:
        return [table.name for table in describe_schema().tables]

    def describe(self, table: str) -> Table:
        for definition in describe_schema().tables:
            if definition.name == table:
                return definition
        raise AnalyticsError("unknown_table", f"Unknown analytical view {table!r}.")

    def sql(
        self,
        sql: str,
        params: dict[str, Scalar] | None = None,
        *,
        limits: Limits | None = None,
        cancel_event: threading.Event | None = None,
    ) -> QueryResult:
        parameters = validate_parameters(
            PARAMETERS.validate_python(params or {}, strict=True)
        )
        return self._engine.query(sql, parameters, limits or Limits(), cancel_event)


def connect(
    *,
    snapshot: Snapshot | None = None,
    executable: str = "mash",
    config: str | Path | None = None,
    database: str | Path | None = None,
    shared: bool = False,
) -> Session:
    """Read a fresh silver snapshot through Mash, or use an explicit typed snapshot.

    Each connection keeps its snapshot fixed. Reconnect for fresh history.
    No SQLite files or agent-provider histories are read by Python.
    """
    if snapshot is None:
        snapshot = read_snapshot(executable, config, database=database, shared=shared)
    return Session(snapshot)
