import subprocess
import sys

import orjson
import pytest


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
