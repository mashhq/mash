"""Public Python session API."""

import threading
import time
from pathlib import Path
from types import TracebackType
from typing import Literal, Self

from pydantic import TypeAdapter

from .analysis import runtime
from .analysis.controls import AnalysisControls, TimelineOptions
from .analysis.models import (
    AnalysisLimits,
    AnalysisOptions,
    AnalysisPreview,
    AnalysisRequest,
    AnalysisScope,
    LocalEmbeddings,
    PreparedAnalysis,
)
from .analysis.project_timeline import Interval, ProjectTimeline
from .analysis.results import ClusterResult, TopicResult
from .engine import Engine
from .errors import AnalyticsError
from .models import (
    ALL_TABLES,
    Limits,
    ReadPlan,
    Scalar,
    Snapshot,
    TableName,
    validate_parameters,
)
from .planning import plan_query
from .result import QueryResult
from .schema import Table, describe_schema
from .selection import canonical_scope, select_snapshot
from .sessions import session_query
from .source import read_snapshot

PARAMETERS = TypeAdapter(dict[str, Scalar])


class Session:
    """An immutable source snapshot with serialized read-only query execution."""

    def __init__(
        self,
        snapshot: Snapshot | None = None,
        *,
        executable: str = "mash",
        config: str | Path | None = None,
        database: str | Path | None = None,
        shared: bool = False,
        scope: AnalysisScope | None = None,
        exclude_subagents: bool = False,
    ):
        self._scope = (
            canonical_scope(
                scope or AnalysisScope(), exclude_subagents=exclude_subagents
            )
            if scope is not None or exclude_subagents
            else None
        )
        if snapshot is not None and self._scope is not None:
            snapshot = select_snapshot(snapshot, self._scope)
        self._snapshot = snapshot.model_copy(deep=True) if snapshot else None
        self._explicit_snapshot = snapshot is not None
        self._engine = Engine(snapshot) if snapshot else None
        self._executable, self._config = executable, config
        self._database, self._shared = database, shared
        self._sources = self._snapshot.sources if self._snapshot else None
        self._source_lock = threading.RLock()
        self._closed = False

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
        with self._source_lock:
            self._closed = True
            if self._engine is not None:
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
        with self._source_lock:
            self._check_open()
            plan = plan_query(
                sql,
                parameters,
                selection=self._scope,
                limits=limits,
                cancel_event=cancel_event,
            )
            snapshot = self._load_snapshot(cancel_event, tables=frozenset(plan.tables))
            if self._engine is None or (
                not set(plan.tables) <= self._engine.snapshot.available_tables()
            ):
                replacement = Engine(snapshot, cancel_event=cancel_event)
                if self._engine is not None:
                    self._engine.close()
                self._engine = replacement
            self._pin_sources(snapshot)
            self._snapshot = snapshot
            return self._engine.query(sql, parameters, limits or Limits(), cancel_event)

    def _load_snapshot(
        self,
        cancel_event: threading.Event | None,
        deadline: float | None = None,
        *,
        tables: frozenset[TableName] = ALL_TABLES,
    ) -> Snapshot:
        with self._source_lock:
            self._check_open()
            if (
                self._snapshot is None
                or not tables <= self._snapshot.available_tables()
            ):
                if self._explicit_snapshot:
                    raise AnalyticsError(
                        "unloaded_table", "The supplied snapshot lacks required tables."
                    )
                required = tables | (
                    self._snapshot.available_tables() if self._snapshot else frozenset()
                )
                snapshot = read_snapshot(
                    self._executable,
                    self._config,
                    database=self._database,
                    shared=self._shared,
                    plan=ReadPlan(tables=sorted(required), selection=self._scope),
                    deadline=deadline,
                    cancel_event=cancel_event,
                )
                self._pin_sources(snapshot, commit=False)
                return snapshot
            return self._snapshot

    def activity_sessions(
        self,
        *,
        idle_minutes: float = 30,
        limits: Limits | None = None,
        cancel_event: threading.Event | None = None,
    ) -> QueryResult:
        """Split each chat at gaps greater than idle_minutes between dated messages.

        Duration is first-to-last recorded event within each session, in minutes.
        Single-event sessions have zero span. Scope boundaries clip event coverage.
        """
        sql, parameters = session_query(idle_minutes)
        result = self.sql(sql, parameters, limits=limits, cancel_event=cancel_event)
        unknown = self.sql(
            "SELECT count(*) AS missing FROM messages WHERE created_at IS NULL",
            cancel_event=cancel_event,
        ).rows[0][0]
        result.warnings.append(
            "Session durations span recorded events in the selected history; "
            "single-event sessions have zero duration."
        )
        if unknown:
            result.warnings.append(f"Excluded {unknown} messages with unknown times.")
        return result

    def _check_open(self) -> None:
        if self._closed:
            raise AnalyticsError("session_closed", "This analytical session is closed.")

    def _pin_sources(self, snapshot: Snapshot, *, commit: bool = True) -> None:
        with self._source_lock:
            self._check_open()
            if self._sources is not None and sorted(
                self._sources, key=lambda source: source.id
            ) != sorted(snapshot.sources, key=lambda source: source.id):
                raise AnalyticsError(
                    "source_changed",
                    "History changed during this session. "
                    "Reconnect to analyse its current version.",
                )
            if commit:
                self._sources = [
                    source.model_copy(deep=True) for source in snapshot.sources
                ]

    def _analyse(
        self, options: AnalysisOptions, cancel_event: threading.Event | None = None
    ):
        self._check_open()
        deadline = time.monotonic() + options.limits.timeout_ms / 1000
        snapshot = self._snapshot
        if self._scope is not None or (
            snapshot is not None and snapshot.available_tables() != ALL_TABLES
        ):
            snapshot = self._load_snapshot(cancel_event, deadline)
            self._pin_sources(snapshot)
            self._snapshot = snapshot
        if snapshot is None:
            snapshot = read_snapshot(
                self._executable,
                self._config,
                database=self._database,
                shared=self._shared,
                analysis=options,
                deadline=deadline,
                cancel_event=cancel_event,
            )
            self._pin_sources(snapshot)
        request = AnalysisRequest(
            operation="analysis", snapshot=snapshot, request=options
        )
        if options.needs_embeddings():
            prepared = runtime.run(
                request.model_copy(
                    update={
                        "request": options.model_copy(
                            update={"action": "prepare", "timeline": None}
                        )
                    }
                ),
                deadline=deadline,
                cancel_event=cancel_event,
            )
            assert isinstance(prepared, PreparedAnalysis)
            request.embedding_batch = runtime.embed(
                prepared,
                executable=self._executable,
                config=self._config,
                device=options.embeddings.device,
                deadline=deadline,
                cancel_event=cancel_event,
            )
        return runtime.run(request, deadline=deadline, cancel_event=cancel_event)

    def preview_analysis(
        self,
        *,
        unit: Literal["chat", "turn"] = "chat",
        text: Literal["user", "dialogue"] = "user",
        scope: AnalysisScope | None = None,
        sample_size: int | None = None,
        seed: int = 0,
        limits: AnalysisLimits | None = None,
        controls: AnalysisControls | None = None,
    ) -> AnalysisPreview:
        result = self._analyse(
            AnalysisOptions(
                action="preview",
                unit=unit,
                text=text,
                selection=scope or AnalysisScope(),
                sample_size=sample_size,
                seed=seed,
                limits=limits or AnalysisLimits(),
                controls=controls or AnalysisControls(),
            )
        )
        assert isinstance(result, AnalysisPreview)
        return result

    def topics(
        self,
        *,
        unit: Literal["chat", "turn"] = "chat",
        text: Literal["user", "dialogue"] = "user",
        scope: AnalysisScope | None = None,
        topic_count: int | Literal["auto"] = 8,
        embeddings: LocalEmbeddings | None = None,
        sample_size: int | None = None,
        seed: int = 0,
        limits: AnalysisLimits | None = None,
        cancel_event: threading.Event | None = None,
        controls: AnalysisControls | None = None,
        timeline: TimelineOptions | None = None,
    ) -> TopicResult:
        result = self._analyse(
            AnalysisOptions(
                action="topics",
                unit=unit,
                text=text,
                selection=scope or AnalysisScope(),
                topic_count=topic_count,
                embeddings=embeddings or LocalEmbeddings(),
                sample_size=sample_size,
                seed=seed,
                limits=limits or AnalysisLimits(),
                controls=controls or AnalysisControls(),
                timeline=timeline,
            ),
            cancel_event,
        )
        assert isinstance(result, TopicResult)
        return result

    def project_timeline(
        self,
        *,
        unit: Literal["chat", "turn"] = "turn",
        text: Literal["user", "dialogue"] = "user",
        scope: AnalysisScope | None = None,
        topic_count: int | Literal["auto"] = 8,
        embeddings: LocalEmbeddings | None = None,
        sample_size: int | None = None,
        seed: int = 0,
        limits: AnalysisLimits | None = None,
        cancel_event: threading.Event | None = None,
        controls: AnalysisControls | None = None,
        interval: Interval = "week",
        min_share: float = 0.15,
        min_units: int = 1,
    ) -> ProjectTimeline:
        """Analyse canonical dialogue and return dated, source-linked project phases.

        Turn units keep changes within long chats visible. Supplied category
        controls can give the phases the caller's own workflow vocabulary.
        The default response budget is 8 MB to retain dated source evidence.
        """
        options = TimelineOptions(
            interval=interval, min_share=min_share, min_units=min_units
        )
        topics = self.topics(
            unit=unit,
            text=text,
            scope=scope,
            topic_count=topic_count,
            embeddings=embeddings,
            sample_size=sample_size,
            seed=seed,
            limits=limits or AnalysisLimits(max_response_bytes=8_000_000),
            cancel_event=cancel_event,
            controls=controls,
            timeline=options,
        )
        assert topics.phases is not None
        return ProjectTimeline(**topics.phases.model_dump(), units=topics.units)

    def clusters(
        self,
        *,
        unit: Literal["chat", "turn"] = "chat",
        text: Literal["user", "dialogue"] = "user",
        scope: AnalysisScope | None = None,
        group_count: int | Literal["auto"] = "auto",
        embeddings: LocalEmbeddings | None = None,
        sample_size: int | None = None,
        seed: int = 0,
        limits: AnalysisLimits | None = None,
        cancel_event: threading.Event | None = None,
        controls: AnalysisControls | None = None,
    ) -> ClusterResult:
        result = self._analyse(
            AnalysisOptions(
                action="clusters",
                unit=unit,
                text=text,
                selection=scope or AnalysisScope(),
                group_count=group_count,
                embeddings=embeddings or LocalEmbeddings(),
                sample_size=sample_size,
                seed=seed,
                limits=limits or AnalysisLimits(),
                controls=controls
                or AnalysisControls(
                    cluster_algorithm="auto",
                    projection="umap",
                ),
            ),
            cancel_event,
        )
        assert isinstance(result, ClusterResult)
        return result


def connect(
    *,
    snapshot: Snapshot | None = None,
    executable: str = "mash",
    config: str | Path | None = None,
    database: str | Path | None = None,
    shared: bool = False,
    scope: AnalysisScope | None = None,
    exclude_subagents: bool = False,
) -> Session:
    """Connect to canonical silver, or use an explicit typed snapshot.

    The first operation pins source revisions. Analytical reads request selected
    dialogue; later selections and SQL reads must match those revisions or fail
    with source_changed. Reconnect for fresh history. Supplied snapshots remain
    fixed. SQL loads the required logical tables on demand. Additional tables
    require matching source revisions, and analysis requires a complete snapshot.
    All later operations remain within that scope. Its dates select message times
    in [start, end); retained chats and turns preserve their original time bounds.
    Python never reads SQLite files or agent-provider histories.
    """
    return Session(
        snapshot,
        executable=executable,
        config=config,
        database=database,
        shared=shared,
        scope=scope,
        exclude_subagents=exclude_subagents,
    )
