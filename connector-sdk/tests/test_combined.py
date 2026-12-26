"""The combined provider servers: union discovery and routed parsing.

The packaged manifest names one executable per provider, so the Codex
and Copilot Python readers each serve two source kinds from one
process. These tests pin the routing layer only - each half's reading
behaviour is covered by its own parity suite.
"""

from pathlib import Path
from types import SimpleNamespace

from mash.connector.foundation import SourceProblem
from mash.connectors import (
    codex,
    codex_combined,
    codex_store,
    copilot_chat,
    copilot_cli,
    copilot_combined,
)


def _located(name: str):
    return SimpleNamespace(path=Path(name), source=object())


def _problem():
    return SourceProblem(stage="enumerate", reason="cannot read")


def test_codex_discovery_unions_both_halves(monkeypatch):
    rollout = _located("rollout.jsonl")
    store = _located("thread_history_1.sqlite")
    monkeypatch.setattr(codex, "_enumerate", lambda roots: iter([rollout]))
    monkeypatch.setattr(codex_store, "_enumerate", lambda roots: iter([store]))
    sources, complete = codex_combined.discover((Path("/roots"),))
    assert sources == [rollout.source, store.source]
    assert complete is True


def test_codex_discovery_is_incomplete_when_either_half_is(monkeypatch):
    monkeypatch.setattr(codex, "_enumerate", lambda roots: iter([_located("a.jsonl")]))
    monkeypatch.setattr(codex_store, "_enumerate", lambda roots: iter([_problem()]))
    sources, complete = codex_combined.discover((Path("/roots"),))
    assert len(sources) == 1
    assert complete is False


def test_codex_parse_routes_on_the_located_path(monkeypatch):
    seen = []
    monkeypatch.setattr(
        codex, "_parse", lambda located: seen.append("rollouts") or (None, None)
    )
    monkeypatch.setattr(
        codex_store, "_parse", lambda located: seen.append("store") or (None, None)
    )
    codex_combined._parse(_located("thread_history_1.sqlite"))
    codex_combined._parse(_located("rollout.jsonl"))
    assert seen == ["store", "rollouts"]


def test_copilot_discovery_unions_both_halves(monkeypatch):
    cli = _located("events.jsonl")
    chat = _located("state.vscdb")
    monkeypatch.setattr(copilot_cli, "_enumerate", lambda roots: iter([cli]))
    monkeypatch.setattr(copilot_chat, "_enumerate", lambda roots: iter([chat]))
    sources, complete = copilot_combined.discover((Path("/roots"),))
    assert sources == [cli.source, chat.source]
    assert complete is True


def test_copilot_parse_routes_on_the_located_path(monkeypatch):
    seen = []
    monkeypatch.setattr(
        copilot_cli, "_parse", lambda located: seen.append("cli") or (None, None)
    )
    monkeypatch.setattr(
        copilot_chat, "_parse", lambda located: seen.append("chat") or (None, None)
    )
    copilot_combined._parse(_located("state.vscdb"))
    copilot_combined._parse(_located("events.jsonl"))
    assert seen == ["chat", "cli"]
