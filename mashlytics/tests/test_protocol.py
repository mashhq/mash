import subprocess
import sys

import orjson
import pytest

from mashlytics.__main__ import REQUEST, execute
from mashlytics.protocol import schemas
from mashlytics.result import QueryResult


def run(request):
    process = subprocess.run(
        [sys.executable, "-m", "mashlytics"],
        input=orjson.dumps(request),
        capture_output=True,
        check=True,
    )
    assert process.stderr == b""
    return orjson.loads(process.stdout)


def test_schema_needs_no_history():
    result = run({"operation": "schema"})
    assert result["ok"]
    assert len(result["result"]["tables"]) == 6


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
