"""What a period settled: memory facts, staleness and forgetting on made-up records."""

import orjson
from test_reflection import PERIOD, at, november, writeup

from mash.insights.__main__ import respond
from mash.insights.reflection import context, history
from mash.insights.reflection.memory import MemoryRows
from mash.insights.reflection.service import cached, execute
from mash.insights.reflection.writeup_models import (
    ReflectionFactsRequest,
    ReflectionRequest,
)

OCTOBER = at(1, 0) - 86_400_000 * 5


def row(name: str, saved: int, **fields) -> dict:
    return {
        "source_id": "s-laptop",
        "node": "laptop",
        "id": name,
        "revision": 1,
        "kind": "decision",
        "body": f"Statement of {name}.",
        "state": "accepted",
        "review": "established",
        "project": "https://github.com/acme/billing-api.git",
        "agent": "claude-code",
        "first_saved_at": saved,
        "evidence": {
            "chat_id": "billing",
            "message_id": "billing-m0",
            "quote": "Round invoices half-even",
        },
    } | fields


def rows(
    *records: dict,
    links: list[dict] | None = None,
    reads: list[dict] | None = None,
) -> MemoryRows:
    return MemoryRows.model_validate(
        {"records": list(records), "links": links or []}
        | ({} if reads is None else {"reads": reads}),
        strict=False,
    )


def asked(name: str, times: int, *agents: str, **fields) -> dict:
    return {
        "record": row(name, OCTOBER, **fields),
        "asked": times,
        "agents": list(agents),
    }


def settled() -> MemoryRows:
    """Two saved in billing-api, one for no project, one replaced, one withdrawn."""
    return rows(
        row("old-deploy", OCTOBER, state="superseded", body="Deploy from release."),
        row("new-deploy", at(18, 9), body="Deploy from main."),
        row("rounding", at(3, 17)),
        row("tabs", at(5, 9), kind="preference", project=None, evidence=None),
        row("weekly", OCTOBER, state="withdrawn", ended_at=at(25, 9)),
        row("december", at(30, 23) + 86_400_000 * 3),
        links=[
            {
                "source_id": "s-laptop",
                "record_id": "new-deploy",
                "target_id": "old-deploy",
                "linked_at": at(18, 9),
            }
        ],
    )


def facts_of(memory: MemoryRows | None):
    period_history = history.read(november().dataset(), PERIOD)
    return context.build(period_history, None, None, memory).memory


def test_settled_counts_records_first_saved_in_the_period_by_project():
    facts = facts_of(settled())
    assert facts is not None
    assert (facts.saved, facts.standing) == (3, 3)
    assert [(item.name, item.records) for item in facts.settled] == [
        ("billing-api", 2),
        (None, 1),
    ]
    example = facts.settled[0].example
    # The earliest standing record that cites a message.
    assert example.record_id == "rounding"
    assert example.saved_at == "2026-11-03T17:00:00-05:00"
    assert example.evidence is not None
    assert example.evidence.model_dump() == {
        "source_id": "s-laptop",
        "chat_id": "billing",
        "message_id": "billing-m0",
        "quote": "Round invoices half-even",
    }
    assert facts.settled[1].example.evidence is None


def test_changed_mind_shows_both_records_and_ended_the_withdrawn():
    facts = facts_of(settled())
    assert facts is not None
    assert facts.changes == 1
    (change,) = facts.changed_mind
    assert (change.was.statement, change.now.statement) == (
        "Deploy from release.",
        "Deploy from main.",
    )
    assert change.changed_at == "2026-11-18T09:00:00-05:00"
    assert facts.endings == 1
    assert facts.ended[0].record.record_id == "weekly"


def test_memory_is_unknown_without_rows_and_left_out_of_the_answer():
    assert facts_of(None) is None
    request = ReflectionRequest(
        operation="reflection", dataset=november().dataset(), period=PERIOD
    )
    assert "memory" not in execute(request, None).model_dump(mode="json")["context"]
    empty = facts_of(rows())
    assert empty is not None and empty.saved == 0 and empty.settled == []


def test_leaned_on_shows_the_three_records_agents_asked_for_most():
    memory = rows(
        row("rounding", at(3, 17)),
        reads=[
            asked("pnpm", 5, "codex", "claude-code", "codex"),
            asked("plan", 14, "claude-code"),
            asked("tokens", 9, "codex-mcp-client", evidence=None),
            asked("deploys", 3, "claude-code"),
            asked("alpha", 5),
        ],
    )
    facts = facts_of(memory)
    assert facts is not None and facts.leaned_on is not None
    assert [
        (item.record.record_id, item.asked, item.agents) for item in facts.leaned_on
    ] == [
        ("plan", 14, ["claude-code"]),
        ("tokens", 9, ["codex-mcp-client"]),
        # A tie keeps the same order every time: by the record's ID.
        ("alpha", 5, []),
    ]
    # Each cites its record, saved before the period, and its message.
    plan = facts.leaned_on[0].record
    assert plan.statement == "Statement of plan."
    assert plan.evidence is not None and plan.evidence.chat_id == "billing"
    assert facts.leaned_on[1].record.evidence is None


def test_leaned_on_is_unknown_without_reads_and_empty_when_nothing_was_asked():
    unknown = facts_of(rows(row("rounding", at(3, 17))))
    assert unknown is not None and unknown.leaned_on is None
    quiet = facts_of(rows(reads=[]))
    assert quiet is not None and quiet.leaned_on == []


def test_reads_do_not_change_the_memory_fingerprint_or_the_records_kept():
    plain = rows(row("rounding", at(3, 17)))
    read = rows(row("rounding", at(3, 17)), reads=[asked("plan", 14, "codex")])
    assert plain.fingerprint() == read.fingerprint()
    assert read.names() == {("s-laptop", "rounding")}


def test_a_long_statement_is_cut_and_marked():
    facts = facts_of(rows(row("long", at(3, 17), body="x" * 400)))
    assert facts is not None
    example = facts.settled[0].example
    assert len(example.statement) == 280 and example.truncated


def read(directory, memory: MemoryRows | None, fingerprint="f1", **fields):
    request = ReflectionRequest(
        operation="reflection",
        dataset=november().dataset(),
        period=PERIOD,
        fingerprint=fingerprint,
        memory=memory,
        **fields,
    )
    return execute(request, directory)


def test_a_month_goes_stale_when_its_memory_changes(tmp_path):
    assert read(tmp_path, settled(), writeup=writeup()).writeup_state == "current"
    assert read(tmp_path, settled()).writeup_state == "current"
    # A record of the period revised.
    revised = settled()
    revised.records[2].revision = 2
    stale = read(tmp_path, revised, "f2")
    assert (stale.writeup_state, stale.stale_reason) == ("stale", "history_changed")
    # A service that sends no rows leaves the writeup as it was.
    assert read(tmp_path, None, "f3").writeup_state == "current"
    # Written again, it is current with the memory read then.
    assert read(tmp_path, revised, "f2", writeup=writeup()).writeup_state == "current"
    assert read(tmp_path, revised, "f2").writeup_state == "current"


def test_a_writeup_from_before_memory_takes_the_memory_it_is_first_read_with(
    tmp_path,
):
    assert read(tmp_path, None, writeup=writeup()).writeup_state == "current"
    assert read(tmp_path, settled(), "f2").writeup_state == "current"
    kept = cached(
        ReflectionFactsRequest(
            operation="reflection_facts", period=PERIOD, fingerprint="f2"
        ),
        tmp_path,
    )
    assert kept is not None and kept.writeup_state == "current"
    assert kept.context.memory is not None and kept.context.memory.saved == 3
    without = settled()
    del without.records[2]
    # Its records are now known: one gone from the period was forgotten.
    assert read(tmp_path, without, "f3").writeup_state == "none"


def forget(directory, **named) -> int:
    request = {"operation": "reflection_forget"} | named
    answer = orjson.loads(respond(orjson.dumps(request), directory))
    assert answer["ok"], answer
    return answer["result"]["removed"]


def test_forgetting_a_record_removes_the_months_written_with_it(tmp_path):
    assert read(tmp_path, settled(), writeup=writeup()).writeup_state == "current"
    folder = tmp_path / "reflections"
    (facts,) = folder.glob("*.facts.json")
    (month,) = set(folder.glob("*.json")) - {facts}
    assert b"Deploy from main." in facts.read_bytes()
    # Another record: only the facts copies, a cache, go.
    assert forget(tmp_path, record_ids=["elsewhere"]) == 1
    assert month.exists() and not facts.exists()
    assert forget(tmp_path, record_ids=["old-deploy"]) == 1
    assert not month.exists()
    assert forget(tmp_path, record_ids=["old-deploy"]) == 0


def test_a_forget_request_names_a_chat_or_a_record():
    answer = orjson.loads(respond(orjson.dumps({"operation": "reflection_forget"})))
    assert not answer["ok"] and answer["error"]["code"] == "invalid_request"
    assert forget(None, record_ids=["r"], chat_ids=["c"]) == 0


def test_a_review_reads_as_the_records_state_and_changes_the_fingerprint():
    """The service sends each row as reviewed: kept is established, and one
    withdrawn by review is withdrawn from the review's time."""
    saved = at(3, 9)
    written = rows(
        row("retries", saved, review="candidate"), row("briefly", saved, state="active")
    )
    reviewed = rows(
        row("retries", saved, review="established"),
        row("briefly", saved, state="withdrawn", ended_at=at(20, 9)),
    )
    assert reviewed.fingerprint() != written.fingerprint()
    before, after = facts_of(written), facts_of(reviewed)
    assert before is not None and after is not None
    assert (before.saved, before.standing, before.endings) == (2, 2, 0)
    assert (after.saved, after.standing, after.endings) == (2, 1, 1)
    assert after.ended[0].record.record_id == "briefly"
