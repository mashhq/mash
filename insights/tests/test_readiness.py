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
    / "crates/mash-stack/src/native/insights/readiness/check.json"
)


@pytest.mark.parametrize(
    ("index", "kind"), [(0, "preview"), (1, "topics")], ids=["preview", "topics"]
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
