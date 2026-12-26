from pathlib import Path

import pytest

from mash.connector import Chat, Message
from mash.connector.foundation import (
    Discovery,
    ReadDiagnostics,
    SourceProblem,
    connector_source_key,
    inventory_chat,
    isolate_stores,
    source_identity_key,
    stamp_file,
    walk_roots,
)


def test_source_identity_matches_rust_shape() -> None:
    path = Path("/tmp/history.db")
    # The key is the path rendered as the OS renders it, exactly what
    # Rust's Path display produces on the same platform.
    assert source_identity_key(path) == f"file:{path}"
    session = source_identity_key(path, "alpha")
    assert session.startswith("session:")
    assert session != source_identity_key(path, "beta")
    assert connector_source_key(path) != connector_source_key(path, "alpha")
    assert len(connector_source_key(path)) == 64


def test_stamp_changes_with_wal(tmp_path: Path) -> None:
    store = tmp_path / "opencode.db"
    store.write_bytes(b"store")
    before = stamp_file(store, include_wal=True)
    (tmp_path / "opencode.db-wal").write_bytes(b"wal")
    after = stamp_file(store, include_wal=True)
    assert after.size_bytes > before.size_bytes
    assert after.revision != before.revision
    assert after.source(store).key == connector_source_key(store)


def test_walk_roots_isolates_missing_root(tmp_path: Path) -> None:
    present = tmp_path / "present"
    present.mkdir()
    (present / "a.jsonl").write_text("{}\n")
    found = list(
        walk_roots(
            [tmp_path / "missing", present],
            lambda path, _explicit: path.suffix == ".jsonl",
        )
    )
    assert isinstance(found[0], SourceProblem)
    assert found[1:] == [present / "a.jsonl"]


def test_isolate_stores_continues_after_bad_store(tmp_path: Path) -> None:
    good = tmp_path / "good.db"
    bad = tmp_path / "bad.db"

    def enumerate_store(store: Path) -> list[str]:
        if store == bad:
            raise ValueError("bad store exploded")
        return [f"source:{store.name}"]

    found = list(isolate_stores([bad, good], enumerate_store))
    assert isinstance(found[0], SourceProblem)
    assert found[0].stage == "enumerate"
    assert found[1:] == ["source:good.db"]


def test_read_diagnostics_records_first_issue_only() -> None:
    diagnostics = ReadDiagnostics()
    diagnostics.record(
        provider="opencode",
        source="/tmp/opencode.db",
        line=4,
        column=1,
        category="syntax",
    )
    diagnostics.record(
        provider="opencode",
        source="/tmp/opencode.db",
        line=9,
        column=1,
        category="syntax",
    )
    assert diagnostics.malformed_records == 2
    assert diagnostics.first_record_issue == {
        "provider": "opencode",
        "source": "/tmp/opencode.db",
        "line": 4,
        "column": 1,
        "category": "syntax",
    }
    assert diagnostics.outcome == "incomplete"


def test_inventory_chat_counts_dialogue_and_tools() -> None:
    chat = Chat(id="chat-1")
    chat.add(Message(id="m1", role="user", text="hello"))
    chat.add(Message(id="m2", role="assistant", text="world"))
    inventory = inventory_chat(chat)
    assert inventory.messages == 2
    assert inventory.dialogue_messages == 2
    assert inventory.dialogue_characters == 10
    assert inventory.tool_records == 0


def test_discovery_serialises_problems() -> None:
    discovery = Discovery(
        complete=False,
        problems=[SourceProblem(stage="discover", reason="missing root")],
    )
    assert discovery.as_dict()["complete"] is False
    problems = discovery.as_dict()["problems"]
    assert isinstance(problems, list)
    assert problems[0]["reason"] == "missing root"


def test_problem_reason_is_bounded() -> None:
    problem = SourceProblem.from_exception("read", ValueError("x" * 1000))
    assert len(problem.reason) == 512
    assert problem.error_type == "ValueError"


@pytest.mark.parametrize("session", ["alpha", "beta"])
def test_session_keys_are_unambiguous(session: str) -> None:
    left = source_identity_key(Path("a:b"), session)
    right = source_identity_key(Path("a"), f"b:{session}")
    assert left != right
