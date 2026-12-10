"""Kept reflection facts: served while the history's fingerprint is unchanged."""

import orjson
import pytest
from test_reflection import PERIOD, at, november, writeup

from mash.insights.__main__ import respond
from mash.insights.errors import AnalyticsError
from mash.insights.reflection import service
from mash.insights.reflection.models import MessageRef, Period
from mash.insights.reflection.writeup_models import (
    PromptScore,
    Pushback,
    ReflectionFactsRequest,
    ReflectionRequest,
    ReflectionWriteup,
)
from mash.insights.reports.reflections import (
    MAX_FACTS_BYTES,
    ReflectionStore,
    SavedReflection,
)


def read(built, directory, fingerprint="f1", value: ReflectionWriteup | None = None):
    return service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            writeup=value,
            fingerprint=fingerprint,
        ),
        directory,
    )


def kept(directory, fingerprint="f1", period=PERIOD):
    return service.cached(
        ReflectionFactsRequest(
            operation="reflection_facts", period=period, fingerprint=fingerprint
        ),
        directory,
    )


def facts_files(directory):
    return sorted((directory / "reflections").glob("*.facts.json"))


def test_kept_facts_are_served_for_their_fingerprint_only(tmp_path):
    built = november()
    assert kept(tmp_path) is None
    measured = read(built, tmp_path)
    assert measured.writeup_state == "none"
    assert len(facts_files(tmp_path)) == 1
    hit = kept(tmp_path)
    assert hit is not None and hit.writeup_state == "none"
    assert hit.context == measured.context
    # Another fingerprint is other history: the period is read again.
    assert kept(tmp_path, "f2") is None


def test_kept_facts_are_found_however_the_period_is_written(tmp_path):
    read(november(), tmp_path)
    utc = Period(
        start="2026-11-01T04:00:00.000Z",
        end="2026-12-01T05:00:00.000Z",
        time_zone="America/New_York",
    )
    hit = kept(tmp_path, period=utc)
    assert hit is not None and hit.context.period == utc


def test_facts_from_other_code_are_measured_again(tmp_path, monkeypatch):
    read(november(), tmp_path)
    monkeypatch.setattr(service, "facts_code", lambda: "other code")
    assert kept(tmp_path) is None


def test_a_saved_writeup_is_current_for_the_fingerprint_it_was_saved_with(tmp_path):
    built = november()
    saved = read(built, tmp_path, value=writeup())
    assert saved.writeup_state == "current"
    hit = kept(tmp_path)
    assert hit is not None
    assert (hit.writeup_state, hit.saved_at) == ("current", saved.saved_at)
    assert hit.writeup == saved.writeup


def test_a_stale_writeup_is_served_stale_with_the_shares_measured(tmp_path):
    built = november()
    read(built, tmp_path, value=writeup())
    built.say(built.chats[1], "user", "One more November prompt", at(20, 12))
    assert kept(tmp_path, "f2") is None
    stale = read(built, tmp_path, "f2")
    assert (stale.writeup_state, stale.stale_reason) == ("stale", "history_changed")
    hit = kept(tmp_path, "f2")
    assert hit is not None
    assert (hit.writeup_state, hit.stale_reason) == ("stale", "history_changed")
    assert hit.writeup == stale.writeup


def test_a_writeup_saved_after_the_facts_is_judged_by_a_fresh_read(tmp_path):
    built = november()
    read(built, tmp_path, "f2")
    assert read(built, tmp_path, "f1", writeup()).writeup_state == "current"
    # The facts under f2 never judged this writeup.
    assert kept(tmp_path, "f2") is None


def test_unchanged_dialogue_marks_the_writeup_current_for_a_new_fingerprint(
    tmp_path,
):
    """A rename changes the fingerprint but not the dialogue that decides."""
    built = november()
    read(built, tmp_path, value=writeup())
    built.chats[0] = built.chats[0].model_copy(update={"title": "Renamed"})
    assert kept(tmp_path, "f2") is None
    again = read(built, tmp_path, "f2")
    assert again.writeup_state == "current"
    hit = kept(tmp_path, "f2")
    assert hit is not None and hit.writeup_state == "current"
    assert hit.context.chats[0].title == "Renamed"


def test_a_writeup_saved_before_fingerprints_is_judged_once_then_kept(tmp_path):
    built = november()
    service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            writeup=writeup(),
        ),
        tmp_path,
    )
    store = ReflectionStore(tmp_path)
    old = store.get(None, PERIOD)
    assert old is not None and old.month_fingerprint is None
    assert facts_files(tmp_path) == []
    assert kept(tmp_path) is None
    assert read(built, tmp_path).writeup_state == "current"
    marked = store.get(None, PERIOD)
    assert marked is not None and marked.month_fingerprint == "f1"
    assert marked.saved_at == old.saved_at
    hit = kept(tmp_path)
    assert hit is not None and hit.writeup_state == "current"


def test_a_writeup_file_without_a_fingerprint_still_reads(tmp_path):
    built = november()
    read(built, tmp_path, value=writeup())
    (path,) = [
        path
        for path in (tmp_path / "reflections").glob("*.json")
        if not path.name.endswith(".facts.json")
    ]
    stored = orjson.loads(path.read_bytes())
    del stored["month_fingerprint"]
    path.write_bytes(orjson.dumps(stored))
    assert (
        SavedReflection.model_validate_json(path.read_bytes()).month_fingerprint is None
    )
    assert kept(tmp_path) is None


def test_forgetting_deletes_the_writeup_on_the_fresh_read(tmp_path):
    built = november()
    read(built, tmp_path, value=writeup())
    built.messages = [m for m in built.messages if m.chat_id != "web"]
    built.chats = [c for c in built.chats if c.id != "web"]
    # Forgetting changes the service's fingerprint, so the copy is not served.
    assert kept(tmp_path, "forgotten") is None
    gone = read(built, tmp_path, "forgotten")
    assert (gone.writeup_state, gone.writeup) == ("none", None)
    hit = kept(tmp_path, "forgotten")
    assert hit is not None and hit.writeup_state == "none"
    assert all(item.ref.chat_id != "web" for item in hit.context.chats)
    (copy,) = facts_files(tmp_path)
    assert b'"web"' not in copy.read_bytes()


def test_a_damaged_or_oversized_copy_is_measured_again(tmp_path):
    read(november(), tmp_path)
    (copy,) = facts_files(tmp_path)
    copy.write_bytes(b"{not json")
    assert kept(tmp_path) is None
    copy.write_bytes(b" " * (MAX_FACTS_BYTES + 1))
    assert kept(tmp_path) is None
    read(november(), tmp_path)
    assert kept(tmp_path) is not None


def test_a_copy_for_other_machines_is_not_served(tmp_path):
    built = november()
    service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            nodes=["laptop"],
            fingerprint="f1",
        ),
        tmp_path,
    )
    assert kept(tmp_path) is None
    hit = service.cached(
        ReflectionFactsRequest(
            operation="reflection_facts",
            period=PERIOD,
            nodes=["laptop"],
            fingerprint="f1",
        ),
        tmp_path,
    )
    assert hit is not None


def test_without_storage_nothing_is_kept(tmp_path):
    read(november(), None)
    assert kept(None) is None


def test_facts_copies_do_not_count_as_writeups(tmp_path, monkeypatch):
    from mash.insights.reports import reflections

    monkeypatch.setattr(reflections, "MAX_REFLECTIONS", 1)
    built = november()
    read(built, tmp_path)
    assert len(facts_files(tmp_path)) == 1
    assert read(built, tmp_path, value=writeup()).writeup_state == "current"


def test_process_round_trip_of_the_kept_facts(tmp_path):
    request = {
        "operation": "reflection_facts",
        "period": PERIOD.model_dump(),
        "nodes": None,
        "fingerprint": "f1",
    }
    miss = orjson.loads(respond(orjson.dumps(request), tmp_path))
    assert miss == {"ok": True, "result": None}
    built = november()
    read(built, tmp_path, value=writeup())
    hit = orjson.loads(respond(orjson.dumps(request), tmp_path))
    assert hit["ok"], hit
    assert hit["result"]["kind"] == "reflection_result"
    assert hit["result"]["writeup_state"] == "current"
    empty = orjson.loads(respond(orjson.dumps(request | {"fingerprint": ""})))
    assert empty["error"]["code"] == "invalid_request"


def judged(built, limit=100):
    """The period's candidates, each scored 0.9 as a decision service might."""
    request = {
        "operation": "reflection_prompts",
        "dataset": built.dataset().model_dump(mode="json"),
        "period": PERIOD.model_dump(),
        "limit": limit,
    }
    answer = orjson.loads(respond(orjson.dumps(request)))
    assert answer["ok"], answer
    result = answer["result"]
    assert result["kind"] == "reflection_prompts_result"
    return result, Pushback(
        service="typesafe",
        model="jev-latest",
        scorer="scorer-1",
        threshold=0.5,
        input_tokens=575 * len(result["candidates"]),
        scores=[
            PromptScore(ref=MessageRef(**item["ref"]), score=0.9)
            for item in result["candidates"]
        ],
    )


def test_candidates_are_withheld_over_the_limit():
    built = november()
    result, _ = judged(built)
    assert result["prompts"] == len(result["candidates"]) > 0
    first = result["candidates"][0]
    assert set(first) == {"ref", "agent_said", "person_wrote"}
    over, _ = judged(built, limit=result["prompts"] - 1)
    assert (over["prompts"], over["candidates"]) == (result["prompts"], [])


def scored(built, directory, scores, fingerprint: str | None = "f1"):
    return service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            fingerprint=fingerprint,
            pushback=scores,
        ),
        directory,
    )


def test_scored_friction_stays_with_every_later_read_of_the_period(tmp_path):
    built = november()
    result, scores = judged(built)
    friction = scored(built, tmp_path, scores).context.friction
    assert friction is not None
    assert friction.pushback.prompts == result["prompts"]
    hit = kept(tmp_path)
    assert hit is not None and hit.context.friction == friction
    # Saving the writeup sends no scores, and a publication on any machine
    # moves the fingerprint between scoring and saving (the coverage of
    # `sources` reads partial while it runs): the period's kept scores count.
    saved = read(built, tmp_path, fingerprint="f2", value=writeup())
    assert saved.context.friction == friction
    again = kept(tmp_path, "f2")
    assert again is not None and again.writeup_state == "current"
    assert again.context.friction == friction
    other = read(built, tmp_path, fingerprint="f1")
    assert other.context.friction == friction


def test_scores_kept_without_a_fingerprint_survive_the_save(tmp_path):
    """A scored read whose fingerprint was not confirmed keeps no facts copy.

    The unscored copy measured before it must not be served, and saving the
    writeup counts the kept scores: the production loss of November 2026.
    """
    built = november()
    assert read(built, tmp_path).context.friction_unmeasured == "not_scored"
    _, scores = judged(built)
    friction = scored(built, tmp_path, scores, fingerprint=None).context.friction
    assert friction is not None
    assert kept(tmp_path) is None
    saved = read(built, tmp_path, value=writeup())
    assert (saved.writeup_state, saved.context.friction) == ("current", friction)
    hit = kept(tmp_path)
    assert hit is not None and hit.writeup_state == "current"
    assert hit.context.friction == friction


def test_a_copy_measured_before_the_scores_is_not_served(tmp_path):
    """A read begun before scoring ended may keep its unscored copy last."""
    built = november()
    _, scores = judged(built)
    scored(built, tmp_path, scores)
    store = ReflectionStore(tmp_path)
    copy = store.facts(None, PERIOD)
    assert copy is not None
    unscored = copy.context.model_copy(
        update={"friction": None, "friction_unmeasured": "not_scored"}
    )
    store.save_facts(copy.model_copy(update={"context": unscored, "scores": None}))
    assert kept(tmp_path) is None
    assert read(built, tmp_path).context.friction is not None


def test_new_prompts_are_left_unscored_and_old_scores_kept(tmp_path):
    built = november()
    result, scores = judged(built)
    scored(built, tmp_path, scores)
    built.say(built.chats[1], "user", "No, that is still broken", at(20, 12))
    grown = read(built, tmp_path, "f2").context.friction
    assert grown is not None and grown.prompts_scored == result["prompts"]


def test_forgetting_drops_only_that_chats_scores(tmp_path):
    from mash.insights.reports.reflections import forget

    built = november()
    _, scores = judged(built)
    web = MessageRef(source_id="s-desk", chat_id="web", message_id="web-m1")
    other = PromptScore(ref=web, score=0.2)
    both = scores.model_copy(update={"scores": [*scores.scores, other]})
    scored(built, tmp_path, both)
    assert forget(tmp_path, {"billing"}) >= 1
    left = ReflectionStore(tmp_path).scores(None, PERIOD)
    assert left is not None
    assert left.pushback.scores == [other]


def test_damaged_scores_fail_rather_than_count_no_friction(tmp_path):
    built = november()
    _, scores = judged(built)
    scored(built, tmp_path, scores)
    (path,) = (tmp_path / "reflections").glob("*.scores.json")
    path.write_bytes(b"{not json")
    with pytest.raises(AnalyticsError):
        read(built, tmp_path, fingerprint="f2")


def test_a_publication_elsewhere_keeps_the_facts_and_their_friction(tmp_path):
    """A machine publishing moves the revision and reads partial meanwhile.

    The service's fingerprint leaves both out, so the period's facts are
    still served and a fresh read during the publication keeps the scores.
    """
    built = november()
    _, scores = judged(built)
    friction = scored(built, tmp_path, scores, fingerprint="f1").context.friction
    assert friction is not None
    publishing = built.dataset().model_copy(
        update={
            "source_revision": "revision-2",
            "sources": [
                source.model_copy(update={"revision": 2, "coverage": "partial"})
                for source in built.dataset().sources
            ],
        }
    )
    hit = kept(tmp_path)
    assert hit is not None and hit.context.friction == friction
    during = service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=publishing,
            period=PERIOD,
            fingerprint="f1",
        ),
        tmp_path,
    )
    assert during.context.friction == friction
