"""Bind read-only SQL against the logical schema before reading canonical history."""

import threading
import time

import duckdb

from .engine import Engine
from .errors import AnalyticsError
from .models import ALL_TABLES, Limits, ReadPlan, Scalar, Snapshot, SnapshotScope
from .plan_parameters import bound_sql


def plan_query(
    sql: str,
    parameters: dict[str, Scalar],
    *,
    selection: SnapshotScope | None = None,
    limits: Limits | None = None,
    cancel_event: threading.Event | None = None,
) -> ReadPlan:
    """Use DuckDB's parser and binder without executing the user's query.

    Empty tables supply types only. External access and extension loading have
    already been disabled by Engine before the SQL reaches DuckDB.
    """
    if len(sql) > 100_000:
        raise AnalyticsError("invalid_query", "SQL exceeds 100,000 characters.")
    if cancel_event is not None and cancel_event.is_set():
        raise AnalyticsError("cancelled", "The analysis was cancelled.")
    engine = Engine(Snapshot(snapshot_id="schema", sources=[]))
    finished = threading.Event()
    interrupted: list[str] = []
    deadline = time.monotonic() + (limits or Limits()).timeout_ms / 1000

    def watch() -> None:
        while not finished.wait(0.005):
            if not interrupted and cancel_event is not None and cancel_event.is_set():
                interrupted.append("cancelled")
            if not interrupted and time.monotonic() >= deadline:
                interrupted.append("timeout")
            if interrupted:
                engine.connection.interrupt()

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        statements = engine.connection.extract_statements(sql)
        if len(statements) != 1 or statements[0].type != duckdb.StatementType.SELECT:
            raise AnalyticsError("read_only", "Provide one read-only SELECT query.")
        # Binding catches qualified unknown schemas, missing columns/functions and
        # invalid parameters. EXPLAIN never runs the selected query or reads history.
        engine.connection.execute("EXPLAIN " + sql, parameters)
        dependency_sql = (
            bound_sql(engine.connection, sql, parameters) if parameters else sql
        )
        names = {
            name.lower() for name in engine.connection.get_table_names(dependency_sql)
        }
        unknown = names - ALL_TABLES
        if unknown:
            raise AnalyticsError(
                "unknown_table", "Query references an unavailable analytical table."
            )
        if interrupted:
            raise AnalyticsError(interrupted[0], "Query planning was interrupted.")
        return ReadPlan.model_validate(
            {"tables": sorted(names | {"sources"}), "selection": selection}
        )
    except duckdb.Error as error:
        code = interrupted[0] if interrupted else "query_failed"
        raise AnalyticsError(code, str(error)) from error
    except RecursionError as error:
        raise AnalyticsError(
            "query_failed", "Query nesting exceeds the planner limit."
        ) from error
    finally:
        finished.set()
        watcher.join()
        engine.close()
