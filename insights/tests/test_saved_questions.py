"""Saved wording survives retirement of the old execution-plan format."""

import orjson
import pytest
from pydantic import ValidationError

from mash.insights.__main__ import respond
from mash.insights.errors import AnalyticsError
from mash.insights.questions.models import SavedQuestion
from mash.insights.questions.store import QuestionStore, read


def question(identifier="1" * 32, wording="Where did I get stuck?"):
    return SavedQuestion(
        id=identifier,
        phrasings=[wording],
        saved_at="2026-12-15T10:00:00Z",
        saved_by="person",
    )


def call(directory, request):
    return orjson.loads(
        respond(
            orjson.dumps({"operation": "saved_questions", "request": request}),
            directory,
        )
    )


def test_saving_deduplicates_wording_without_equating_different_questions(tmp_path):
    store = QuestionStore(tmp_path)
    first = store.save(question())
    duplicate = store.save(question("2" * 32, " WHERE  did I get stuck! "))
    assert duplicate == first
    distinct = store.save(question("3" * 32, "What held me up?"))
    assert distinct.id != first.id
    assert len(store.all()) == 2
    with pytest.raises(AnalyticsError, match="already saved"):
        store.save(question(wording="A different question"))
    assert store.all() == [first, distinct]


def test_old_file_retains_every_phrasing_and_identity_without_rewriting(tmp_path):
    store = QuestionStore(tmp_path)
    old = question().model_dump(mode="json")
    old["phrasings"].append("What held me up?")
    old.update(
        phrasing_digests=["a" * 64, "b" * 64],
        interpretation="Friction grouped",
        steps=[{"method": {"kind": "facts"}}],
        shape="c" * 64,
    )
    path = store.path(old["id"])
    original = orjson.dumps(old)
    path.write_bytes(original)
    held = store.all()[0]
    assert held.id == old["id"]
    assert held.phrasings == old["phrasings"]
    assert not {"steps", "shape", "interpretation"} & held.model_dump().keys()
    assert store.save(question("2" * 32, "What held me up?")) == held
    assert path.read_bytes() == original


def test_process_lists_saves_and_deletes_wording(tmp_path):
    saved = question()
    result = call(
        tmp_path, {"action": "save", "question": saved.model_dump(mode="json")}
    )
    assert result["ok"]
    assert result["result"]["questions"] == [saved.model_dump(mode="json")]
    assert call(tmp_path, {"action": "list"})["result"] == result["result"]
    assert call(tmp_path, {"action": "delete", "id": saved.id})["ok"]
    assert call(tmp_path, {"action": "list"})["result"]["questions"] == []


def test_invalid_input_and_mismatched_file_identity_are_rejected(tmp_path):
    with pytest.raises(ValidationError):
        question(wording="  ")
    with pytest.raises(ValidationError):
        SavedQuestion.model_validate({**question().model_dump(), "unexpected": True})
    store = QuestionStore(tmp_path)
    path = store.path("2" * 32)
    path.write_bytes(orjson.dumps(question().model_dump(mode="json")))
    with pytest.raises(AnalyticsError, match="does not match"):
        read(path)


@pytest.mark.parametrize("operation", ["question_methods", "question_patterns"])
def test_retired_operations_require_upgrade_without_writing(tmp_path, operation):
    answer = orjson.loads(
        respond(orjson.dumps({"operation": operation, "request": {}}), tmp_path)
    )
    assert answer["error"]["code"] == "upgrade_required"
    assert list(tmp_path.iterdir()) == []
