"""Copied history in repeated instructions and the spread of the dialogue sample."""

from test_reflection import PERIOD, Builder, at, chat

from mash.insights.reflection import context, history
from mash.insights.reflection.lineage import lineage
from mash.insights.reflection.sample import picks, spread, substantive

HABIT = "Always run the linter before you commit anything."


def fork(built: Builder, name: str, copied: list[tuple[str, str, int]]):
    """A chat that starts with another chat's messages: same times, same text."""
    item = built.add(chat("s-laptop", name, agent="claude-code"))
    for role, text, created_at in copied:
        built.say(item, role, text, created_at)
    return item


def test_forked_copies_are_not_repeats():
    built = Builder()
    opening = [
        ("user", f"Set up the parser module\n{HABIT}", at(3, 9)),
        ("assistant", "The parser module is set up.", at(3, 9, 5)),
    ]
    original = fork(built, "original", opening)
    built.say(original, "user", "Now handle quoted strings please", at(3, 10))
    for index in range(7):
        copy = fork(built, f"fork{index}", opening)
        built.say(
            copy, "user", f"Try variant {index} of the tokenizer", at(4 + index, 9)
        )
    period_history = history.read(built.dataset(), PERIOD)
    copied = lineage(period_history.prompts)
    assert len(copied.copies) == 7
    assert len({copied.root(prompt.message) for prompt in period_history.prompts}) == 1
    facts = context.build(period_history, None)
    assert facts.repeated_instructions == []
    # The copied opening is sampled once; each chat's own later prompt is there.
    sampled = [item.text for item in facts.sample if item.role == "user"]
    assert sampled.count(f"Set up the parser module\n{HABIT}") == 1
    assert "Now handle quoted strings please" in sampled
    assert all(f"Try variant {index} of the tokenizer" in sampled for index in range(7))


def test_independent_repeats_count_once_per_lineage():
    built = Builder()
    for index in range(3):
        item = built.add(chat("s-desk", f"own{index}"))
        built.say(item, "user", f"Task {index}\n{HABIT}", at(5 + index, 9))
    # A fork of own0 that types the habit afresh is still own0's line of work.
    copy = fork(built, "own0-fork", [("user", f"Task 0\n{HABIT}", at(5, 9))])
    built.say(copy, "user", HABIT, at(9, 9))
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    [found] = facts.repeated_instructions
    assert found.text == HABIT
    assert found.chats == 3
    # One reference per lineage; own0 and its fork share one.
    cited = [ref.chat_id for ref in found.messages]
    assert len(cited) == 3 and cited[1:] == ["own1", "own2"]


def test_two_lineages_are_not_a_habit():
    built = Builder()
    for index in range(2):
        opening = [("user", f"Start {index}\n{HABIT}", at(5 + index, 9))]
        fork(built, f"a{index}", opening)
        fork(built, f"b{index}", opening)
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    assert facts.repeated_instructions == []


def test_sample_reaches_later_turns_and_skips_trivial_prompts():
    built = Builder()
    for index in range(3):
        item = built.add(chat("s-laptop", f"long{index}"))
        for turn in range(9):
            text = (
                "ok continue"
                if turn % 2
                else f"Turn {turn} of chat {index}: rework the cache layer"
            )
            built.say(item, "user", text, at(2 + index, 8 + turn))
            built.say(
                item, "assistant", f"Reply to turn {turn}", at(2 + index, 8 + turn, 30)
            )
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    prompts = [item for item in facts.sample if item.role == "user"]
    assert all("ok continue" not in item.text for item in prompts)
    # The first round takes the opening, middle and late turns of the three chats.
    first_round = [item.text.split(" of")[0] for item in prompts[:3]]
    assert sorted(first_round) == ["Turn 0", "Turn 4", "Turn 8"]
    assert {item.ref.chat_id for item in prompts[:3]} == {"long0", "long1", "long2"}
    replies = [item for item in facts.sample if item.role == "assistant"]
    assert len(replies) == len(prompts)


def test_sample_takes_repositories_in_turn():
    built = Builder()
    for index in range(3):
        item = built.add(chat("s-laptop", f"busy{index}", project="/src/busy"))
        for turn in range(4 - index):
            built.say(item, "user", f"Busy chat {index} step {turn} here", at(2, turn))
    quiet = built.add(chat("s-laptop", "quiet", project="/src/quiet"))
    built.say(quiet, "user", "One request for the quiet repository", at(3, 9))
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    assert [item.ref.chat_id for item in facts.sample[:3]] == [
        "busy0",
        "quiet",
        "busy1",
    ]


def test_trivial_prompts_and_spread_order():
    assert not substantive("ok")
    assert not substantive("yes please go ahead and continue")
    assert not substantive("fix it")
    assert substantive("Rename the flag to --dry-run everywhere")
    assert spread(7) == [3, 1, 5, 0, 2, 4, 6]
    assert spread(0) == []


def test_picks_rotate_from_opening_to_middle_to_late():
    built = Builder()
    item = built.add(chat("s-laptop", "c"))
    for turn in range(5):
        built.say(item, "user", f"Step {turn} of the migration plan", at(2, turn))
    period_history = history.read(built.dataset(), PERIOD)
    copied = lineage(period_history.prompts)
    order = [
        [message.ordinal for message in picks(period_history.prompts, copied, offset)]
        for offset in range(3)
    ]
    assert order == [[0, 2, 4, 1, 3], [2, 4, 0, 1, 3], [4, 0, 2, 1, 3]]


def test_copied_prompts_count_once_in_every_number():
    built = Builder()
    repository = "https://github.com/acme/parser.git"
    opening = ("user", "Set up the parser module", at(3, 16))
    middle = ("user", "Add a tokenizer for numbers", at(3, 20))
    late = ("user", "Late fix for the lexer", at(4, 1))
    original = built.add(chat("s-laptop", "orig", repository=repository))
    for role, text, created_at in (opening, middle, late):
        built.say(original, role, text, created_at)
    built.say(original, "user", "Document the parser errors", at(6, 9))
    branch = built.add(chat("s-laptop", "branch", repository=repository))
    for role, text, created_at in (opening, middle):
        built.say(branch, role, text, created_at)
    built.say(branch, "user", "Try a hand-written lexer instead", at(5, 10))
    mirror = built.add(chat("s-desk", "mirror", repository=repository))
    for role, text, created_at in (opening, late):
        built.say(mirror, role, text, created_at)
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    numbers = facts.numbers
    assert (numbers.prompts, numbers.copied_prompts_excluded) == (5, 4)
    assert numbers.days_active == 4
    # Copied, 16:00 would lead three to one; typed, each hour has one prompt.
    assert numbers.peak_hour == 1
    assert numbers.busiest_weekday == "tuesday"
    assert facts.late_sessions.sessions == 1
    rows = {item.ref.chat_id: item for item in facts.chats}
    assert {key: item.prompts for key, item in rows.items()} == {
        "orig": 4,
        "branch": 1,
        "mirror": 0,
    }
    assert [item.ref.chat_id for item in facts.chats] == ["orig", "branch", "mirror"]
    assert rows["mirror"].first_prompt == "Set up the parser module"
    assert facts.read.chats == facts.coverage.chats_listed == 3
    assert [
        (item.name, item.share, item.chats, item.prompts) for item in facts.repositories
    ] == [("parser", 1.0, 3, 5)]
    assert [(item.node, item.prompts, item.chats) for item in facts.machines] == [
        ("laptop", 5, 2),
        ("workstation", 0, 1),
    ]
