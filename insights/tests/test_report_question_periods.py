"""Old report readers never receive or overwrite an unsupported question scope."""

import orjson
import pytest

from mash.insights.__main__ import respond
from mash.insights.reports.document_models import Definition, QuestionSection
from mash.insights.reports.document_store import DocumentStore


def call(directory, action, *, question_periods=False):
    request = {"operation": "document", "request": action}
    if question_periods:
        request["question_periods"] = True
    return orjson.loads(respond(orjson.dumps(request), directory))


def definition(period="report"):
    return Definition(
        name="Storage decisions",
        time_zone="UTC",
        sections=[
            QuestionSection(
                id="storage", question="Did I consider SQLite?", period=period
            )
        ],
    )


def test_legacy_questions_keep_their_wire_shape_after_runtime_upgrade(tmp_path):
    saved = call(
        tmp_path, {"action": "save", "definition": definition().model_dump(mode="json")}
    )
    assert saved["ok"]
    report = saved["result"]["reports"][0]
    assert "period" not in report["definition"]["sections"][0]
    listed = call(tmp_path, {"action": "list"})
    assert listed["result"]["reports"] == [report]
    prepared = call(
        tmp_path, {"action": "prepare", "id": report["id"], "expected_revision": 1}
    )
    assert prepared["result"]["prepared"]["report"] == report


def test_reading_old_plan_preserves_file_until_revision_bound_save(tmp_path):
    store = DocumentStore(tmp_path)
    saved = store.save(definition("all_history"))
    path = store.directory / f"{saved.id}.json"
    document = orjson.loads(path.read_bytes())
    section = document["definition"]["sections"][0]
    section.update(plan={"steps": [{"method": "retired"}]}, planned_at=saved.created_at)
    original = orjson.dumps(document)
    path.write_bytes(original)

    loaded = store.get(saved.id, saved.revision)
    assert loaded == saved
    assert store.list() == [saved]
    assert path.read_bytes() == original

    revised = store.save(
        loaded.definition, identifier=loaded.id, expected_revision=loaded.revision
    )
    assert revised.id == saved.id
    assert revised.revision == saved.revision + 1
    persisted = orjson.loads(path.read_bytes())["definition"]["sections"][0]
    assert persisted["question"] == section["question"]
    assert persisted["period"] == "all_history"
    assert "plan" not in persisted and "planned_at" not in persisted


@pytest.mark.parametrize("action", ["list", "get", "prepare", "save", "duplicate"])
def test_legacy_access_to_all_history_requires_upgrade_and_changes_nothing(
    tmp_path, action
):
    store = DocumentStore(tmp_path)
    saved = store.save(definition("all_history"))
    request = {"action": action}
    if action != "list":
        request["id"] = saved.id
    if action in {"prepare", "save", "duplicate"}:
        request["expected_revision"] = saved.revision
    if action == "save":
        # Even a client that strips the unsupported field cannot overwrite it.
        request["definition"] = definition().model_dump(mode="json")
    if action == "duplicate":
        request["name"] = "Copy"
    before = {path.name: path.read_bytes() for path in store.directory.glob("*.json")}
    refused = call(tmp_path, request)
    assert refused["error"]["code"] == "upgrade_required"
    assert {
        path.name: path.read_bytes() for path in store.directory.glob("*.json")
    } == before
    current = call(tmp_path, {"action": "get", "id": saved.id}, question_periods=True)
    assert (
        current["result"]["reports"][0]["definition"]["sections"][0]["period"]
        == "all_history"
    )


def test_all_history_save_requires_opt_in_and_new_clients_can_change_it(tmp_path):
    request = {
        "action": "save",
        "definition": definition("all_history").model_dump(mode="json"),
    }
    assert call(tmp_path, request)["error"]["code"] == "upgrade_required"
    assert DocumentStore(tmp_path).list() == []
    created = call(tmp_path, request, question_periods=True)
    report = created["result"]["reports"][0]
    revised = call(
        tmp_path,
        {
            "action": "save",
            "id": report["id"],
            "expected_revision": report["revision"],
            "definition": definition().model_dump(mode="json"),
        },
        question_periods=True,
    )
    assert revised["ok"]
    assert call(tmp_path, {"action": "list"})["ok"]
