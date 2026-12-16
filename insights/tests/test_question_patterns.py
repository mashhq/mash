"""Rung 2 of the question ladder: grouping phrases and recurring ordered steps."""

import hashlib
from pathlib import Path

import orjson

from mash.insights.__main__ import respond
from mash.insights.questions.models import (
    DeleteMethod,
    FindMethod,
    ListMethods,
    MethodsRequest,
    PatternItem,
    PatternsRequest,
    SavedMethod,
    SaveMethod,
)
from mash.insights.questions.patterns import contains, execute
from mash.insights.questions.store import MethodStore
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


def method(identifier: str, phrasing: str, shape: str) -> SavedMethod:
    return SavedMethod(
        id=identifier,
        phrasings=[phrasing],
        phrasing_digests=[hashlib.sha256(phrasing.encode()).hexdigest()],
        interpretation="Friction moments, grouped",
        steps=[{"id": "friction", "need": "snags", "method": {"kind": "facts"}}],
        shape=shape,
        saved_at="2026-12-15T10:00:00Z",
        saved_by="person",
    )


def test_saved_methods_merge_by_shape_and_are_found_by_phrasing(
    tmp_path: Path,
) -> None:
    store = MethodStore(tmp_path)
    store.save(method("1" * 32, "Where did I get stuck?", DIGEST))
    merged = store.save(method("2" * 32, "What held me up?", DIGEST))
    assert merged.id == "1" * 32
    assert merged.phrasings == ["Where did I get stuck?", "What held me up?"]
    store.save(method("3" * 32, "What stacks do I use?", "b" * 64))
    digest = hashlib.sha256(b"What held me up?").hexdigest()
    found = keep(
        MethodsRequest(
            operation="question_methods",
            request=FindMethod(action="find", phrasing_digest=digest),
        ),
        tmp_path,
    )
    assert [held.id for held in found.methods] == ["1" * 32]
    listed = keep(
        MethodsRequest(
            operation="question_methods", request=ListMethods(action="list")
        ),
        tmp_path,
    )
    assert len(listed.methods) == 2
    keep(
        MethodsRequest(
            operation="question_methods",
            request=DeleteMethod(action="delete", id="3" * 32),
        ),
        tmp_path,
    )
    assert [held.id for held in store.all()] == ["1" * 32]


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
    request = MethodsRequest(
        operation="question_methods",
        request=SaveMethod(action="save", method=method("4" * 32, "q", DIGEST)),
    )
    answer = orjson.loads(
        respond(orjson.dumps(request.model_dump(mode="json")), tmp_path)
    )
    assert answer["ok"] is True
    assert answer["result"]["methods"][0]["id"] == "4" * 32
