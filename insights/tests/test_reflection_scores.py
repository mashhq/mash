"""Kept friction scores are reused: writing a period again judges only what is new."""

import orjson
from test_reflection import PERIOD, at, november

from mash.insights.__main__ import respond
from mash.insights.reflection import service
from mash.insights.reflection.models import MessageRef
from mash.insights.reflection.writeup_models import (
    PromptScore,
    Pushback,
    ReflectionRequest,
)
from mash.insights.reports.reflections import ReflectionStore, forget

TOKENS = 575


def asked(built, directory, scorer="scorer-1", limit=100):
    """What the dashboard is told to send the decision service."""
    request = {
        "operation": "reflection_prompts",
        "dataset": built.dataset().model_dump(mode="json"),
        "period": PERIOD.model_dump(),
        "limit": limit,
        "scorer": scorer,
    }
    answer = orjson.loads(respond(orjson.dumps(request), directory))
    assert answer["ok"], answer
    return answer["result"]


def judged(result, scorer="scorer-1", score=0.9, skipped=None):
    return Pushback(
        service="typesafe",
        model="jev-latest",
        scorer=scorer,
        threshold=0.5,
        input_tokens=TOKENS * len(result["candidates"]),
        scores=[
            PromptScore(ref=MessageRef(**item["ref"]), score=score, input=item["input"])
            for item in result["candidates"]
        ],
        skipped=skipped,
    )


def write(built, directory, scorer="scorer-1", score=0.9):
    """One writing of the period: the prompts sent, and the facts' friction."""
    result = asked(built, directory, scorer)
    answer = service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            pushback=judged(result, scorer, score),
        ),
        directory,
    )
    return [item["ref"]["message_id"] for item in result["candidates"]], answer


def kept(directory) -> Pushback:
    saved = ReflectionStore(directory).scores(None, PERIOD)
    assert saved is not None
    return saved.pushback


def test_a_second_writing_sends_nothing_when_nothing_changed(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    assert len(first) > 0
    before = kept(tmp_path)
    again = asked(built, tmp_path)
    assert again["candidates"] == []
    assert (again["prompts"], again["reused"], again["dropped"]) == (
        len(first),
        len(first),
        0,
    )
    sent, answer = write(built, tmp_path)
    assert sent == []
    assert kept(tmp_path) == before
    friction = answer.context.friction
    assert friction is not None
    assert friction.prompts_scored == friction.pushback.prompts == len(first)
    assert friction.input_tokens == TOKENS * len(first)


def test_one_new_prompt_is_the_only_one_sent(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    added = built.say(built.chats[1], "user", "No, that is still broken", at(20, 12))
    sent, answer = write(built, tmp_path, score=0.1)
    assert sent == [added.id]
    friction = answer.context.friction
    assert friction is not None
    assert friction.prompts_scored == len(first) + 1
    # The total counts the kept scores and the new one.
    assert friction.pushback.prompts == len(first)
    assert friction.input_tokens == TOKENS * (len(first) + 1)


def test_an_edited_prompt_is_judged_again(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    position = next(
        index for index, message in enumerate(built.messages) if message.id == first[0]
    )
    edited = built.messages[position].model_copy(update={"content": "Hold it back"})
    built.messages[position] = edited
    # Until it is written again, the prompt as it reads now has no score.
    read = service.execute(
        ReflectionRequest(
            operation="reflection", dataset=built.dataset(), period=PERIOD
        ),
        tmp_path,
    ).context.friction
    assert read is not None and read.prompts_scored == len(first) - 1
    sent, answer = write(built, tmp_path, score=0.1)
    assert sent == [first[0]]
    friction = answer.context.friction
    assert friction is not None
    assert friction.prompts_scored == len(first)
    assert friction.pushback.prompts == len(first) - 1


def test_a_changed_agent_message_before_a_prompt_judges_it_again(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    position = next(
        index
        for index, message in enumerate(built.messages)
        if message.role == "assistant" and message.chat_id == "billing"
    )
    built.messages[position] = built.messages[position].model_copy(
        update={"content": "Done, though two invoices still round up."}
    )
    assert len(asked(built, tmp_path)["candidates"]) == 1


def test_a_prompt_that_left_the_period_loses_its_score(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    gone = first[-1]
    built.messages = [message for message in built.messages if message.id != gone]
    result = asked(built, tmp_path)
    assert (result["candidates"], result["dropped"]) == ([], 1)
    # Asking changes nothing; the writing that follows drops it.
    assert len(kept(tmp_path).scores) == len(first)
    sent, answer = write(built, tmp_path)
    assert sent == []
    assert [score.ref.message_id for score in kept(tmp_path).scores] == first[:-1]
    friction = answer.context.friction
    assert friction is not None and friction.prompts_scored == len(first) - 1


def test_another_scorer_judges_every_prompt_again(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    result = asked(built, tmp_path, scorer="scorer-2")
    assert len(result["candidates"]) == len(first)
    assert (result["reused"], result["dropped"]) == (0, len(first))
    sent, answer = write(built, tmp_path, scorer="scorer-2", score=0.1)
    assert sent == first
    saved = kept(tmp_path)
    assert saved.scorer == "scorer-2"
    assert {score.score for score in saved.scores} == {0.1}
    assert saved.input_tokens == TOKENS * len(first)
    friction = answer.context.friction
    assert friction is not None and friction.pushback.prompts == 0


def test_scores_that_arrived_before_a_failure_are_not_asked_for_again(tmp_path):
    built = november()
    result = asked(built, tmp_path)
    assert len(result["candidates"]) > 1
    partial = judged(result | {"candidates": result["candidates"][:1]})
    service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            pushback=partial,
        ),
        tmp_path,
    )
    rest = asked(built, tmp_path)
    assert rest["candidates"] == result["candidates"][1:]
    assert rest["reused"] == 1


def test_forgetting_a_chat_removes_its_scores_and_keeps_the_rest(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    added = built.say(built.chats[1], "user", "No, that is still broken", at(20, 12))
    write(built, tmp_path)
    assert forget(tmp_path, {"billing"}) >= 1
    assert [score.ref.message_id for score in kept(tmp_path).scores] == [added.id]
    # The forgotten chat's history is gone with it: nothing of it is sent
    # again, and the other chat's score still stands.
    built.messages = [m for m in built.messages if m.chat_id != "billing"]
    built.chats = [item for item in built.chats if item.id != "billing"]
    result = asked(built, tmp_path)
    assert (result["candidates"], result["reused"]) == ([], 1)


def test_scores_kept_before_inputs_stand_and_gain_one(tmp_path):
    built = november()
    result = asked(built, tmp_path)
    earlier = judged(result)
    earlier = earlier.model_copy(
        update={
            "scores": [
                score.model_copy(update={"input": None}) for score in earlier.scores
            ]
        }
    )
    assert earlier.scores[0].input is None
    service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            pushback=earlier,
        ),
        tmp_path,
    )
    assert asked(built, tmp_path)["candidates"] == []
    assert all(score.input is not None for score in kept(tmp_path).scores)


def test_a_period_over_the_bound_keeps_its_earlier_scores(tmp_path):
    built = november()
    first, _ = write(built, tmp_path)
    over = asked(built, tmp_path, limit=len(first) - 1)
    assert (over["candidates"], over["reused"]) == ([], len(first))
    answer = service.execute(
        ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            pushback=judged(over, skipped="too_many_prompts"),
        ),
        tmp_path,
    )
    assert answer.context.friction_unmeasured == "too_many_prompts"
    assert len(kept(tmp_path).scores) == len(first)
    assert asked(built, tmp_path)["candidates"] == []
