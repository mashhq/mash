"""Public Python session API backed by the configured Mash service."""

import threading
from pathlib import Path
from types import TracebackType
from typing import Literal, Self

from pydantic import TypeAdapter

from . import source
from .analysis.controls import (
    SDK_TIMELINE_MIN_UNITS,
    AnalysisControls,
    TimelineOptions,
    even_share_threshold,
)
from .analysis.models import (
    AnalysisLimits,
    AnalysisOptions,
    AnalysisPreview,
    AnalysisScope,
    LocalEmbeddings,
)
from .analysis.project_timeline import Interval, ProjectTimeline
from .analysis.results import RESULT, ClusterResult, TopicResult
from .analysis.scope import intersect
from .builder import QueryBuilder
from .builder_models import BuilderCatalog, CatalogRequest, Grain
from .errors import AnalyticsError
from .models import (
    Dataset,
    Limits,
    QueryRequest,
    Scalar,
    SchemaRequest,
    validate_parameters,
)
from .result import QueryResult
from .schema import Schema, Table
from .selection import canonical_scope
from .service import AnalysisQuery, Revision, RevisionRequest, SourceRequest
from .sessions import activity_sessions

PARAMETERS = TypeAdapter(dict[str, Scalar])


class Session:
    """Bounded service queries with source revisions attached to every result."""

    def __init__(
        self,
        *,
        executable: str = "mash",
        config: str | Path | None = None,
        nodes: list[str] | None = None,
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
        self._executable, self._config = executable, config
        self._nodes = list(nodes) if nodes is not None else None
        self._closed = False

    def __enter__(self) -> Self:
        self._check_open()
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_value: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self.close()

    def close(self) -> None:
        self._closed = True

    def _schema(self) -> Schema:
        self._check_open()
        return source.request(
            SchemaRequest(operation="schema"),
            TypeAdapter(Schema),
            executable=self._executable,
            config=self._config,
        )

    def tables(self) -> list[str]:
        return [table.name for table in self._schema().tables]

    def describe(self, table: str) -> Table:
        for definition in self._schema().tables:
            if definition.name == table:
                return definition
        raise AnalyticsError("unknown_table", f"Unknown analytical view {table!r}.")

    def builder_catalog(self) -> BuilderCatalog:
        """Discover the service's measures, fields, row grains and operations."""
        self._check_open()
        return source.request(
            CatalogRequest(),
            TypeAdapter(BuilderCatalog),
            executable=self._executable,
            config=self._config,
        )

    def query(self, grain: Grain | None = None) -> QueryBuilder:
        """Compose a typed query using the session's configured service and scope."""
        self._check_open()
        return QueryBuilder(self, grain=grain)

    def sql(
        self,
        sql: str,
        params: dict[str, Scalar] | None = None,
        *,
        limits: Limits | None = None,
        cancel_event: threading.Event | None = None,
    ) -> QueryResult:
        self._check_open()
        bounds = limits or Limits()
        parameters = validate_parameters(
            PARAMETERS.validate_python(params or {}, strict=True)
        )
        return source.request(
            QueryRequest(
                operation="query",
                nodes=self._nodes,
                selection=self._scope,
                sql=sql,
                parameters=parameters,
                limits=bounds,
            ),
            TypeAdapter(QueryResult),
            executable=self._executable,
            config=self._config,
            timeout_ms=bounds.timeout_ms,
            max_bytes=bounds.max_bytes,
            cancel_event=cancel_event,
        )

    def revision(self) -> Revision:
        """Read current source revisions without transferring history."""
        self._check_open()
        return source.request(
            RevisionRequest(nodes=self._nodes),
            TypeAdapter(Revision),
            executable=self._executable,
            config=self._config,
        )

    def dataset(self) -> Dataset:
        """Read bounded canonical records for custom numerical analysis."""
        self._check_open()
        return source.request(
            SourceRequest(nodes=self._nodes, selection=self._scope),
            TypeAdapter(Dataset),
            executable=self._executable,
            config=self._config,
        )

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
        return activity_sessions(
            self, idle_minutes=idle_minutes, limits=limits, cancel_event=cancel_event
        )

    def _check_open(self) -> None:
        if self._closed:
            raise AnalyticsError("session_closed", "This analytical session is closed.")

    def _analyse(
        self, options: AnalysisOptions, cancel_event: threading.Event | None = None
    ):
        self._check_open()
        options.refuse_retired_topic_model()
        return source.request(
            AnalysisQuery(
                nodes=self._nodes,
                request=options.model_copy(
                    update={"selection": intersect(self._scope, options.selection)}
                ),
            ),
            RESULT,
            executable=self._executable,
            config=self._config,
            timeout_ms=options.limits.timeout_ms,
            max_bytes=options.limits.max_response_bytes,
            cancel_event=cancel_event,
        )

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
                controls=controls or AnalysisControls.cleaned(),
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
        time_zone: str | None = None,
    ) -> TopicResult:
        """Find recurring themes; days and timeline bins count in time_zone.

        Without a zone they are UTC days. Name the home zone (an IANA name
        such as "Europe/Berlin") to count the days the dashboard shows.
        """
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
                controls=controls or AnalysisControls.cleaned(),
                timeline=timeline,
                time_zone=time_zone,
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
        min_share: float | None = None,
        min_units: int = SDK_TIMELINE_MIN_UNITS,
        time_zone: str | None = None,
    ) -> ProjectTimeline:
        """Analyse canonical dialogue and return dated, source-linked project phases.

        Turn units keep changes within long chats visible. Supplied category
        controls can give the phases the caller's own workflow vocabulary.
        The default response budget is 8 MB to retain dated source evidence.
        The default min_share is twice an even share of the topics (0.25 for
        eight), so a theme that merely holds its part of every period does not
        form a phase. Bins are calendar days, weeks or months in time_zone, UTC
        without one.
        """
        options = TimelineOptions(
            interval=interval,
            min_share=(
                even_share_threshold(topic_count) if min_share is None else min_share
            ),
            min_units=min_units,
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
            time_zone=time_zone,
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
        time_zone: str | None = None,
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
                or AnalysisControls.cleaned(
                    cluster_algorithm="auto",
                    projection="umap",
                ),
                time_zone=time_zone,
            ),
            cancel_event,
        )
        assert isinstance(result, ClusterResult)
        return result


def connect(
    *,
    executable: str = "mash",
    config: str | Path | None = None,
    nodes: list[str] | None = None,
    scope: AnalysisScope | None = None,
    exclude_subagents: bool = False,
) -> Session:
    """Connect to Mash's configured service, on loopback or another machine.

    SQL executes on the service's PostgreSQL database. Each operation reads
    current history and includes its source revision and coverage. Scope dates
    select message times in [start, end). Numerical algorithms receive only
    their bounded selection of canonical records. Credentials remain in Mash.
    """
    return Session(
        executable=executable,
        config=config,
        nodes=nodes,
        scope=scope,
        exclude_subagents=exclude_subagents,
    )
