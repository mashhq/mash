"""Forgetting a chat removes the kept reflection copies that may hold it at once."""

import orjson
from test_reflection import PERIOD, november, writeup

from mash.insights.__main__ import respond
from mash.insights.reflection.service import execute
from mash.insights.reflection.writeup_models import ReflectionRequest


def forget(directory, *chat_ids: str) -> int:
    request = {"operation": "reflection_forget", "chat_ids": list(chat_ids)}
    answer = orjson.loads(respond(orjson.dumps(request), directory))
    assert answer["ok"], answer
    assert answer["result"]["kind"] == "reflection_forget_result"
    return answer["result"]["removed"]


def written(directory):
    """November's writeup and facts, and another month's naming its own chat."""
    request = ReflectionRequest(
        operation="reflection",
        dataset=november().dataset(),
        period=PERIOD,
        writeup=writeup(),
        fingerprint="f1",
    )
    assert execute(request, directory).writeup_state == "current"
    folder = directory / "reflections"
    (facts,) = folder.glob("*.facts.json")
    (november_copy,) = set(folder.glob("*.json")) - {facts}
    assert b"Round invoices half-even" in facts.read_bytes()
    other = orjson.loads(november_copy.read_bytes())
    other["chats"] = [{"source_id": "s-laptop", "chat_id": "december"}]
    december = folder / ("d" * 64 + ".json")
    december.write_bytes(orjson.dumps(other))
    return november_copy, december, facts


def test_forgetting_a_written_months_chat_removes_its_copies_at_once(tmp_path):
    november_copy, december, facts = written(tmp_path)
    assert forget(tmp_path, "web") == 2
    assert not november_copy.exists() and not facts.exists()
    # Another month's writeup names none of the forgotten chats and stays.
    assert december.exists()
    assert forget(tmp_path, "web") == 0


def test_forgetting_an_unwritten_chat_keeps_writeups_but_not_facts(tmp_path):
    november_copy, december, facts = written(tmp_path)
    assert forget(tmp_path, "unrelated") == 1
    assert november_copy.exists() and december.exists()
    # Facts copies are a cache of measurements and all go.
    assert not facts.exists()


def test_a_writeup_that_cannot_be_read_is_removed(tmp_path):
    folder = tmp_path / "reflections"
    folder.mkdir()
    (folder / ("a" * 64 + ".json")).write_bytes(b"not a writeup")
    (folder / ".report-interrupted").write_bytes(b"half a writeup")
    assert forget(tmp_path, "web") == 1
    assert sorted(path.name for path in folder.iterdir()) == [".lock"]


def test_forgetting_without_kept_reflections_succeeds(tmp_path):
    assert forget(tmp_path, "web") == 0
    assert not (tmp_path / "reflections").exists()
    # A runtime with no saved report storage has nothing kept.
    assert forget(None, "web") == 0
