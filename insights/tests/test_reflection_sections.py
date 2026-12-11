"""Areas, habits by project, friction and automations in a saved writeup."""

import orjson
import pytest
from test_reflection import PERIOD, Builder, at, chat, november, save, writeup

from mash.insights.errors import AnalyticsError
from mash.insights.reflection.projects import MIN_PROJECT_CHATS
from mash.insights.reflection.sections import untagged_allowance
from mash.insights.reflection.writeup_models import ReflectionWriteup
from mash.insights.reports.reflections import ReflectionStore

BILLING = {"source_id": "s-laptop", "chat_id": "billing"}
WEB = {"source_id": "s-desk", "chat_id": "web"}


def changed(built: Builder | None = None, **sections) -> ReflectionWriteup:
    """The test writeup with other sections.

    Its last topic holds all of ``built``, and unless ``areas`` is given, its
    reliability area does too.
    """
    base = writeup().model_dump(mode="json") | sections
    if built is not None:
        listed = [
            {"source_id": item.source_id, "chat_id": item.id}
            for item in built.chats
            if item.id not in {"helper", "old"}
        ]
        base["topics"][2]["chats"] = listed
        if "areas" not in sections:
            base["areas"] = [{"area": "reliability", "chats": listed}]
    return ReflectionWriteup.model_validate_json(orjson.dumps(base))


def rejected(built: Builder, tmp_path, value: ReflectionWriteup) -> list[str]:
    with pytest.raises(AnalyticsError) as error:
        save(built.dataset(), tmp_path, value)
    assert error.value.code == "invalid_writeup"
    return str(error.value).splitlines()


def test_areas_are_counted_by_mash(tmp_path):
    kept = save(
        november().dataset(),
        tmp_path,
        changed(
            areas=[
                {"area": "testing", "chats": [BILLING], "share": 0.9},
                {"area": "ui_ux", "chats": [BILLING, WEB]},
            ]
        ),
    )
    assert kept.writeup is not None
    assert [(area.area, area.share) for area in kept.writeup.areas] == [
        ("testing", 0.5),
        ("ui_ux", 1.0),
    ]


def test_area_checks_name_their_fields(tmp_path):
    lines = rejected(
        november(),
        tmp_path,
        changed(
            areas=[
                {"area": "testing", "chats": [BILLING, BILLING]},
                {"area": "testing", "chats": [{"source_id": "s-x", "chat_id": "x"}]},
                {"area": "docs", "chats": [BILLING]},
                {"area": "ui_ux", "chats": []},
                {"area": "performance", "chats": [BILLING]},
            ]
        ),
    )
    assert lines == [
        "areas: names testing twice.",
        "areas[0].chats: lists a chat twice.",
        "areas[1].chats[0]: is not a chat of this period.",
        "areas[3].chats: must hold 1 to 300 items.",
        "areas: put 1 chats in more than 2 areas; give each chat at most 2.",
    ]


def test_an_unknown_area_is_refused_by_the_contract():
    with pytest.raises(ValueError):
        changed(areas=[{"area": "vibes", "chats": [BILLING]}])


def test_areas_tag_nearly_every_chat(tmp_path):
    # Of the month's two chats, one may go untagged, but not both.
    one = changed(areas=[{"area": "docs", "chats": [WEB]}])
    assert save(november().dataset(), tmp_path, one).writeup_state == "current"
    assert rejected(november(), tmp_path, changed(areas=[])) == [
        "areas: leave 2 of the period's 2 chats untagged;"
        " tag nearly every chat with an area."
    ]
    assert [untagged_allowance(listed) for listed in (2, 10, 98)] == [1, 2, 19]


def project_month() -> Builder:
    """November with one project of enough chats a person began."""
    built = november()
    for index in range(MIN_PROJECT_CHATS):
        item = built.add(
            chat("s-desk", f"shop{index}", repository="git@example.com:me/shop.git")
        )
        built.say(
            item, "user", f"Shop request {index}: tidy the cart", at(5, 9 + index)
        )
    return built


def tendency(chat_id: str, message_id: str, quote: str) -> dict:
    return {
        "title": "You tidy as you go",
        "detail": "Each shop chat ends with a cleanup.",
        "evidence": [
            {
                "source_id": "s-desk" if chat_id != "billing" else "s-laptop",
                "chat_id": chat_id,
                "message_id": message_id,
                "quote": quote,
            }
        ],
    }


def test_habits_are_written_for_each_project_from_its_own_chats(tmp_path):
    built = project_month()
    own = tendency("shop0", "shop0-m0", "tidy the cart")
    kept = save(
        built.dataset(),
        tmp_path,
        changed(
            built,
            projects=[{"repository": "shop", "tendencies": [own]}],
            areas=[
                {
                    "area": "code_quality",
                    "chats": [{"source_id": "s-desk", "chat_id": "shop0"}],
                },
                {
                    "area": "testing",
                    "chats": [
                        {"source_id": "s-desk", "chat_id": f"shop{index}"}
                        for index in range(1, MIN_PROJECT_CHATS)
                    ],
                },
            ],
        ),
    )
    assert kept.writeup is not None
    area, _ = kept.writeup.areas
    assert area.area == "code_quality"
    [share] = area.projects
    assert (share.name, share.chats, share.share) == ("shop", 1, 0.125)
    lines = rejected(
        built,
        tmp_path,
        changed(
            built,
            projects=[
                {
                    "repository": "shop",
                    "tendencies": [tendency("billing", "billing-m0", "half-even")],
                }
            ],
        ),
    )
    assert lines == [
        "projects[0].tendencies[0].evidence[0]: is not from a chat in shop."
    ]
    assert rejected(built, tmp_path, changed(built, projects=[])) == [
        "projects: must hold one item for each of the context's projects (shop)."
    ]


def test_friction_needs_one_to_three_items(tmp_path):
    assert rejected(november(), tmp_path, changed(frictions=[])) == [
        "frictions: must hold 1 to 3 items."
    ]


def repeated_month() -> Builder:
    built = november()
    for index in range(3):
        item = built.add(chat("s-desk", f"fmt{index}"))
        built.say(
            item, "user", "Always run the formatter before committing", at(6 + index, 9)
        )
    return built


def automation(n: int, message: str, kind: str = "instruction") -> dict:
    return {
        "based_on": {"kind": kind, "n": n},
        "instruction": "Format before committing",
        "times": 99,
        "chats": 99,
        "evidence": [
            {
                "source_id": "s-desk",
                "chat_id": message.split("-")[0],
                "message_id": message,
                "quote": "formatter",
            }
        ],
        "automation": {
            "kind": "hook",
            "title": "Format on commit",
            "detail": "A pre-commit hook runs the formatter.",
            "draft": "#!/bin/sh\njust fmt\n",
        },
    }


def test_automations_take_their_counts_from_the_repeat(tmp_path):
    built = repeated_month()
    kept = save(
        built.dataset(),
        tmp_path,
        changed(built, automations=[automation(1, "fmt1-m0")]),
    )
    assert kept.writeup is not None
    [item] = kept.writeup.automations
    assert (item.times, item.chats) == (3, 3)


def test_automations_rest_on_a_repeat_and_cite_its_messages(tmp_path):
    built = repeated_month()
    lines = rejected(
        built,
        tmp_path,
        changed(
            built,
            automations=[
                automation(2, "fmt0-m0"),
                automation(1, "fmt0-m0", kind="similar"),
                automation(1, "billing-m0"),
            ],
        ),
    )
    assert lines == [
        "automations[0].based_on: is not the n of a repeated_instructions item.",
        "automations[1].based_on: is not the n of a similar_instructions item.",
        "automations[2].evidence[0]: is not a message of this period.",
    ]
    quoted = automation(1, "fmt0-m0")
    quoted["evidence"][0] |= {
        "source_id": "s-laptop",
        "chat_id": "billing",
        "message_id": "billing-m0",
        "quote": "half-even",
    }
    assert rejected(built, tmp_path, changed(built, automations=[quoted])) == [
        "automations[0].evidence[0]: is not one of that repeat's messages."
    ]


def test_a_format_one_writeup_reads_as_none(tmp_path):
    built = november()
    save(built.dataset(), tmp_path, writeup())
    (stored,) = (tmp_path / "reflections").glob("*.json")
    old = orjson.loads(stored.read_bytes())
    old["format_version"] = 1
    old["writeup"]["format_version"] = 1
    stored.write_bytes(orjson.dumps(old))
    assert ReflectionStore(tmp_path).get(None, PERIOD) is None
    shown = save(built.dataset(), tmp_path)
    assert (shown.writeup_state, shown.writeup) == ("none", None)
    # Writing the month again replaces it.
    assert save(built.dataset(), tmp_path, writeup()).writeup_state == "current"
    assert orjson.loads(stored.read_bytes())["format_version"] == 2
