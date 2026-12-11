"""Topic icons in a saved writeup: from the fixed list, or left out."""

from pathlib import Path

import orjson
import pytest
from test_reflection import november, save, writeup

from mash.insights.errors import AnalyticsError
from mash.insights.reflection.icons import ICONS
from mash.insights.reflection.writeup_models import ReflectionWriteup

SHARED = Path(__file__).parents[2] / "crates/mash-model/src/topic_icons.json"


def with_icons(change) -> ReflectionWriteup:
    base = writeup().model_dump(mode="json")
    change(base)
    return ReflectionWriteup.model_validate_json(orjson.dumps(base))


def test_the_names_are_the_shared_list_in_its_order():
    shared = orjson.loads(SHARED.read_bytes())["icons"]
    assert list(ICONS) == [icon["name"] for icon in shared]
    assert len(set(ICONS)) == len(ICONS)


def test_a_writeup_without_icons_is_saved_as_before(tmp_path):
    kept = save(november().dataset(), tmp_path, writeup())
    assert kept.writeup is not None
    assert kept.writeup.topics[0].icon is None
    assert kept.writeup.time_pattern_icon is None


def test_listed_icons_are_kept(tmp_path):
    def choose(base):
        base["topics"][0]["icon"] = "rocket"
        base["observations"][0]["icon"] = "check-circle"
        base["frictions"][0]["icon"] = "bug"
        base["frictions"][0]["fix"]["icon"] = "wrench"
        base["questions"][0]["icon"] = "question"
        base["time_pattern"] = "Most chats began in the afternoon."
        base["time_pattern_icon"] = "clock"

    kept = save(november().dataset(), tmp_path, with_icons(choose)).writeup
    assert kept is not None
    assert kept.topics[0].icon == "rocket"
    assert kept.frictions[0].fix.icon == "wrench"
    assert kept.time_pattern_icon == "clock"


def test_every_unlisted_icon_is_named_for_one_correction(tmp_path):
    def choose(base):
        base["topics"][1]["icon"] = "sparkle"
        base["frictions"][0]["fix"]["icon"] = "Wrench"
        base["questions"][1]["icon"] = ""
        base["time_pattern"] = None
        base["time_pattern_icon"] = "moon"

    with pytest.raises(AnalyticsError) as error:
        save(november().dataset(), tmp_path, with_icons(choose))
    assert error.value.code == "invalid_writeup"
    lines = str(error.value).splitlines()
    assert [line.split(": ")[0] for line in lines] == [
        "topics[1].icon",
        "frictions[0].fix.icon",
        "questions[1].icon",
        "time_pattern_icon",
    ]
    assert "use one of: database, hard-drives" in lines[0]
    assert lines[-1] == "time_pattern_icon: must be null without time_pattern."
