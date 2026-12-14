import orjson
import pytest
from test_reflection import PERIOD, at, november, writeup
from test_reflection_report_scope import read
from test_report_section_store import save

from mash.insights.errors import AnalyticsError
from mash.insights.reflection import service
from mash.insights.reflection.memory import MemoryRow, MemoryRows
from mash.insights.reflection.writeup_models import ReflectionRequest
from mash.insights.reports import section_store
from mash.insights.reports.document_models import Definition
from mash.insights.reports.document_read import ReadDocument, execute
from mash.insights.reports.document_scope import Scope
from mash.insights.reports.reflections import ReflectionStore
from mash.insights.reports.section_drafts import split
from mash.insights.reports.section_store import SectionStore


def document(directory, dataset=None, memory=None, scope=None):
    return execute(
        ReadDocument(
            operation="document_read",
            definition=Definition(
                name="Your month", time_zone=PERIOD.time_zone, scope=scope or Scope()
            ),
            period=PERIOD,
            dataset=dataset or november().dataset(),
            memory=memory,
        ),
        directory,
    )


def test_monthly_writeup_moves_once_with_original_evidence_and_provenance(tmp_path):
    read(tmp_path, None)
    old = ReflectionStore(tmp_path)
    saved = old.get(None, PERIOD)
    assert saved is not None
    result = document(tmp_path)
    written = [item.result for item in result.sections if item.result is not None]
    assert len(written) == 9
    assert [item.saved.content for item in written] == split(saved.writeup)
    for item in written:
        assert item.state == "current"
        assert item.saved.history_fingerprint == saved.history_fingerprint
        assert item.saved.memory_fingerprint == saved.memory_fingerprint
        assert item.saved.chats == saved.chats
        assert item.saved.records == saved.records
        assert item.saved.provenance.generated_by == saved.writeup.generated_by
        assert item.saved.provenance.generated_at == saved.writeup.generated_at
        assert item.saved.provenance.source_revision == saved.source_revision
    assert old.get(None, PERIOD) is None
    assert old.facts(None, PERIOD) is None
    assert document(tmp_path) == result


def test_moved_text_stays_stale_after_history_growth(tmp_path):
    read(tmp_path, None)
    built = november()
    built.say(built.chats[0], "user", "More work", at(12, 12))
    result = document(tmp_path, built.dataset())
    written = [item.result for item in result.sections if item.result is not None]
    assert len(written) == 9
    assert all(item.state == "stale" for item in written)


def test_lost_evidence_deletes_whole_month_without_adopting_any_text(tmp_path):
    read(tmp_path, None)
    dataset = november().dataset()
    quote = writeup().observations[0].evidence[0]
    dataset.messages = [
        message
        for message in dataset.messages
        if (message.source_id, message.chat_id, message.id)
        != (quote.source_id, quote.chat_id, quote.message_id)
    ]
    assert all(item.result is None for item in document(tmp_path, dataset).sections)
    assert ReflectionStore(tmp_path).get(None, PERIOD) is None
    assert not list((tmp_path / "sections").glob("*.json"))


def test_other_report_scope_does_not_consume_monthly_text(tmp_path):
    read(tmp_path, None)
    result = document(tmp_path, scope=Scope(exporters=["hermes-engineer"]))
    assert all(item.result is None for item in result.sections)
    assert ReflectionStore(tmp_path).get(None, PERIOD) is not None


def test_lost_memory_prevents_adoption_and_forget_removes_moved_sections(tmp_path):
    from mash.insights.reports.section_store import forget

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
    request = ReflectionRequest(
        operation="reflection",
        dataset=november().dataset(),
        period=PERIOD,
        memory=memory,
        writeup=writeup(),
    )
    service.execute(request, tmp_path)
    result = document(tmp_path, memory=MemoryRows(records=[], links=[]))
    assert all(item.result is None for item in result.sections)
    assert ReflectionStore(tmp_path).get(None, PERIOD) is None
    service.execute(request, tmp_path)
    result = document(tmp_path, memory=memory)
    assert sum(item.result is not None for item in result.sections) == 9
    assert forget(tmp_path, set(), {"decision"}) == 9
    assert not list((tmp_path / "sections").glob("*.json"))


def test_interrupted_move_keeps_original_and_resumes_without_replacing_sections(
    tmp_path, monkeypatch
):
    read(tmp_path, None)
    newer = save(SectionStore(tmp_path))
    write = section_store.write_atomically
    calls = 0

    def interrupted(*args):
        nonlocal calls
        calls += 1
        if calls == 3:
            raise OSError("disk write interrupted")
        return write(*args)

    with monkeypatch.context() as patch:
        patch.setattr(section_store, "write_atomically", interrupted)
        with pytest.raises(OSError, match="interrupted"):
            document(tmp_path)
    assert ReflectionStore(tmp_path).get(None, PERIOD) is not None
    assert len(list((tmp_path / "sections").glob("*.json"))) == 3
    result = document(tmp_path)
    written = [item.result for item in result.sections if item.result is not None]
    assert len(written) == 9
    assert written[0].saved == newer
    assert ReflectionStore(tmp_path).get(None, PERIOD) is None


def test_invalid_existing_section_keeps_original_monthly_writeup(tmp_path):
    read(tmp_path, None)
    save(SectionStore(tmp_path))
    path = next((tmp_path / "sections").glob("*.json"))
    raw = orjson.loads(path.read_bytes())
    raw["scope_key"] = "wrong-scope"
    path.write_bytes(orjson.dumps(raw))
    with pytest.raises(AnalyticsError, match="identity"):
        document(tmp_path)
    assert ReflectionStore(tmp_path).get(None, PERIOD) is not None
