"""The made-up history `mash insights install` checks a built runtime with.

Mash sends each request in the fixture through the one-shot process protocol
and reads the answers with its own types; this keeps the runtime answering it.
"""

from pathlib import Path

import orjson
import pytest

from mash.insights.__main__ import respond

FIXTURE = (
    Path(__file__).resolve().parents[2]
    / "crates/mash-host/src/native/insights/readiness/check.json"
)


@pytest.mark.parametrize(
    ("index", "kind"), [(0, "preview"), (1, "prepare")], ids=["preview", "prepare"]
)
def test_the_install_check_is_answered(index, kind):
    fixture = orjson.loads(FIXTURE.read_bytes())
    request = {
        "operation": "analysis",
        "dataset": fixture["dataset"],
        "request": fixture["requests"][index],
        "embedding_batch": None,
    }
    answer = orjson.loads(respond(orjson.dumps(request)))
    assert answer["ok"], answer
    assert answer["result"]["kind"] == kind
    assert answer["result"]["source_revision"] == "readiness-check"
    if kind == "prepare":
        captured = orjson.loads((FIXTURE.parent / "prepare.json").read_bytes())
        assert answer == captured
        assert len(answer["result"]["units"]) == 6
        assert len({unit["fingerprint"] for unit in answer["result"]["units"]}) == 6
        assert {unit["ref"]["source_id"] for unit in answer["result"]["units"]} == {
            "check"
        }
        assert not answer["result"]["guidance"]
