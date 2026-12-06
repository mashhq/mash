import math

import pytest
from pydantic import ValidationError

from mash.insights import Comparison, Contains, Limits, Membership, connect
from mash.insights.builder_expressions import BinaryExpression, LiteralExpression
from mash.insights.builder_models import (
    Aggregate,
    BuilderSpec,
    EvidenceOptions,
    SessionOptions,
)


@pytest.mark.parametrize("value", [2**63, -(2**63) - 1, math.inf, math.nan, []])
def test_invalid_filter_scalars_rejected(value):
    with pytest.raises((ValueError, ValidationError)):
        Comparison(op="eq", field="role", value=value)
    with pytest.raises((ValueError, ValidationError)):
        Membership(op="in", field="role", values=[value])


@pytest.mark.parametrize("value", [0, -1, True, "30", math.nan, math.inf, 1e308])
def test_session_threshold_rejects_invalid_values(value):
    with pytest.raises((ValueError, ValidationError)):
        SessionOptions(idle_minutes=value)
    with pytest.raises((ValueError, ValidationError)):
        connect(executable="must-not-run").activity_sessions(idle_minutes=value)


@pytest.mark.parametrize(
    "op", ["count_distinct", "sum", "mean", "min", "max", "percentile"]
)
def test_aggregates_require_fields(op):
    with pytest.raises(ValidationError, match="requires a field"):
        Aggregate(op=op, alias="n")


@pytest.mark.parametrize("percentile", [-0.1, 1.1, math.nan, math.inf])
def test_percentile_range_is_checked(percentile):
    with pytest.raises(ValidationError):
        Aggregate(
            op="percentile", field="duration_ms", alias="p", percentile=percentile
        )


def test_aggregate_specific_arguments_are_checked():
    with pytest.raises(ValidationError, match="percentile"):
        Aggregate(op="percentile", field="duration_ms", alias="p")
    with pytest.raises(ValidationError, match="percentile"):
        Aggregate(op="mean", field="duration_ms", alias="m", percentile=0.5)
    assert Aggregate(op="count", alias="rows").field is None


@pytest.mark.parametrize(
    "bounds",
    [[], [0], [0, 0], [5, 0], [-1, 0], [1, 5], list(range(33)), [0, 2**31], [0, 1.5]],
)
def test_duration_boundaries_are_checked(bounds):
    with pytest.raises(ValidationError):
        connect().query("sessions").duration_bins(
            "elapsed_minutes", bounds, alias="bin"
        )


@pytest.mark.parametrize("bounds", [[0, 1], list(range(32)), [0, 2**31 - 1]])
def test_duration_boundary_endpoints_match_the_compiler(bounds):
    request = (
        connect()
        .query("sessions")
        .duration_bins("elapsed_minutes", bounds, alias="bin")
        .request
    )
    assert request.model_dump()["group_by"][0]["boundaries"] == bounds


@pytest.mark.parametrize("limit", [0, 1001, 100_000])
def test_evidence_limit_matches_the_compiler(limit):
    with pytest.raises(ValidationError):
        connect(executable="must-not-run").query().measure("prompts").evidence(
            limit=limit
        )


def test_evidence_limit_accepts_both_supported_endpoints():
    assert EvidenceOptions().limit == 100
    for limit in (1, 1000):
        assert EvidenceOptions(limit=limit).limit == limit


@pytest.mark.parametrize("zone", ["Mars/Olympus", "../UTC", ""])
def test_unknown_timezones_are_checked(zone):
    with pytest.raises(ValidationError):
        connect().query().measure("prompts").time_bucket(
            "created_at", "day", alias="day", timezone=zone
        )


@pytest.mark.parametrize("date", ["2026-11-01", "2026-11-01T00:00:00", 123])
def test_between_requires_aware_dates(date):
    with pytest.raises((ValueError, ValidationError)):
        connect().query().measure("prompts").between(date, "2026-12-01T00:00:00Z")


def test_disjoint_scope_stays_empty():
    query = (
        connect()
        .query()
        .measure("prompts")
        .between("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z")
        .between("2027-01-01T00:00:00Z", "2027-02-01T00:00:00Z")
    )
    selection = query.request.selection
    assert selection is not None
    assert selection.chats == []
    assert selection.start is None


def test_empty_requests_and_invalid_limits_fail_before_transport():
    session = connect(executable="must-not-run")
    for query in (session.query(), session.query("messages")):
        for action in (query.inspect, query.run):
            with pytest.raises(ValueError, match="Choose"):
                action()
    with pytest.raises(ValidationError):
        session.query().limit(0)
    with pytest.raises(ValidationError):
        session.query().with_limits(Limits(timeout_ms=0))
    with pytest.raises(ValueError):
        session.query().measure("prompts", "responses", alias="both")


def test_expression_models_reject_unknown_fields_and_versions():
    with pytest.raises(ValidationError):
        BuilderSpec.model_validate({"version": 2, "measures": [{"name": "prompts"}]})
    with pytest.raises(ValidationError):
        Contains.model_validate({"field": "content", "value": "abc", "sql": "raw"})
    with pytest.raises(ValidationError):
        LiteralExpression(value=True)
    with pytest.raises(ValidationError):
        BinaryExpression.model_validate({"op": "execute", "sql": "DELETE"})
