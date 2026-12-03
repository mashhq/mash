"""Bounded DuckDB execution over a typed, in-memory silver snapshot."""

import math
import threading
import time
from datetime import UTC, date, datetime, timedelta
from datetime import time as datetime_time
from decimal import Decimal

import duckdb
import orjson

from .errors import AnalyticsError
from .models import Column, Limits, Provenance, Scalar, Snapshot
from .result import QueryResult
from .schema import TIMESTAMPS, describe_schema


def scalar(value: object) -> Scalar:
    """Keep exact decimals and large integers representable in JSON clients."""
    if value is None or isinstance(value, (str, bool)):
        return value
    if isinstance(value, int):
        return value if abs(value) <= 9_007_199_254_740_991 else str(value)
    if isinstance(value, float) and math.isfinite(value):
        return value
    if isinstance(value, Decimal):
        return str(value)
    if isinstance(value, (datetime, date, datetime_time)):
        return value.isoformat()
    raise AnalyticsError(
        "unsupported_result",
        "Cast nested, binary, interval or non-finite results to text.",
    )


def validate_identity(snapshot: Snapshot) -> None:
    sources = {source.id for source in snapshot.sources}
    if len(sources) != len(snapshot.sources):
        raise AnalyticsError("invalid_snapshot", "Duplicate source identity.")
    chats = {(chat.source_id, chat.id) for chat in snapshot.chats}
    for name in ("chats", "messages", "turns", "memories"):
        records = getattr(snapshot, name)
        keys = {(record.source_id, record.id) for record in records}
        if len(keys) != len(records):
            raise AnalyticsError("invalid_snapshot", f"Duplicate {name} identity.")
        if any(record.source_id not in sources for record in records):
            raise AnalyticsError("invalid_snapshot", "Unknown source identity.")
    for record in [*snapshot.messages, *snapshot.turns]:
        if (record.source_id, record.chat_id) not in chats:
            raise AnalyticsError("invalid_snapshot", "Unknown conversation identity.")


class Engine:
    def __init__(self, snapshot: Snapshot):
        validate_identity(snapshot)
        self.snapshot = snapshot.model_copy(deep=True)
        self.lock = threading.Lock()
        self.closed = False
        self.connection = duckdb.connect(
            config={
                "enable_external_access": "false",
                "autoload_known_extensions": "false",
                "autoinstall_known_extensions": "false",
                "allow_persistent_secrets": "false",
                "python_enable_replacements": "false",
                "threads": "2",
                "memory_limit": "256MB",
                "temp_directory": "",
            }
        )
        try:
            self.connection.execute("SET TimeZone = 'UTC'")
            self.connection.execute("SET lock_configuration = true")
            self._load()
        except (duckdb.Error, OverflowError, ValueError):
            self.connection.close()
            raise

    def _load(self) -> None:
        for table in describe_schema().tables:
            fields = ", ".join(f'"{c.name}" {c.type}' for c in table.columns)
            self.connection.execute(f'CREATE TABLE "{table.name}" ({fields})')
            records = getattr(self.snapshot, table.name)
            rows = []
            for record in records:
                row = []
                for column in table.columns:
                    value = getattr(record, column.name)
                    if column.name in TIMESTAMPS and value is not None:
                        value = datetime(1970, 1, 1, tzinfo=UTC) + timedelta(
                            milliseconds=value
                        )
                    row.append(value)
                rows.append(row)
            if rows:
                placeholders = ",".join("?" for _ in table.columns)
                self.connection.executemany(
                    f'INSERT INTO "{table.name}" VALUES ({placeholders})', rows
                )

    def close(self) -> None:
        with self.lock:
            if not self.closed:
                self.closed = True
                self.connection.close()

    def query(
        self,
        sql: str,
        parameters: dict[str, Scalar],
        limits: Limits,
        cancel_event: threading.Event | None = None,
    ) -> QueryResult:
        with self.lock:
            if self.closed:
                raise AnalyticsError("closed", "This analytics session is closed.")
            return self._query(sql, parameters, limits, cancel_event)

    def _query(self, sql, parameters, limits, cancel_event) -> QueryResult:
        if len(sql) > 100_000:
            raise AnalyticsError("invalid_query", "SQL exceeds 100,000 characters.")
        finished = threading.Event()
        interrupted: list[str] = []
        deadline = time.monotonic() + limits.timeout_ms / 1000

        def watch() -> None:
            while not finished.wait(0.005):
                if cancel_event is not None and cancel_event.is_set():
                    interrupted.append("cancelled")
                    self.connection.interrupt()
                    return
                if time.monotonic() >= deadline:
                    interrupted.append("timeout")
                    self.connection.interrupt()
                    return

        if cancel_event is not None and cancel_event.is_set():
            raise AnalyticsError("cancelled", "The analysis was cancelled.")
        watcher = threading.Thread(target=watch, daemon=True)
        watcher.start()
        try:
            statements = self.connection.extract_statements(sql)
            if (
                len(statements) != 1
                or statements[0].type != duckdb.StatementType.SELECT
            ):
                raise AnalyticsError("read_only", "Provide one read-only SELECT query.")
            cursor = self.connection.execute(statements[0], parameters)
            columns = [Column(name=c[0], type=str(c[1])) for c in cursor.description]
            if len({c.name for c in columns}) != len(columns):
                raise AnalyticsError(
                    "duplicate_columns", "Give each output column a unique alias."
                )
            rows: list[list[Scalar]] = []
            used_bytes = len(orjson.dumps([c.model_dump() for c in columns]))
            truncated = False
            while (raw_row := cursor.fetchone()) is not None:
                row = [scalar(value) for value in raw_row]
                used_bytes += len(orjson.dumps(row)) + 1
                if len(rows) >= limits.max_rows or used_bytes > limits.max_bytes:
                    truncated = True
                    break
                rows.append(row)
            if interrupted:
                raise AnalyticsError(interrupted[0], "The analysis was interrupted.")
            return QueryResult(
                columns=columns,
                rows=rows,
                truncated=truncated,
                provenance=Provenance(
                    snapshot_id=self.snapshot.snapshot_id,
                    sources=self.snapshot.sources,
                    sql=sql,
                    parameters=parameters,
                    executed_at=datetime.now(UTC).isoformat(),
                ),
                warnings=[
                    f"Source {source.node} has {source.coverage} coverage."
                    for source in self.snapshot.sources
                    if source.coverage != "complete"
                ],
            )
        except duckdb.Error as error:
            code = interrupted[0] if interrupted else "query_failed"
            raise AnalyticsError(code, str(error)) from error
        finally:
            finished.set()
            watcher.join()
