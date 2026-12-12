"""Resolved projects join renamed addresses without joining namesakes."""

from test_reflection import PERIOD, Builder, at, chat
from test_reflection_memory import asked, facts_of, row, rows

from mash.insights.reflection import context, history


def project_month() -> Builder:
    built = Builder()
    for index in range(8):
        item = built.add(
            chat(
                "s-laptop",
                f"chat{index}",
                repository="old/repo" if index < 4 else "new/repo",
                project_key="github.com/new/repo",
                project_name="Research",
            )
        )
        built.say(item, "user", f"Work on item {index}", at(index + 1, 10))
    return built


def test_renamed_addresses_share_habits_chips_and_fingerprint():
    built = project_month()
    before = history.read(built.dataset(), PERIOD)
    facts = context.build(before, None)
    assert [(item.name, item.chats) for item in facts.projects] == [("Research", 8)]
    assert [(item.name, item.chats) for item in facts.repositories] == [("Research", 8)]
    assert {item.repository for item in facts.chats} == {"Research"}
    fingerprint = before.fingerprint()
    for item in built.chats:
        item.project_key = "github.com/detached/repo"
    assert history.read(built.dataset(), PERIOD).fingerprint() != fingerprint


def test_distinct_projects_with_the_same_name_stay_separate():
    built = project_month()
    built.chats[-1].project_key = "github.com/other/repo"
    facts = context.build(history.read(built.dataset(), PERIOD), None)
    assert [(item.name, item.chats) for item in facts.repositories] == [
        ("Research (github.com/new/repo)", 7),
        ("Research (github.com/other/repo)", 1),
    ]
    assert facts.projects == []  # Neither project has eight chats now.


def test_memory_groups_by_resolved_key_and_shows_the_given_name():
    memory = rows(
        row(
            "old",
            at(2, 9),
            project="old/repo",
            project_key="new/repo",
            project_name="Research",
        ),
        row(
            "new",
            at(3, 9),
            project="new/repo",
            project_key="new/repo",
            project_name="Research",
        ),
        reads=[
            asked("old", 2, "codex", project_key="new/repo", project_name="Research")
        ],
    )
    facts = facts_of(memory)
    assert facts is not None
    assert [(item.name, item.records) for item in facts.settled] == [("Research", 2)]
    assert facts.leaned_on is not None
    assert facts.leaned_on[0].record.project == "Research"
