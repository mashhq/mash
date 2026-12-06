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


def test_chart_protocol(result_fixture):
    response = run(
        {
            "operation": "chart",
            "result": result_fixture(
                [("agent", "VARCHAR"), ("n", "BIGINT")],
                [["codex", 1], ["claude-code", 1]],
            ).model_dump(),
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


def test_full_response_byte_limit(result_fixture):
    request = REQUEST.validate_python(
        {
            "operation": "chart",
            "result": result_fixture(
                [("x", "BIGINT"), ("y", "BIGINT")], [[i, i] for i in range(1000)]
            ).model_dump(),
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
    assert "Dataset" in schema["request"]["$defs"]
    assert "QueryResult" in schema["response"]["$defs"]
    assert "ReportRequest" in schema["request"]["$defs"]


def test_report_process_round_trip(tmp_path, dataset, result_fixture):
    base = {"operation": "report", "dataset": dataset.model_dump()}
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
    action = {
        "action": "refresh",
        "id": report["id"],
        "expected_revision": report["revision"],
    }
    inspected = run({"operation": "report_inspect", "request": action}, tmp_path)[
        "result"
    ]
    query = inspected["resolved_query"]
    result = result_fixture(
        [("n", "BIGINT")], [[2]], sql=query["sql"], parameters=query["parameters"]
    )
    refreshed = run(
        {
            "operation": "report",
            "request": action,
            "resolved_revision": inspected["resolved_revision"],
            "resolved_query": query,
            "query_result": result.model_dump(),
        },
        tmp_path,
    )
    assert refreshed["ok"]
    assert refreshed["result"]["reports"][0]["result"]["rows"] == [[2]]
    stored = orjson.loads((tmp_path / f"{report['id']}.json").read_bytes())
    assert "result" not in stored


def test_python_process_rejects_sql_and_planning_even_with_dataset(dataset):
    for operation in ("query", "plan"):
        response = run(
            {"operation": operation, "dataset": dataset.model_dump(), "sql": "SELECT 1"}
        )
        assert response["error"]["code"] == "invalid_request"
