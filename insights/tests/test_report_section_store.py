import orjson
import pytest
from test_reflection import PERIOD, at, november, writeup

from mash.insights.__main__ import respond
from mash.insights.errors import AnalyticsError
from mash.insights.reflection import context, history
from mash.insights.reflection.memory import MemoryRow, MemoryRows
from mash.insights.reports.document_models import Definition
from mash.insights.reports.document_scope import Scope
from mash.insights.reports.section_drafts import Observations, Provenance, Summary
from mash.insights.reports.section_store import SectionStore


def definition(**changes):
    return Definition(name="Report", time_zone=PERIOD.time_zone, **changes)


def save(store, report=None, draft=None, memory=None):
    source = history.read(november().dataset(), PERIOD)
    provenance = Provenance.model_validate(
        writeup().model_dump(include=set(Provenance.model_fields))
    )
    return store.save(
        report or definition(),
        draft or Summary(kind="summary", headline="Your work", summary="You focused."),
        provenance,
        source,
        context.build(source, [], memory=memory),
        memory,
    )


def test_layout_changes_reuse_written_content_but_scope_changes_do_not(tmp_path):
    store = SectionStore(tmp_path)
    saved = save(store)
    report = definition().model_copy(
        update={
            "name": "Renamed",
            "sections": list(reversed(definition().sections)),
        }
    )
    source = history.read(november().dataset(), PERIOD)
    result = store.get(report, "summary", source)
    assert result is not None and result.state == "current"
    assert result.saved == saved
    assert (
        store.get(definition(scope=Scope(projects=["different"])), "summary", source)
        is None
    )
    assert len(list(store.directory.glob("*.json"))) == 1


def test_failed_section_does_not_replace_another_section(tmp_path):
    store = SectionStore(tmp_path)
    saved = save(store)
    invalid = writeup().observations[0].model_copy(deep=True)
    invalid.evidence[0].chat_id = "outside"
    with pytest.raises(AnalyticsError, match="evidence"):
        save(store, draft=Observations(kind="observations", observations=[invalid]))
    source = history.read(november().dataset(), PERIOD)
    result = store.get(definition(), "summary", source)
    assert result is not None
    assert result.saved == saved
    assert store.get(definition(), "observations", source) is None


def test_history_growth_is_stale_but_lost_history_is_deleted(tmp_path):
    store = SectionStore(tmp_path)
    save(store)
    built = november()
    built.say(built.chats[0], "user", "More work", at(12, 12))
    grown = history.read(built.dataset(), PERIOD)
    result = store.get(definition(), "summary", grown)
    assert result is not None
    assert result.state == "stale"
    removed = november().dataset()
    removed.chats = [chat for chat in removed.chats if chat.id != "web"]
    removed.messages = [
        message for message in removed.messages if message.chat_id != "web"
    ]
    assert store.get(definition(), "summary", history.read(removed, PERIOD)) is None
    assert not list(store.directory.glob("*.json"))


def test_lost_citation_removes_section_even_when_chat_remains(tmp_path):
    store = SectionStore(tmp_path)
    draft = Observations(kind="observations", observations=writeup().observations)
    save(store, draft=draft)
    quote = draft.observations[0].evidence[0]
    dataset = november().dataset()
    dataset.messages = [
        message
        for message in dataset.messages
        if (message.source_id, message.chat_id, message.id)
        != (quote.source_id, quote.chat_id, quote.message_id)
    ]
    assert (
        store.get(definition(), "observations", history.read(dataset, PERIOD)) is None
    )


def test_forget_protocol_removes_every_scope_and_unreadable_copy(tmp_path):
    store = SectionStore(tmp_path)
    save(store)
    save(store, report=definition(scope=Scope(exporters=["hermes-engineer"])))
    (store.directory / "corrupt.json").write_bytes(b"not json")
    request = {"operation": "reflection_forget", "chat_ids": ["web"]}
    response = orjson.loads(respond(orjson.dumps(request), tmp_path))
    assert response["ok"]
    assert response["result"]["removed"] == 3
    assert not list(store.directory.glob("*.json"))


def test_lost_memory_invalidates_written_sections(tmp_path):
    memory = MemoryRows(
        records=[
            MemoryRow(
                source_id="s-laptop",
                node="laptop",
                id="decision",
                revision=1,
                kind="decision",
                body="Keep retries explicit",
                first_saved_at=at(2, 12),
            )
        ],
        links=[],
    )
    store = SectionStore(tmp_path)
    save(store, memory=memory)
    source = history.read(november().dataset(), PERIOD)
    assert (
        store.get(definition(), "summary", source, MemoryRows(records=[], links=[]))
        is None
    )


def test_metadata_revision_changes_mark_sections_stale(tmp_path):
    store = SectionStore(tmp_path)
    save(store)
    dataset = november().dataset().model_copy(update={"source_revision": "revision-2"})
    result = store.get(definition(), "summary", history.read(dataset, PERIOD))
    assert result is not None and result.state == "stale"
