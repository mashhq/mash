"""Friction, similar instructions and projects in a reflection's facts."""

from test_reflection import PERIOD, Builder, at, chat

from mash.insights.reflection import context, history
from mash.insights.reflection.friction import MAX_FRICTION_SAMPLE, MAX_SAMPLE_PER_CHAT
from mash.insights.reflection.models import InterruptedChat, MessageRef
from mash.insights.reflection.projects import MAX_PROJECTS, MIN_PROJECT_CHATS
from mash.insights.reflection.writeup_models import PromptScore, Pushback


def worked(built: Builder, name: str, prompts: list[str], day: int, **fields):
    item = built.add(chat("s-laptop", name, **fields))
    for position, text in enumerate(prompts):
        built.say(item, "user", text, at(day, 9 + position))
        built.say(item, "assistant", "Done.", at(day, 9 + position, 5))
    return item


def scores(
    found: dict[str, float], threshold: float = 0.5, skipped: bool = False
) -> Pushback:
    """Scores a decision service gave, by message id of chat "s-laptop"."""
    return Pushback(
        service="typesafe",
        model="jev-latest",
        scorer="scorer-1",
        threshold=threshold,
        input_tokens=575 * len(found),
        scores=[
            PromptScore(
                ref=MessageRef(
                    source_id="s-laptop",
                    chat_id=message_id.split("-")[0],
                    message_id=message_id,
                ),
                score=score,
            )
            for message_id, score in found.items()
        ],
        skipped="too_many_prompts" if skipped else None,
    )


def friction_history():
    built = Builder()
    worked(built, "a", ["Start with the parser", "no, use tabs"], 3)
    worked(
        built,
        "b",
        [
            "Set up the parser module",
            "Ship the tokenizer",
            "[Artifact comment sent to Claude] no, the margin",
            "please set up the parser module now",
        ],
        4,
    )
    worked(
        built,
        "scripted",
        ["Write the report", "no, the other report"],
        5,
        started="headless",
    )
    return history.read(built.dataset(), PERIOD)


def test_candidates_skip_openings_composed_prompts_and_headless_chats():
    found = context.scorable(friction_history())
    assert [candidate.ref.message_id for candidate in found] == [
        "a-m2",
        "b-m2",
        "b-m6",
    ]
    # The service reads the end of the agent's message before each prompt.
    assert [candidate.agent_said for candidate in found] == ["Done."] * 3
    assert found[0].person_wrote == "no, use tabs"


def test_without_scores_friction_is_not_measured():
    facts = context.build(friction_history(), None)
    assert facts.friction is None
    assert facts.friction_unmeasured == "not_scored"
    assert all(chat.pushback is None for chat in facts.chats)
    skipped = context.build(friction_history(), None, scores({}, skipped=True))
    assert (skipped.friction, skipped.friction_unmeasured) == (
        None,
        "too_many_prompts",
    )


def test_pushback_counts_prompts_at_or_over_the_threshold():
    facts = context.build(
        friction_history(),
        None,
        # A score for a prompt that is no candidate, or no longer in the
        # history, counts for nothing.
        scores({"a-m2": 0.9, "b-m2": 0.5, "b-m6": 0.49, "scripted-m2": 0.99}),
    )
    friction = facts.friction
    assert friction is not None and facts.friction_unmeasured is None
    assert friction.prompts_scored == 3
    assert (friction.pushback.prompts, friction.pushback.chats) == (2, 2)
    assert [(item.ref.message_id, item.score) for item in friction.sample] == [
        ("a-m2", 0.9),
        ("b-m2", 0.5),
    ]
    by_chat = {item.ref.chat_id: item.pushback for item in facts.chats}
    assert by_chat == {"a": 1, "b": 1, "scripted": None}


def test_the_friction_sample_is_bounded_and_spread():
    built = Builder()
    for index in range(MAX_FRICTION_SAMPLE + 4):
        # Typed afresh: a different day or hour each, so none is a copy.
        worked(built, f"c{index}", ["Start the work", "no, the other way"], 2 + index)
    worked(built, "deep", ["Start"] + [f"no, attempt {n}" for n in range(6)], 1)
    found = {f"c{index}-m2": 0.8 for index in range(MAX_FRICTION_SAMPLE + 4)}
    found |= {f"deep-m{2 * n + 2}": 0.95 for n in range(6)}
    facts = context.build(history.read(built.dataset(), PERIOD), None, scores(found))
    assert facts.friction is not None
    assert facts.friction.pushback.prompts == MAX_FRICTION_SAMPLE + 10
    assert len(facts.friction.sample) == MAX_FRICTION_SAMPLE
    deep = [item for item in facts.friction.sample if item.ref.chat_id == "deep"]
    assert len(deep) == MAX_SAMPLE_PER_CHAT


def test_similar_instructions_need_two_wordings_in_three_lineages():
    built = Builder()
    wordings = [
        "count the lines of code in the repository for me",
        "count the lines of code in this repository",
        "please count lines of code in the repository",
    ]
    for index, text in enumerate(wordings):
        worked(built, f"loc{index}", [f"Task {index} here today", text], 3 + index)
    assent = [
        "okay sounds great, go ahead",
        "sounds great, okay go ahead now",
        "great, sounds okay, go ahead",
    ]
    for index in range(3):
        # One wording only: an exact repeat, not a similar one.
        worked(
            built,
            f"same{index}",
            ["Always run the formatter before committing"],
            6 + index,
        )
        # Assent in other words is not an instruction.
        worked(built, f"ok{index}", [assent[index]], 10 + index)
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    [found] = facts.similar_instructions
    assert (found.chats, found.times, found.variants) == (3, 3, 3)
    assert [ref.chat_id for ref in found.messages] == ["loc0", "loc1", "loc2"]
    [exact] = facts.repeated_instructions
    assert (exact.chats, exact.times) == (3, 3)


def test_projects_need_enough_person_chats_and_keep_the_largest():
    built = Builder()
    for repository, chats, prompts in (
        ("big", MIN_PROJECT_CHATS, 3),
        ("mid", MIN_PROJECT_CHATS, 2),
        ("small", MIN_PROJECT_CHATS, 1),
        ("tiny", MIN_PROJECT_CHATS + 1, 1),
        ("few", MIN_PROJECT_CHATS - 1, 9),
    ):
        for index in range(chats):
            worked(
                built,
                f"{repository}{index}",
                [f"Request {turn} for {repository}" for turn in range(prompts)],
                2 + index,
                repository=f"https://example.com/{repository}.git",
            )
    worked(
        built,
        "big-scripted",
        ["Request from a script", "no, again"],
        20,
        repository="https://example.com/big.git",
        started="headless",
    )
    interruptions = [InterruptedChat(source_id="s-laptop", chat_id="big0", count=2)]
    facts = context.build(history.read(built.dataset(), PERIOD), interruptions)
    assert len(facts.projects) == MAX_PROJECTS
    big, mid, third = facts.projects
    assert (big.name, big.chats, big.person_chats) == ("big", 9, 8)
    assert big.prompts == 3 * MIN_PROJECT_CHATS
    assert big.interruptions is not None and big.interruptions.count == 2
    # No decision service scored the period.
    assert big.pushback is None
    assert mid.name == "mid"
    # Equal prompts: more chats a person began comes first.
    assert third.name == "tiny"
