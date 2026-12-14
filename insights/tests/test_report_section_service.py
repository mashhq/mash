import orjson
import pytest
from test_reflection import PERIOD, november

from mash.insights.__main__ import respond
from mash.insights.reflection import history
from mash.insights.reports.document_models import Definition


def request(**changes):
    return {
        "operation": "document_section",
        "definition": Definition(name="Report", time_zone=PERIOD.time_zone).model_dump(
            mode="json"
        ),
        "period": PERIOD.model_dump(mode="json"),
        "kind": "summary",
        "dataset": november().dataset().model_dump(mode="json"),
        **changes,
    }


def answer(directory, **changes):
    if "draft" in changes:
        changes.setdefault("expected_source_revision", "revision-1")
        changes.setdefault(
            "expected_history_fingerprint",
            history.read(november().dataset(), PERIOD).fingerprint(),
        )
    return orjson.loads(respond(orjson.dumps(request(**changes)), directory))


def test_runtime_keeps_one_section_with_host_owned_provenance(tmp_path):
    assert answer(tmp_path) == {"ok": True, "result": None}
    written = answer(
        tmp_path,
        model="fixture/model",
        draft={
            "kind": "summary",
            "headline": "Your work",
            "summary": "You focused.",
        },
    )
    assert written["ok"]
    saved = written["result"]["saved"]
    assert saved["provenance"]["source_revision"] == "revision-1"
    assert saved["provenance"]["generated_by"] == {
        "via": "mashy",
        "agent": None,
        "model": "fixture/model",
    }
    assert answer(tmp_path)["result"] == written["result"]
    failed = answer(
        tmp_path,
        model="fixture/model",
        draft={
            "kind": "summary",
            "headline": "x" * 91,
            "summary": "Too long.",
        },
    )
    assert failed["error"]["code"] == "invalid_writeup"
    assert answer(tmp_path)["result"]["saved"] == saved


@pytest.mark.parametrize(
    "fields",
    [
        {"model": "fixture/model"},
        {"draft": {"kind": "summary", "headline": "Hello", "summary": "World"}},
        {
            "kind": "questions",
            "model": "fixture/model",
            "draft": {
                "kind": "summary",
                "headline": "Hello",
                "summary": "World",
            },
        },
        {"source_revision": "spoofed"},
    ],
)
def test_section_protocol_rejects_mismatched_and_spoofed_metadata(tmp_path, fields):
    response = answer(tmp_path, **fields)
    assert response["error"]["code"] == "invalid_request"
    assert not (tmp_path / "sections").exists()


def test_changed_history_is_not_saved_under_an_earlier_runs_provenance(tmp_path):
    response = answer(
        tmp_path,
        model="fixture/model",
        expected_history_fingerprint="earlier",
        draft={
            "kind": "summary",
            "headline": "Hello",
            "summary": "World",
        },
    )
    assert response["error"]["code"] == "report_history_changed"
    assert answer(tmp_path)["result"] is None


def test_changed_source_revision_is_not_saved_even_with_the_same_dialogue(tmp_path):
    response = answer(
        tmp_path,
        model="fixture/model",
        expected_source_revision="earlier",
        draft={
            "kind": "summary",
            "headline": "Hello",
            "summary": "World",
        },
    )
    assert response["error"]["code"] == "report_history_changed"
