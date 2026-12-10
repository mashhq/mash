"""Friction signals, similar instructions and projects in a reflection's facts."""

import pytest
from test_reflection import PERIOD, Builder, at, chat

from mash.insights.reflection import context, history
from mash.insights.reflection.friction import MAX_FRICTION_SAMPLE, phrase_match
from mash.insights.reflection.models import InterruptedChat
from mash.insights.reflection.projects import MAX_PROJECTS, MIN_PROJECT_CHATS


@pytest.mark.parametrize(
    "text",
    [
        "no, use the other key",
        "Nope\n\ntry the staging bucket",
        "wait, the dashboard too?",
        "No no no i meant the release notes",
        "that's not what I asked for",
        "Why did you delete the fixture?",
        "you forgot the migration",
        "revert that, I liked the old copy",
        "go back to what it was before",
        "it's still not working",
        "like i said, keep it on loopback",
        "don’t push to main",
        "stop",
    ],
)
def test_phrase_matches_are_read_from_the_opening(text):
    assert phrase_match(text)


@pytest.mark.parametrize(
    "text",
    [
        "no need for a new flag",
        "no worries, take your time",
        "wait, so what does the queue do?",
        "wait hmm, maybe a cache",
        "make it faster",
        "after I said take your time, it got better",
        "Note: the stop button is red",
    ],
)
def test_requests_questions_and_asides_are_not_phrase_matches(text):
    assert not phrase_match(text)


def worked(built: Builder, name: str, prompts: list[str], day: int, **fields):
    item = built.add(chat("s-laptop", name, **fields))
    for position, text in enumerate(prompts):
        built.say(item, "user", text, at(day, 9 + position))
        built.say(item, "assistant", "Done.", at(day, 9 + position, 5))
    return item


def test_signals_count_person_chats_and_skip_openings():
    built = Builder()
    worked(built, "a", ["no, start with the parser", "no, use tabs"], 3)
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
    # A marker between b's first and second prompts (ordinals 0 and 2).
    interrupted = [
        InterruptedChat(source_id="s-laptop", chat_id="b", count=1, ordinals=[1])
    ]
    facts = context.build(history.read(built.dataset(), PERIOD), interrupted)
    friction = facts.friction
    # The opening "no, start ..." answers no agent; a composed prompt and the
    # headless chat are left out.
    assert friction.prompts_read == 3
    assert friction.after_interruption is not None
    assert (friction.after_interruption.prompts, friction.re_asks.prompts) == (1, 0)
    assert (friction.phrase_matches.prompts, friction.phrase_matches.chats) == (1, 1)
    assert [(item.ref.message_id, item.signals) for item in friction.sample] == [
        ("b-m2", ["after_interruption"]),
        ("a-m2", ["phrase_match"]),
    ]
    by_chat = {item.ref.chat_id: item.friction for item in facts.chats}
    assert by_chat["scripted"] is None
    assert by_chat["b"] is not None and by_chat["b"].after_interruption == 1


def test_a_re_ask_repeats_the_previous_prompt():
    built = Builder()
    worked(
        built,
        "c",
        [
            "Read the whole design transcript from scratch",
            "Read the whole design transcript from the start",
        ],
        3,
    )
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    assert facts.friction.re_asks.prompts == 1
    # Without marker positions, prompts after interruptions are not counted.
    assert facts.friction.after_interruption is None


def test_the_friction_sample_is_bounded():
    built = Builder()
    for index in range(MAX_FRICTION_SAMPLE + 4):
        # Typed afresh: a different day or hour each, so none is a copy.
        worked(built, f"c{index}", ["Start the work", "no, the other way"], 2 + index)
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    assert facts.friction.phrase_matches.prompts == MAX_FRICTION_SAMPLE + 4
    assert len(facts.friction.sample) == MAX_FRICTION_SAMPLE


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
    assert big.friction.phrase_matches.prompts == 0
    assert mid.name == "mid"
    # Equal prompts: more chats a person began comes first.
    assert third.name == "tiny"
