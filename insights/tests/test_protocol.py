import subprocess
import sys

import orjson
import pytest

from mash.insights.__main__ import REQUEST, execute
from mash.insights.protocol import schemas
from mash.insights.result import QueryResult


def run(request, reports_dir=None):
    arguments = [sys.executable, "-m", "mash.insights"]
    if reports_dir is not None:
        arguments += ["--reports-dir", str(reports_dir)]
    process = subprocess.run(
        arguments,
        input=orjson.dumps(request),
        capture_output=True,
        check=True,
    )
    assert process.stderr == b""
    return orjson.loads(process.stdout)


def test_schema_needs_no_history():
    result = run({"operation": "schema"})
    assert result["ok"]
    assert {table["name"] for table in result["result"]["tables"]} == {
        "sources",
        "chats",
        "messages",
        "turns",
        "tool_calls",
        "memories",
        "evidence",
    }


def test_query_protocol(snapshot):
    response = run(
        {
            "operation": "query",
            "snapshot": snapshot.model_dump(),
            "sql": "SELECT agent, count(*) AS n FROM chats GROUP BY agent",
            "chart": {"type": "bar", "x": "agent", "y": "n"},
        }
    )
    assert response["ok"]
    assert response["result"]["visualization"]["type"] == "bar"
    assert len(response["result"]["rows"]) == 2


@pytest.mark.parametrize(
    "payload",
    [
        {},
        {"operation": "schema", "unknown": 1},
        {"operation": "query", "sql": "SELECT 1"},
    ],
)
def test_invalid_requests_are_structured(payload):
    response = run(payload)
    assert response["ok"] is False
    assert response["error"]["code"] == "invalid_request"


def test_full_response_byte_limit(snapshot):
    request = REQUEST.validate_python(
        {
            "operation": "query",
            "snapshot": snapshot.model_dump(),
            "sql": "SELECT range AS x, range AS y FROM range(1000)",
            "limits": {"max_bytes": 1024},
            "chart": {"type": "line", "x": "x", "y": "y"},
        }
    )
    response = execute(request)
    result = QueryResult.model_validate(response["result"])
    result.enforce_byte_limit(1024)
    assert result.truncated
    assert len(orjson.dumps({"ok": True, "result": result.model_dump()})) <= 1024


def test_protocol_schemas_generated_from_models():
    schema = schemas()
    assert "Snapshot" in schema["request"]["$defs"]
    assert "QueryResult" in schema["response"]["$defs"]
    assert "ReportRequest" in schema["request"]["$defs"]


def test_report_process_round_trip(tmp_path, snapshot):
    base = {"operation": "report", "snapshot": snapshot.model_dump()}
    save = {
        **base,
        "request": {
            "action": "save",
            "definition": {
                "name": "Count",
                "sql": "SELECT count(*) AS n FROM chats",
            },
        },
    }
    assert run(save)["error"]["code"] == "reports_unavailable"
    response = run(save, tmp_path)
    assert response["ok"]
    report = response["result"]["reports"][0]
    refreshed = run(
        {
            **base,
            "request": {
                "action": "refresh",
                "id": report["id"],
                "expected_revision": report["revision"],
            },
        },
        tmp_path,
    )
    assert refreshed["ok"]
    assert refreshed["result"]["reports"][0]["result"]["rows"] == [[2]]
    stored = orjson.loads((tmp_path / f"{report['id']}.json").read_bytes())
    assert "result" not in stored
