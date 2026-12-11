"""Reflection facts, writeup checks and saved-writeup states on made-up history."""

import os
from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo

import orjson
import pytest

from mash.insights.__main__ import respond
from mash.insights.errors import AnalyticsError
from mash.insights.models import Chat, Dataset, Message, Source
from mash.insights.reflection import context, history
from mash.insights.reflection.models import InterruptedChat, Period
from mash.insights.reflection.service import execute
from mash.insights.reflection.writeup_models import (
    PromptScore,
    Pushback,
    ReflectionRequest,
    ReflectionWriteup,
)

ZONE = ZoneInfo("America/New_York")
PERIOD = Period(
    start="2026-11-01T00:00:00-04:00",
    end="2026-12-01T00:00:00-05:00",
    time_zone="America/New_York",
)


def at(day: int, hour: int, minute: int = 0) -> int:
    return int(datetime(2026, 11, day, hour, minute, tzinfo=ZONE).timestamp() * 1000)


def chat(source: str, name: str, **fields) -> Chat:
    values = {"source_id": source, "id": name, "agent": "codex"} | fields
    return Chat.model_validate(values)


class Builder:
    def __init__(self) -> None:
        self.chats: list[Chat] = []
        self.messages: list[Message] = []

    def add(self, item: Chat) -> Chat:
        self.chats.append(item)
        return item

    def say(
        self, item: Chat, role: str, text: str, created_at: int | None, **fields
    ) -> Message:
        ordinal = sum(
            1
            for message in self.messages
            if (message.source_id, message.chat_id) == (item.source_id, item.id)
        )
        message = Message(
            source_id=item.source_id,
            id=f"{item.id}-m{ordinal}",
            chat_id=item.id,
            ordinal=ordinal,
            role=role,
            content=text,
            created_at=created_at,
            **fields,
        )
        self.messages.append(message)
        return message

    def dataset(self, **fields) -> Dataset:
        return Dataset(
            source_revision="revision-1",
            sources=[
                Source(
                    id=name,
                    node=node,
                    revision=1,
                    record_revision="r",
                    schema_version=24,
                    coverage="complete",
                )
                for name, node in (("s-laptop", "laptop"), ("s-desk", "workstation"))
            ],
            chats=self.chats,
            messages=self.messages,
            **fields,
        )


@pytest.fixture
def month() -> Builder:
    return november()


def november() -> Builder:
    """Three chats in November, one subagent, one in October, one late night."""
    built = Builder()
    billing = built.add(
        chat(
            "s-laptop",
            "billing",
            agent="claude-code",
            repository="https://github.com/acme/billing-api.git",
            title="Fix invoice rounding",
        )
    )
    # Tuesday 3 November, 16:00 local, twice; Wednesday 4 November once.
    built.say(billing, "user", "Round invoices half-even please", at(3, 16))
    built.say(billing, "assistant", "Done: rounding now uses half-even.", at(3, 16, 5))
    built.say(billing, "user", "Now add a regression test", at(3, 16, 30))
    built.say(billing, "assistant", "Added the regression test.", at(3, 16, 40))
    built.say(billing, "user", "Ship it", at(4, 10))
    web = built.add(
        chat("s-desk", "web", agent="codex", project="/home/me/src/web-app")
    )
    built.say(web, "user", "Make the header sticky", at(10, 1, 30))
    built.say(web, "assistant", "The header is sticky.", at(10, 1, 35))
    built.say(web, "user", "[Request interrupted by user]", at(10, 1, 36))
    built.say(web, "user", "Undated thought", None)
    helper = built.add(
        chat("s-laptop", "helper", agent="claude-code", is_subagent=True)
    )
    built.say(helper, "user", "Subagent task text", at(3, 17))
    old = built.add(chat("s-laptop", "old", agent="codex"))
    built.say(old, "user", "October work", at(1, 0) - 86_400_000 * 2)
    return built


def test_context_counts_shares_and_local_time(month):
    period_history = history.read(month.dataset(excluded_automated_messages=7), PERIOD)
    facts = context.build(
        period_history,
        [
            InterruptedChat(source_id="s-desk", chat_id="web", count=2),
            InterruptedChat(source_id="s-laptop", chat_id="old", count=5),
        ],
    )
    assert facts.read.chats == 2
    assert facts.read.agents == ["claude-code", "codex"]
    assert facts.read.machines == ["laptop", "workstation"]
    numbers = facts.numbers
    assert numbers.prompts == 4
    assert numbers.days_active == 3
    assert numbers.days_in_period == 30
    assert numbers.busiest_weekday == "tuesday"
    assert numbers.peak_hour == 16
    assert numbers.automated_messages_excluded == 7
    assert [
        (item.name, item.share, item.chats, item.prompts) for item in facts.repositories
    ] == [
        ("billing-api", 0.75, 1, 3),
        ("web-app", 0.25, 1, 1),
    ]
    assert [(item.agent, item.share) for item in facts.agents] == [
        ("claude-code", 0.75),
        ("codex", 0.25),
    ]
    assert [(item.node, item.share) for item in facts.machines] == [
        ("laptop", 0.75),
        ("workstation", 0.25),
    ]
    first = facts.chats[0]
    assert (first.ref.chat_id, first.prompts, first.machine) == ("billing", 3, "laptop")
    assert first.first_prompt == "Round invoices half-even please"
    assert first.cluster is None
    # The October chat's interruptions are outside the period's chats.
    assert facts.interruptions is not None
    assert (facts.interruptions.count, facts.interruptions.chats) == (2, 1)
    assert facts.late_sessions.sessions == 1
    assert facts.late_sessions.top_repository == "web-app"
    coverage = facts.coverage
    assert coverage.subagent_chats_excluded == 1
    assert coverage.undated_messages == 1
    assert coverage.chats_in_period == coverage.chats_listed == 2
    assert facts.repeated_commands == []


def test_context_reads_the_masked_dialogue_projection():
    built = Builder()
    item = built.add(chat("s-laptop", "c"))
    built.say(
        item,
        "user",
        "deploy the billing service with sk-secret-raw-value",
        at(5, 12),
        dialogue_text="deploy the billing service with [masked]",
    )
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    encoded = orjson.dumps(facts.model_dump(mode="json"))
    assert b"sk-secret-raw-value" not in encoded
    assert facts.chats[0].first_prompt == "deploy the billing service with [masked]"
    assert facts.sample[0].text == "deploy the billing service with [masked]"
    assert facts.interruptions is None


def test_context_lists_and_sample_are_capped():
    built = Builder()
    for index in range(context.MAX_CHATS + 5):
        item = built.add(chat("s-laptop", f"c{index:03}"))
        built.say(item, "user", "word " * 200, at(2 + index % 20, 12))
        built.say(item, "assistant", "reply", at(2 + index % 20, 13))
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    assert facts.coverage.chats_in_period == context.MAX_CHATS + 5
    assert len(facts.chats) == facts.coverage.chats_listed == context.MAX_CHATS
    assert len(facts.chats[0].first_prompt) == context.MAX_FIRST_PROMPT_CHARACTERS
    from mash.insights.reflection import sample

    assert 0 < len(facts.sample) <= sample.MAX_SAMPLE_MESSAGES
    assert all(len(item.text) <= sample.MAX_SAMPLE_CHARACTERS for item in facts.sample)
    assert sum(len(item.text) for item in facts.sample) <= (
        sample.MAX_SAMPLE_TOTAL_CHARACTERS
    )
    assert facts.sample[0].truncated and facts.sample[0].role == "user"
    assert facts.sample[1].role == "assistant"


def test_repeated_instructions_need_three_chats():
    built = Builder()
    for index in range(4):
        item = built.add(chat("s-laptop", f"c{index}"))
        built.say(
            item,
            "user",
            f"Task {index}\nAlways run the full test suite before committing.",
            at(6 + index, 9),
        )
        if index < 2:
            built.say(
                item, "user", "Use British spelling in the docs", at(6, 10, index)
            )
    for index in range(15):
        for copy in range(3):
            item = built.add(chat("s-desk", f"r{index}-{copy}"))
            # Typed afresh in each chat, so at a different minute.
            built.say(
                item,
                "user",
                f"Please repeat instruction number {index}",
                at(9, 9, copy),
            )
    repeats = context.build(history.read(built.dataset(), PERIOD), None)
    found = repeats.repeated_instructions
    assert len(found) == 10
    assert found[0].text == "Always run the full test suite before committing."
    assert found[0].chats == 4 and len(found[0].messages) == 4
    assert all("British" not in item.text for item in found)


def writeup(**changes) -> ReflectionWriteup:
    refs = [
        {"source_id": "s-laptop", "chat_id": "billing"},
        {"source_id": "s-desk", "chat_id": "web"},
    ]
    quote = {
        "source_id": "s-laptop",
        "chat_id": "billing",
        "message_id": "billing-m0",
        "quote": "half-even",
    }
    value = {
        "period": PERIOD.model_dump(),
        "source_revision": "revision-1",
        "generated_by": {"via": "mashy", "model": "fixture/model"},
        "generated_at": "2026-12-02T10:00:00Z",
        "headline": "A month of billing fixes",
        "summary": "Mostly invoices, some front end.",
        "topics": [
            {"name": "Invoices", "description": "Rounding.", "chats": refs[:1]},
            {"name": "Front end", "description": "Header.", "chats": refs[1:]},
            {"name": "Everything", "description": "All of it.", "chats": refs},
        ],
        "areas": [
            {"area": "reliability", "chats": refs[:1]},
            {"area": "ui_ux", "chats": refs[1:]},
        ],
        "observations": [
            {
                "title": "Precise asks",
                "detail": "You named the rule.",
                "evidence": [quote],
            }
        ],
        "projects": [],
        "frictions": [
            {
                "title": "Rounding comes up again",
                "detail": "You state the rule in each chat.",
                "evidence": [quote],
                "fix": {
                    "title": "Write the rule down",
                    "detail": "Put rounding in AGENTS.md.",
                    "actions": [
                        {"kind": "memory", "statement": "Invoices round half-even."},
                        {
                            "kind": "agents_md",
                            "path": "billing-api/AGENTS.md",
                            "diff": "+ x",
                        },
                    ],
                },
            }
        ],
        "automations": [],
        "questions": [
            {"text": "Why half-even?", "prompt": "Explain the rounding."},
            {"text": "What next?", "prompt": "Plan the next step."},
        ],
        "time_pattern": None,
    } | changes
    return ReflectionWriteup.model_validate_json(orjson.dumps(value))


@pytest.mark.parametrize(
    ("changes", "field"),
    [
        ({"headline": "x" * 91}, "headline"),
        ({"topics": []}, "topics"),
        (
            {
                "topics": [
                    {
                        "name": "Old",
                        "description": "d",
                        "chats": [{"source_id": "s-laptop", "chat_id": "old"}],
                    }
                ]
                * 3
            },
            "topics[0].chats[0]",
        ),
        ({"period": {**PERIOD.model_dump(), "time_zone": "UTC"}}, "period"),
        ({"generated_at": "yesterday"}, "generated_at"),
    ],
)
def test_writeup_rejections_name_the_field(month, tmp_path, changes, field):
    with pytest.raises(AnalyticsError) as error:
        save(month.dataset(), tmp_path, writeup(**changes))
    assert error.value.code == "invalid_writeup"
    assert str(error.value).startswith(f"{field}:")


@pytest.mark.parametrize(
    ("quote", "problem"),
    [
        ({"message_id": "nope"}, "not a message of this period"),
        ({"quote": "half-odd"}, "quote is not in that message"),
        ({"chat_id": "helper", "message_id": "helper-m0"}, "not a message"),
    ],
)
def test_evidence_must_quote_a_period_message(month, tmp_path, quote, problem):
    base = writeup().model_dump(mode="json")
    evidence = base["observations"][0]["evidence"][0] | quote
    base["observations"][0]["evidence"] = [evidence]
    with pytest.raises(AnalyticsError) as error:
        save(
            month.dataset(),
            tmp_path,
            ReflectionWriteup.model_validate_json(orjson.dumps(base)),
        )
    assert str(error.value).startswith("observations[0].evidence[0]:")
    assert problem in str(error.value)


def test_a_rejection_names_every_failing_field_one_per_line(month, tmp_path):
    base = writeup().model_dump(mode="json")
    base["headline"] = "x" * 91
    base["observations"][0]["evidence"][0]["quote"] = "half-odd"
    base["frictions"][0]["evidence"][0]["message_id"] = "nope"
    with pytest.raises(AnalyticsError) as error:
        save(
            month.dataset(),
            tmp_path,
            ReflectionWriteup.model_validate_json(orjson.dumps(base)),
        )
    lines = str(error.value).splitlines()
    assert [line.split(":")[0] for line in lines] == [
        "headline",
        "observations[0].evidence[0]",
        "frictions[0].evidence[0]",
    ]


def test_only_mashs_own_writeups_are_kept_or_shown(month, tmp_path):
    by_agent = writeup(generated_by={"via": "agent", "agent": "claude-code"})
    with pytest.raises(AnalyticsError, match=r"^generated_by:"):
        save(month.dataset(), tmp_path, by_agent)
    save(month.dataset(), tmp_path, writeup())
    (stored,) = (tmp_path / "reflections").glob("*.json")
    saved = orjson.loads(stored.read_bytes())
    saved["writeup"]["generated_by"] = {"via": "agent", "agent": "codex"}
    stored.write_bytes(orjson.dumps(saved))
    shown = save(month.dataset(), tmp_path)
    assert (shown.writeup_state, shown.writeup) == ("none", None)


def test_topics_must_hold_nearly_every_listed_chat(month, tmp_path):
    for number in range(18):
        extra = month.add(chat("s-desk", f"extra-{number}", agent="codex"))
        month.say(extra, "user", f"Made-up request {number}", at(12, 9, number))
    # Twenty chats: the topics may leave out two of them, not eighteen.
    with pytest.raises(AnalyticsError) as error:
        save(month.dataset(), tmp_path, writeup())
    assert str(error.value).splitlines() == [
        "topics: leave out 18 of the period's 20 chats;"
        " put nearly every chat in a topic.",
        "areas: leave 18 of the period's 20 chats untagged;"
        " tag nearly every chat with an area.",
    ]
    refs = [{"source_id": "s-desk", "chat_id": f"extra-{n}"} for n in range(16)]
    base = writeup().model_dump(mode="json")
    base["topics"][2]["chats"] += refs
    base["areas"][0]["chats"] += refs
    kept = save(
        month.dataset(),
        tmp_path,
        ReflectionWriteup.model_validate_json(orjson.dumps(base)),
    )
    assert kept.writeup_state == "current"


def test_agents_md_actions_stay_relative(month, tmp_path):
    base = writeup().model_dump(mode="json")
    base["frictions"][0]["fix"]["actions"] = [
        {"kind": "agents_md", "path": "../AGENTS.md", "diff": "+ x"}
    ]
    with pytest.raises(
        AnalyticsError, match=r"^frictions\[0\]\.fix\.actions\[0\]\.path:"
    ):
        save(
            month.dataset(),
            tmp_path,
            ReflectionWriteup.model_validate_json(orjson.dumps(base)),
        )


def save(dataset: Dataset, directory, value: ReflectionWriteup | None = None):
    return execute(
        ReflectionRequest(
            operation="reflection", dataset=dataset, period=PERIOD, writeup=value
        ),
        directory,
    )


def test_saved_writeup_is_current_until_its_history_changes(month, tmp_path):
    assert save(month.dataset(), tmp_path).writeup_state == "none"
    saved = save(month.dataset(), tmp_path, writeup())
    assert saved.writeup_state == "current"
    assert saved.writeup is not None
    assert [topic.share for topic in saved.writeup.topics] == [0.5, 0.5, 1.0]
    again = save(month.dataset(), tmp_path)
    assert again.writeup_state == "current" and again.writeup == saved.writeup
    # New history in another period leaves this one's writeup current.
    later = month.add(chat("s-laptop", "december"))
    month.say(later, "user", "December work", at(30, 12) + 86_400_000 * 2)
    assert save(month.dataset(), tmp_path).writeup_state == "current"
    month.say(month.chats[1], "user", "One more November prompt", at(20, 12))
    stale = save(month.dataset(), tmp_path)
    assert (stale.writeup_state, stale.stale_reason) == ("stale", "history_changed")
    assert (
        stale.writeup is not None and stale.writeup.headline == saved.writeup.headline
    )
    assert len(list((tmp_path / "reflections").glob("*.json"))) == 1


def test_a_saved_writeup_is_found_however_its_period_is_written(month, tmp_path):
    save(month.dataset(), tmp_path, writeup())
    utc = Period(
        start="2026-11-01T04:00:00.000Z",
        end="2026-12-01T05:00:00.000Z",
        time_zone="America/New_York",
    )
    assert utc.same_as(PERIOD) and utc != PERIOD
    found = execute(
        ReflectionRequest(operation="reflection", dataset=month.dataset(), period=utc),
        tmp_path,
    )
    assert found.writeup_state == "current"
    other_zone = utc.model_copy(update={"time_zone": "Europe/Berlin"})
    assert not other_zone.same_as(PERIOD)


def test_a_forgotten_cited_chat_deletes_the_saved_writeup(month, tmp_path):
    save(month.dataset(), tmp_path, writeup())
    month.messages = [m for m in month.messages if m.chat_id != "web"]
    month.chats = [c for c in month.chats if c.id != "web"]
    gone = save(month.dataset(), tmp_path)
    assert (gone.writeup_state, gone.writeup, gone.stale_reason) == ("none", None, None)
    assert list((tmp_path / "reflections").glob("*.json")) == []


def test_a_forgotten_uncited_chat_deletes_the_saved_writeup(month, tmp_path):
    extra = month.add(chat("s-desk", "aside", agent="codex"))
    month.say(extra, "user", "An aside nobody cites", at(12, 9))
    save(month.dataset(), tmp_path, writeup())
    (stored,) = (tmp_path / "reflections").glob("*.json")
    assert b'"aside"' in stored.read_bytes()
    month.messages = [m for m in month.messages if m.chat_id != "aside"]
    month.chats = [c for c in month.chats if c.id != "aside"]
    assert save(month.dataset(), tmp_path).writeup_state == "none"
    assert list((tmp_path / "reflections").glob("*.json")) == []


def test_a_forgotten_quoted_message_deletes_the_saved_writeup(month, tmp_path):
    save(month.dataset(), tmp_path, writeup())
    month.messages = [m for m in month.messages if m.id != "billing-m0"]
    assert save(month.dataset(), tmp_path).writeup_state == "none"
    assert list((tmp_path / "reflections").glob("*.json")) == []


def test_process_round_trip(month, tmp_path):
    request = {
        "operation": "reflection",
        "dataset": month.dataset().model_dump(mode="json"),
        "period": PERIOD.model_dump(),
        "nodes": None,
        "interruptions": [],
        "writeup": writeup().model_dump(mode="json"),
    }
    without_storage = orjson.loads(respond(orjson.dumps(request)))
    assert without_storage["error"]["code"] == "reports_unavailable"
    saved = orjson.loads(respond(orjson.dumps(request), tmp_path))
    assert saved["ok"], saved
    assert saved["result"]["kind"] == "reflection_result"
    assert saved["result"]["writeup_state"] == "current"
    read = orjson.loads(respond(orjson.dumps(request | {"writeup": None}), tmp_path))
    assert read["result"]["writeup"] == saved["result"]["writeup"]
    assert read["result"]["context"]["kind"] == "reflection_context"
    assert read["result"]["context"]["interruptions"] == {"count": 0, "chats": 0}


@pytest.mark.parametrize(
    "period",
    [
        {"start": "2026-11-01T00:00:00", "end": "2026-12-01T00:00:00Z"},
        {"start": "2026-12-01T00:00:00Z", "end": "2026-11-01T00:00:00Z"},
        {"start": "2025-01-01T00:00:00Z", "end": "2026-12-01T00:00:00Z"},
        {
            "start": "2026-11-01T00:00:00Z",
            "end": "2026-12-01T00:00:00Z",
            "time_zone": "Mars/Base",
        },
    ],
)
def test_periods_are_bounded_and_zoned(period):
    with pytest.raises(ValueError):
        Period.model_validate({"time_zone": "UTC"} | period)


FIXTURE = (
    Path(__file__).resolve().parents[2] / "app/core/insights/reflection_fixture.json"
)


def test_the_rust_fixture_is_this_runtimes_answer(tmp_path):
    """Mash's Rust types read this answer; rewrite it with MASH_WRITE_FIXTURE=1."""
    built = november()
    save(built.dataset(), tmp_path, writeup())
    answer = execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            interruptions=[InterruptedChat(source_id="s-desk", chat_id="web", count=1)],
            pushback=Pushback(
                service="typesafe",
                model="jev-latest",
                scorer="scorer-1",
                threshold=0.5,
                input_tokens=1150,
                scores=[
                    PromptScore(ref=candidate.ref, score=0.25 + 0.5 * position)
                    for position, candidate in enumerate(
                        context.scorable(history.read(built.dataset(), PERIOD))[:2]
                    )
                ],
            ),
        ),
        tmp_path,
    ).model_copy(update={"saved_at": "2026-12-02T10:00:00+00:00"})
    encoded = orjson.dumps(
        {"ok": True, "result": answer.model_dump(mode="json")},
        option=orjson.OPT_INDENT_2,
    )
    if os.environ.get("MASH_WRITE_FIXTURE") == "1":
        FIXTURE.write_bytes(encoded + b"\n")
    assert FIXTURE.read_bytes() == encoded + b"\n"
