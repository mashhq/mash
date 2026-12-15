"""Rung 2 of the question ladder: grouping phrases and recurring ordered steps."""

from pathlib import Path

import orjson

from mash.insights.__main__ import respond
from mash.insights.models import ChatRef
from mash.insights.questions.models import (
    AnswersRequest,
    FindAnswers,
    GetAnswer,
    PatternItem,
    PatternsRequest,
    RecordRef,
    SaveAnswer,
    SavedAnswer,
)
from mash.insights.questions.patterns import contains, execute
from mash.insights.questions.store import AnswerStore, forget
from mash.insights.questions.store import execute as keep

DIGEST = "a" * 64


def item(handle: str, text: str, chat: str) -> PatternItem:
    return PatternItem(handle=handle, text=text, chat=chat)


def test_similar_phrases_from_several_chats_form_one_group() -> None:
    items = [
        item("e1", "Chose Tailwind CSS for styling", "c1"),
        item("e2", "Kept Tailwind CSS utility classes", "c2"),
        item("e3", "Styling stays in Tailwind CSS", "c3"),
        item("e4", "Picked PostgreSQL for storage", "c1"),
        item("e5", "PostgreSQL remains the database", "c4"),
        item("e6", "One phrase about bananas", "c5"),
    ]
    result = execute(
        PatternsRequest(operation="question_patterns", kind="group", items=items)
    )
    labels = [group.label for group in result.groups]
    assert any("tailwind" in label for label in labels)
    tailwind = next(group for group in result.groups if "tailwind" in group.label)
    assert set(tailwind.items) == {"e1", "e2", "e3"}
    assert tailwind.chats == 3
    # A phrase from one chat alone is no group.
    assert all("bananas" not in label for label in labels)
    # The same input gives the same groups.
    again = execute(
        PatternsRequest(operation="question_patterns", kind="group", items=items)
    )
    assert again == result


def test_steps_before_the_anchor_recur_in_order() -> None:
    items = []
    for number in range(4):
        chat = f"c{number}"
        items += [
            item(f"a{number}", "Ran the full test suite", chat),
            item(f"b{number}", "Updated the changelog entry", chat),
            item(f"c{number}", "Published the public release", chat),
            item(f"d{number}", "Ran the full test suite again", chat),
        ]
    items.append(item("z1", "Updated the changelog entry", "c9"))
    result = execute(
        PatternsRequest(
            operation="question_patterns",
            kind="sequence",
            items=items,
            anchor=["release"],
        )
    )
    assert result.anchored_chats == 4
    top = result.patterns[0]
    assert len(top.steps) == 2
    assert "test" in top.steps[0]
    assert "changelog" in top.steps[1]
    assert top.chats == 4
    assert top.example == ["a0", "b0"]


def test_contains_reads_order() -> None:
    assert contains(("a", "b", "c"), ("a", "c"))
    assert not contains(("a", "b", "c"), ("c", "a"))


def saved(key: str, chat: str = "c1", record: str = "r1") -> SavedAnswer:
    return SavedAnswer(
        key=key,
        question_digest=DIGEST,
        scope_digest=DIGEST,
        plan_digest=DIGEST,
        source_revision="rev",
        saved_at="2026-12-15T10:00:00Z",
        chats=[ChatRef(source_id="s", chat_id=chat)],
        records=[RecordRef(source_id="s", record_id=record)],
        answer={"question": "Where did I get stuck?"},
    )


def test_kept_answers_are_found_and_forgotten(tmp_path: Path) -> None:
    store = AnswerStore(tmp_path)
    store.save(saved("1" * 64))
    store.save(saved("2" * 64, chat="c2", record="r2"))
    found = keep(
        AnswersRequest(
            operation="question_answers",
            request=FindAnswers(
                action="find", question_digest=DIGEST, scope_digest=DIGEST
            ),
        ),
        tmp_path,
    )
    assert len(found.answers) == 2
    assert forget(tmp_path, {"c1"}, set()) == 1
    assert store.get("1" * 64) is None
    assert forget(tmp_path, set(), {"r2"}) == 1
    got = keep(
        AnswersRequest(
            operation="question_answers",
            request=GetAnswer(action="get", key="2" * 64),
        ),
        tmp_path,
    )
    assert got.answers == []


def test_the_process_answers_both_operations(tmp_path: Path) -> None:
    raw = orjson.dumps(
        {
            "operation": "question_patterns",
            "kind": "group",
            "items": [{"handle": "e1", "text": "one", "chat": "c"}],
        }
    )
    answer = orjson.loads(respond(raw, tmp_path))
    assert answer["ok"] is True
    request = AnswersRequest(
        operation="question_answers",
        request=SaveAnswer(action="save", saved=saved("3" * 64)),
    )
    answer = orjson.loads(
        respond(orjson.dumps(request.model_dump(mode="json")), tmp_path)
    )
    assert answer["ok"] is True
    assert answer["result"]["answers"][0]["key"] == "3" * 64
