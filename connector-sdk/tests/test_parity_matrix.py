"""Enforcement for the #332 feature x agent parity matrix.

The matrix itself is checked-in data at ``connector-sdk/parity_matrix.json``
(the same file ``mash doctor`` embeds). This test keeps it honest in two
ways that do not need the staged stores, and one that does:

* every registered connector has a row covering exactly the ten features,
  and every ``supported-unexercised`` claim names an evidence token that
  really occurs in that family's reader modules;
* when the preserved Tier A stage is available (``MASH_PARITY_STAGE`` or
  ``/tmp/parity-stage``), each family's Python reader is run over a
  private copy of its staged stores (combined readers over the union of
  their constituents' roots) and the emitted chats' field population must
  match the matrix exactly: ``always`` on every chat, ``sometimes`` on
  some but not all, ``never`` / ``supported-unexercised`` on none.

The stage is copied before use and never mutated; ``stage_all`` is not
run. Without a stage the reader-run tests skip, the data tests still run.
"""

from __future__ import annotations

import json
import os
import shutil
from pathlib import Path

import pytest

from parity.driver import run_reader

SDK = Path(__file__).resolve().parents[1]
MATRIX = json.loads((SDK / "parity_matrix.json").read_text())
FEATURES = [feature["key"] for feature in MATRIX["features"]]
VALUES = {"always", "sometimes", "never", "supported-unexercised"}
CONNECTORS_DIR = SDK / "src" / "mash" / "connectors"

# Constituent staged connectors for the combined registry entries, which
# have no staged stores of their own in the manifest.
CONSTITUENTS = {
    "codex": ["codex-rollouts", "codex-store"],
    "copilot": ["copilot-chat", "copilot-cli"],
}


def _specs() -> dict:
    from mash.connectors.registry import load

    return load()


def test_matrix_covers_every_registered_connector() -> None:
    specs = _specs()
    assert sorted(MATRIX["connectors"]) == sorted(specs)
    for name, row in MATRIX["connectors"].items():
        assert sorted(row["features"]) == sorted(FEATURES), name
        for feature, cell in row["features"].items():
            assert cell["value"] in VALUES, (name, feature)
            if cell["value"] == "supported-unexercised":
                assert cell.get("evidence"), (name, feature)


def test_supported_unexercised_claims_have_code_evidence() -> None:
    for name, row in MATRIX["connectors"].items():
        sources = ""
        for module in row["modules"]:
            path = CONNECTORS_DIR / module
            assert path.is_file(), (name, module)
            sources += path.read_text()
        for feature, cell in row["features"].items():
            if cell["value"] == "supported-unexercised":
                assert cell["evidence"] in sources, (name, feature)


def _present(feature: str, chat: dict, rows: list[dict]) -> bool:
    if feature == "origin":
        return chat.get("origin") is not None
    if feature == "started":
        return chat.get("started") is not None
    if feature == "parent_ids":
        subagent = chat.get("subagent") or {}
        return (
            subagent.get("parent_chat_id") is not None
            or bool(chat.get("lineage"))
            or any((row.get("context") or {}).get("kind") == "parent" for row in rows)
        )
    if feature == "worktree":
        return chat.get("repository") is not None
    if feature == "calling_session_id":
        return chat.get("source_session") is not None
    if feature == "mcp_connection":
        return any(
            "mcp" in str(call.get("name", "")).lower()
            for row in rows
            for call in (row.get("tools") or {}).get("tool_calls") or []
        )
    if feature == "session_start_memory":
        return chat.get("session_start_memory") is not None
    if feature == "file_hints":
        return any(row.get("attachments") for row in rows)
    if feature == "chapters":
        return chat.get("chapters") is not None
    if feature == "projects":
        return chat.get("project") is not None
    raise AssertionError(feature)


def _stage() -> Path | None:
    stage = Path(os.environ.get("MASH_PARITY_STAGE", "/tmp/parity-stage"))
    return stage if (stage / "manifest.json").is_file() else None


@pytest.fixture(scope="module")
def copied_stage(tmp_path_factory: pytest.TempPathFactory) -> Path:
    stage = _stage()
    if stage is None:
        pytest.skip("no preserved Tier A stage at /tmp/parity-stage")
    private = tmp_path_factory.mktemp("parity-stage") / "stage"
    shutil.copytree(stage, private)
    return private


def _chats(stage: Path, name: str) -> list[tuple[dict, list[dict]]]:
    specs = _specs()
    entries = json.loads((stage / "manifest.json").read_text())
    python = str(SDK / ".venv" / "bin" / "python")
    argv = [python, "-m", specs[name].module]
    chats: list[tuple[dict, list[dict]]] = []
    if name in CONSTITUENTS:
        roots = [
            stage / entry["root"]
            for entry in entries
            if entry["connector"] in CONSTITUENTS[name]
        ]
        run = run_reader(argv, roots)
        assert run.transport_error is None
        chats.extend(
            (read.chat, read.rows) for read in run.reads if read.chat is not None
        )
        return chats
    for entry in entries:
        if entry["connector"] != name:
            continue
        run = run_reader(argv, [stage / entry["root"]])
        assert run.transport_error is None, (name, entry["name"])
        chats.extend(
            (read.chat, read.rows) for read in run.reads if read.chat is not None
        )
    return chats


@pytest.mark.parametrize("name", sorted(MATRIX["connectors"]))
def test_tier_a_output_matches_matrix(copied_stage: Path, name: str) -> None:
    chats = _chats(copied_stage, name)
    assert chats, f"{name}: no Tier A chats read"
    for feature in FEATURES:
        value = MATRIX["connectors"][name]["features"][feature]["value"]
        present = [_present(feature, chat, rows) for chat, rows in chats]
        if value == "always":
            assert all(present), (name, feature, present)
        elif value == "sometimes":
            assert any(present) and not all(present), (name, feature, present)
        else:  # never, supported-unexercised
            assert not any(present), (name, feature, present)
