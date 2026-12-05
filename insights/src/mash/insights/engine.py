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
from .snapshot import validate_identity

LOAD_BATCH_SIZE = 2048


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


class Engine:
    def __init__(
        self,
        snapshot: Snapshot,
        *,
        cancel_event: threading.Event | None = None,
    ):
        load_deadline = time.monotonic() + 120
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
            self._load(load_deadline, cancel_event)
        except (AnalyticsError, duckdb.Error, OverflowError, ValueError):
            self.connection.close()
            raise

    def _load(self, deadline: float, cancel_event: threading.Event | None) -> None:
        for table in describe_schema().tables:
            if table.name not in self.snapshot.available_tables():
                continue
            fields = ", ".join(f'"{c.name}" {c.type}' for c in table.columns)
            self.connection.execute(f'CREATE TABLE "{table.name}" ({fields})')
            records = getattr(self.snapshot, table.name)
            # Column batches avoid one DuckDB execution per history record, without
            # enabling external readers or adding a DataFrame/Arrow dependency.
            expressions = ", ".join(
                f"unnest(CAST(? AS {column.type}[]))" for column in table.columns
            )
            for offset in range(0, len(records), LOAD_BATCH_SIZE):
                if cancel_event is not None and cancel_event.is_set():
                    raise AnalyticsError("cancelled", "Snapshot loading was cancelled.")
                if time.monotonic() >= deadline:
                    raise AnalyticsError(
                        "source_timeout", "Snapshot loading timed out."
                    )
                values = []
                for column in table.columns:
                    batch = []
                    for record in records[offset : offset + LOAD_BATCH_SIZE]:
                        value = getattr(record, column.name)
                        if column.name in TIMESTAMPS and value is not None:
                            value = datetime(1970, 1, 1, tzinfo=UTC) + timedelta(
                                milliseconds=value
                            )
                        batch.append(value)
                    values.append(batch)
                self.connection.execute(
                    f'INSERT INTO "{table.name}" SELECT {expressions}', values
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

    def _query(
        self,
        sql: str,
        parameters: dict[str, Scalar],
        limits: Limits,
        cancel_event: threading.Event | None,
    ) -> QueryResult:
        if len(sql) > 100_000:
            raise AnalyticsError("invalid_query", "SQL exceeds 100,000 characters.")
        finished = threading.Event()
        interrupted: list[str] = []
        deadline = time.monotonic() + limits.timeout_ms / 1000

        def watch() -> None:
            while not finished.wait(0.005):
                if (
                    not interrupted
                    and cancel_event is not None
                    and cancel_event.is_set()
                ):
                    interrupted.append("cancelled")
                if not interrupted and time.monotonic() >= deadline:
                    interrupted.append("timeout")
                if interrupted:
                    # Interruption just before DuckDB starts executing must also
                    # cancel the execution that follows the admission check.
                    self.connection.interrupt()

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
            result = QueryResult(
                columns=columns,
                rows=[],
                provenance=Provenance(
                    snapshot_id=self.snapshot.snapshot_id,
                    sources=[
                        source.model_copy(deep=True) for source in self.snapshot.sources
                    ],
                    sql=sql,
                    parameters=parameters,
                    executed_at=datetime.now(UTC).isoformat(),
                    scope=self.snapshot.scope,
                    excluded_undated_messages=self.snapshot.excluded_undated_messages,
                ),
                warnings=[
                    f"Source {source.node} has {source.coverage} coverage."
                    for source in self.snapshot.sources
                    if source.coverage != "complete"
                ],
            )
            if self.snapshot.scope is not None:
                result.warnings.append(
                    "Results cover the connection scope. Chat and turn times retain "
                    "their original bounds; memories and evidence require selected "
                    "messages."
                )
            if self.snapshot.excluded_undated_messages:
                result.warnings.append(
                    "Date filtering excluded "
                    f"{self.snapshot.excluded_undated_messages} "
                    "messages with unknown times."
                )
            # Include the success envelope and provenance in the byte budget.
            used_bytes = len(orjson.dumps({"ok": True, "result": result.model_dump()}))
            if used_bytes > limits.max_bytes:
                raise AnalyticsError(
                    "result_too_large", "Result metadata exceeds the byte limit."
                )
            truncated = False
            while (raw_row := cursor.fetchone()) is not None:
                if interrupted:
                    raise AnalyticsError(
                        interrupted[0], "The analysis was interrupted."
                    )
                row = [scalar(value) for value in raw_row]
                used_bytes += len(orjson.dumps(row)) + 1
                if len(result.rows) >= limits.max_rows or used_bytes > limits.max_bytes:
                    truncated = True
                    break
                result.rows.append(row)
            if interrupted:
                raise AnalyticsError(interrupted[0], "The analysis was interrupted.")
            result.truncated = truncated
            return result
        except duckdb.Error as error:
            code = interrupted[0] if interrupted else "query_failed"
            raise AnalyticsError(code, str(error)) from error
        finally:
            finished.set()
            watcher.join()
