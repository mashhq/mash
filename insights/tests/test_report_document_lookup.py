import orjson
import pytest
from test_reflection import PERIOD, Builder, at, chat
from test_report_section_service import request

from mash.insights.__main__ import respond
from mash.insights.reflection import history
from mash.insights.reports.document_lookup import MAX_MESSAGES, MAX_TEXT
from mash.insights.reports.document_models import Definition
from mash.insights.reports.document_scope import Scope


def answer(built, lookup, **changes):
    dataset = built.dataset()
    payload = request(
        operation="document_lookup",
        dataset=dataset.model_dump(mode="json"),
        expected_source_revision=dataset.source_revision,
        expected_history_fingerprint=history.read(dataset, PERIOD).fingerprint(),
        lookup=lookup,
        **changes,
    )
    del payload["kind"]
    return orjson.loads(respond(orjson.dumps(payload)))


def test_read_never_crosses_source_chat_period_or_dialogue_boundary():
    built = Builder()
    first = built.add(chat("s-laptop", "same"))
    second = built.add(chat("s-desk", "same"))
    built.say(first, "user", "inside", at(2, 12))
    built.say(first, "assistant", "answer", at(2, 13))
    built.say(first, "user", "outside period", PERIOD.bounds_ms()[1])
    built.say(first, "tool", "tool secret", at(2, 14))
    built.say(first, "user", "automated", at(2, 15), origin="agent")
    built.say(second, "user", "other machine", at(2, 12))
    lookup = {"kind": "read_chat", "source_id": first.source_id, "chat_id": first.id}
    result = answer(built, lookup)
    assert result["ok"], result
    assert [item["text"] for item in result["result"]["messages"]] == [
        "inside",
        "answer",
    ]
    assert answer(built, lookup | {"message_id": "same-m2"})["result"]["messages"] == []
    assert answer(built, lookup | {"source_id": "unknown"})["result"]["messages"] == []


def test_read_centers_on_message_and_bounds_large_dialogue():
    built = Builder()
    item = built.add(chat("s-laptop", "long"))
    for i in range(40):
        built.say(item, "user", str(i) + "x" * (MAX_TEXT * 2), at(2, 12))
    result = answer(
        built,
        {
            "kind": "read_chat",
            "source_id": item.source_id,
            "chat_id": item.id,
            "message_id": "long-m20",
        },
    )["result"]
    assert result["more"]
    assert len(result["messages"]) == MAX_MESSAGES
    assert result["messages"][6]["message_id"] == "long-m20"
    assert all(
        len(message["text"]) == MAX_TEXT and message["clipped"]
        for message in result["messages"]
    )


def test_search_is_literal_and_keeps_match_in_bounded_excerpt():
    built = Builder()
    item = built.add(chat("s-laptop", "long"))
    built.say(item, "user", "x" * (MAX_TEXT * 2) + " A.*B end", at(2, 12))
    built.say(item, "assistant", "a.*b", at(2, 13))
    result = answer(built, {"kind": "search", "query": "a.*b", "by": "reader"})
    assert result["ok"], result
    [message] = result["result"]["messages"]
    assert "A.*B" in message["text"]
    assert message["clipped"]
    assert len(message["text"]) <= MAX_TEXT
    assert answer(built, {"kind": "search", "query": "   "})["ok"] is False


def test_search_uses_same_subagent_and_prompted_chat_selection_as_citations():
    built = Builder()
    child = built.add(chat("s-laptop", "child", is_subagent=True))
    quiet = built.add(chat("s-laptop", "quiet"))
    built.say(child, "user", "needle", at(2, 12))
    built.say(quiet, "assistant", "needle", at(2, 12))
    assert (
        answer(built, {"kind": "search", "query": "needle"})["result"]["messages"] == []
    )


def test_search_can_include_subagents_when_report_includes_them():
    built = Builder()
    child = built.add(chat("s-laptop", "child", is_subagent=True))
    built.say(child, "user", "needle", at(2, 12))
    definition = Definition(
        name="Including children",
        time_zone=PERIOD.time_zone,
        scope=Scope(exclude_subagents=False),
    )
    dataset = built.dataset()
    payload = request(
        operation="document_lookup",
        definition=definition.model_dump(mode="json"),
        dataset=dataset.model_dump(mode="json"),
        lookup={"kind": "search", "query": "needle"},
        expected_source_revision=dataset.source_revision,
        expected_history_fingerprint=history.read(
            dataset, PERIOD, exclude_subagents=False
        ).fingerprint(),
    )
    del payload["kind"]
    result = orjson.loads(respond(orjson.dumps(payload)))
    assert result["ok"], result
    assert [item["chat_id"] for item in result["result"]["messages"]] == ["child"]


def test_search_bounds_number_of_results_and_reports_more():
    built = Builder()
    item = built.add(chat("s-laptop", "many"))
    for _ in range(MAX_MESSAGES + 1):
        built.say(item, "user", "needle", at(2, 12))
    result = answer(built, {"kind": "search", "query": "needle"})["result"]
    assert len(result["messages"]) == MAX_MESSAGES
    assert result["more"]


@pytest.mark.parametrize(
    "field", ["expected_source_revision", "expected_history_fingerprint"]
)
def test_changed_evidence_refuses_lookup(field):
    built = Builder()
    payload = request(
        operation="document_lookup",
        lookup={"kind": "search", "query": "x"},
        dataset=built.dataset().model_dump(mode="json"),
        expected_source_revision="revision-1",
        expected_history_fingerprint=history.read(
            built.dataset(), PERIOD
        ).fingerprint(),
    )
    del payload["kind"]
    payload[field] = "old"
    result = orjson.loads(respond(orjson.dumps(payload)))
    assert result["error"]["code"] == "report_evidence_changed"
