import orjson
from test_reflection import PERIOD
from test_report_section_service import answer, request

from mash.insights.__main__ import respond
from mash.insights.reports.document_models import BuiltinSection, Definition


def test_read_composes_enabled_sections_without_generating_missing_text(tmp_path):
    saved = answer(
        tmp_path,
        model="fixture/model",
        draft={
            "kind": "summary",
            "headline": "Your work",
            "summary": "You focused.",
        },
    )
    assert saved["ok"]
    definition = Definition(
        name="Weekly",
        time_zone=PERIOD.time_zone,
        sections=[
            BuiltinSection(id="numbers", kind="numbers"),
            BuiltinSection(id="summary", kind="summary", width="wide"),
            BuiltinSection(id="hidden", kind="observations", enabled=False),
            BuiltinSection(id="questions", kind="questions"),
        ],
    )
    payload = request(
        operation="document_read",
        definition=definition.model_dump(mode="json"),
    )
    del payload["kind"]
    response = orjson.loads(respond(orjson.dumps(payload), tmp_path))
    assert response["ok"], response
    result = response["result"]
    assert result["context"]["source_revision"] == "revision-1"
    assert (
        result["context"]["history_fingerprint"]
        == saved["result"]["saved"]["history_fingerprint"]
    )
    assert result["memory_fingerprint"] is None
    assert [section["id"] for section in result["sections"]] == [
        "numbers",
        "summary",
        "questions",
    ]
    assert result["sections"][0]["result"] is None
    assert result["sections"][1]["result"] == saved["result"]
    assert result["sections"][2]["result"] is None
    assert len(list((tmp_path / "sections").glob("*.json"))) == 1
