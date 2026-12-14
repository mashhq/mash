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


def test_default_report_scope_reuses_monthly_writeup_and_facts(tmp_path):
    read(tmp_path, None)
    original = ReflectionStore(tmp_path).get(None, PERIOD)
    assert original is not None
    assert ReflectionStore(tmp_path, Scope()).get(None, PERIOD) == original
    assert cached(tmp_path, Scope()) == cached(tmp_path, None)
    assert (
        ReflectionStore(tmp_path, Scope(exclude_subagents=False)).get(None, PERIOD)
        is None
    )
    read(tmp_path, Scope())
    assert len(list((tmp_path / "reflections").glob("*.facts.json"))) == 1


def test_common_report_read_counts_existing_paid_monthly_scores(tmp_path):
    from test_reflection_scores import write

    from mash.insights.reports.document_models import Definition
    from mash.insights.reports.document_read import ReadDocument, execute

    built = november()
    scored, monthly = write(built, tmp_path)
    assert scored
    report = execute(
        ReadDocument(
            operation="document_read",
            definition=Definition(name="Your month", time_zone=PERIOD.time_zone),
            period=PERIOD,
            dataset=built.dataset(),
        ),
        tmp_path,
    )
    assert report.context.friction == monthly.context.friction
    assert report.context.friction is not None
    assert report.context.friction.prompts_scored == len(scored)
    assert len(list((tmp_path / "reflections").glob("*.scores.json"))) == 1


def test_custom_report_scoring_reuses_only_its_own_scope(tmp_path):
    from test_reflection_scores import judged

    from mash.insights.reflection.writeup_models import ReflectionPromptsRequest
    from mash.insights.reports.document_models import Definition
    from mash.insights.reports.document_read import ReadDocument, execute

    dataset = november().dataset()
    scope = Scope(projects=["project-a"], exporters=["hermes-engineer"])

    def candidates(selected):
        return service.prompts(
            ReflectionPromptsRequest(
                operation="reflection_prompts",
                dataset=dataset,
                period=PERIOD,
                scope=selected,
                scorer="scorer-1",
                limit=100,
            ),
            tmp_path,
        )

    first = candidates(scope)
    assert first.candidates
    scored = service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=dataset,
            period=PERIOD,
            scope=scope,
            pushback=judged(first.model_dump(mode="json")),
        ),
        tmp_path,
    )
    report = execute(
        ReadDocument(
            operation="document_read",
            definition=Definition(
                name="Scoped", time_zone=PERIOD.time_zone, scope=scope
            ),
            period=PERIOD,
            dataset=dataset,
        ),
        tmp_path,
    )
    assert report.context.friction == scored.context.friction
    assert candidates(scope).candidates == []
    assert candidates(scope).reused == len(first.candidates)
    assert candidates(None).candidates
    assert candidates(Scope(projects=["project-b"])).candidates


def test_machine_only_scope_reuses_scores_without_crossing_other_filters(tmp_path):
    from test_reflection_scores import judged

    from mash.insights.reports.reflections import SavedScores

    nodes = ["daikon"]
    saved = SavedScores(
        nodes=nodes,
        period=PERIOD,
        saved_at="2026-12-01T00:00:00Z",
        pushback=judged({"candidates": []}),
    )
    store = ReflectionStore(tmp_path)
    store.save_scores(saved)
    assert ReflectionStore(tmp_path, Scope(nodes=nodes)).scores(nodes, PERIOD) == (
        store.scores(nodes, PERIOD)
    )
    for scope in [
        Scope(),
        Scope(nodes=["another-machine"]),
        Scope(nodes=nodes, projects=["mash"]),
        Scope(nodes=nodes, exporters=["hermes-engineer"]),
        Scope(nodes=nodes, exclude_subagents=False),
    ]:
        assert ReflectionStore(tmp_path, scope).scores(scope.nodes, PERIOD) is None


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
