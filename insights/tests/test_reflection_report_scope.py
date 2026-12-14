import pytest
from pydantic import ValidationError
from test_reflection import PERIOD, november, writeup

from mash.insights.reflection import service
from mash.insights.reflection.writeup_models import (
    ReflectionFactsRequest,
    ReflectionRequest,
)
from mash.insights.reports.document_scope import Scope
from mash.insights.reports.reflections import ReflectionStore, forget


def read(directory, scope):
    return service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=november().dataset(),
            period=PERIOD,
            scope=scope,
            fingerprint="same-revision",
            writeup=writeup(),
        ),
        directory,
    )


def cached(directory, scope):
    return service.cached(
        ReflectionFactsRequest(
            operation="reflection_facts",
            period=PERIOD,
            scope=scope,
            fingerprint="same-revision",
        ),
        directory,
    )


def test_same_period_and_revision_never_cross_report_scopes(tmp_path):
    first = Scope(projects=["project-a"], exporters=["hermes-engineer"])
    second = Scope(projects=["project-b"], exporters=["hermes-engineer"])
    read(tmp_path, first)
    assert cached(tmp_path, first) is not None
    assert cached(tmp_path, second) is None
    assert cached(tmp_path, None) is None
    read(tmp_path, None)
    assert cached(tmp_path, None) is not None
    assert cached(tmp_path, first) is not None
    assert cached(tmp_path, second) is None


def test_scope_order_does_not_duplicate_paid_results(tmp_path):
    read(tmp_path, Scope(projects=["b", "a", "a"]))
    assert cached(tmp_path, Scope(projects=["a", "b"])) is not None
    assert len(list((tmp_path / "reflections").glob("*.facts.json"))) == 1


def test_forgetting_history_removes_every_scoped_writeup_and_facts(tmp_path):
    scopes = [None, Scope(projects=["a"]), Scope(exporters=["hermes-engineer"])]
    for scope in scopes:
        read(tmp_path, scope)
    stored = ReflectionStore(tmp_path).get(None, PERIOD)
    assert stored is not None
    assert forget(tmp_path, {chat.chat_id for chat in stored.chats}) >= 6
    for scope in scopes:
        assert cached(tmp_path, scope) is None
        assert ReflectionStore(tmp_path, scope).get(None, PERIOD) is None


def test_mismatched_machine_scope_is_rejected():
    with pytest.raises(ValidationError, match="machines must match"):
        ReflectionFactsRequest(
            operation="reflection_facts",
            period=PERIOD,
            nodes=["laptop"],
            scope=Scope(nodes=["server"]),
            fingerprint="revision",
        )


def test_subagent_choice_reaches_reflection_facts():
    from mash.insights.reflection import history

    dataset = november().dataset()
    default = history.read(dataset, PERIOD)
    included = history.read(dataset, PERIOD, exclude_subagents=False)
    assert len(included.chats) == len(default.chats) + 1
    assert included.subagent_chats_excluded == 0
