"""Freeze actual retained phase methods on synthetic fitted topic results."""

import copy
import platform
from datetime import datetime
from pathlib import Path
from typing import Any

import orjson
from mash.insights.analysis.controls import (
    AnalysisPresentation,
    DisplayLabel,
    TimelineOptions,
)
from mash.insights.analysis.results import TopicResult


def generate() -> dict[str, Any]:
    original = orjson.loads(
        Path(__file__).parents[1].joinpath("goldens.json").read_bytes()
    )["cases"][0]["input"]
    cases = []

    def base() -> TopicResult:
        result = TopicResult.model_validate(copy.deepcopy(original))
        for index, member in enumerate(result.units):
            member.timestamps = [
                int(datetime.fromisoformat(day).timestamp() * 1000)
                for day in (
                    ["2025-01-01T10:00:00Z", "2025-01-08T10:00:00Z"]
                    if index == 0
                    else ["2025-01-09T11:00:00Z", "2025-01-15T12:00:00Z"]
                    if index == 1
                    else ["2025-02-01T00:00:00Z"]
                    if index == 2
                    else []
                )
            ]
        result.topic_weights = {
            "b": [0.8, 0.1, 0.7, 0.5],
            "a": [0.2, 0.9, 0.3, 0.5],
            "c": [0.0] * 4,
        }
        return result

    def add(
        name: str,
        result: TopicResult,
        options: TimelineOptions,
        presentation: AnalysisPresentation | None = None,
        *,
        presented: bool = True,
    ) -> None:
        result.provenance.request.timeline = options
        before = result.model_dump(mode="json")
        timeline = result.project_timeline(presentation=presentation)
        cases.append(
            {
                "name": name,
                "input": before,
                "options": options.model_dump(mode="json"),
                "presentation": presentation.model_dump(mode="json")
                if presentation is not None
                else None,
                "data": timeline.model_dump(mode="json", exclude={"units"}),
                "chart": timeline.table().model_dump(mode="json"),
                "presented": result.with_presentation(presentation).model_dump(
                    mode="json"
                )
                if presented
                else None,
            }
        )
        assert before == result.model_dump(mode="json")

    for score in ("mixture", "assignment", "cosine_similarity"):
        for interval in ("day", "week", "month"):
            result = base()
            result.score_kind = score
            if score == "cosine_similarity":
                result.topic_weights["b"][1] = -0.5
            add(f"{score}-{interval}", result, TimelineOptions(interval=interval))
    for zone in ("America/New_York", "Europe/Berlin", "Pacific/Apia"):
        result = base()
        result.provenance.request.time_zone = zone
        add(f"zone-{zone}", result, TimelineOptions(interval="week"))
    add("high-support-empty", base(), TimelineOptions(min_units=4, min_share=0.9))
    tied = base()
    tied.topic_weights = {"b": [0.5] * 4, "a": [0.5] * 4, "c": [0.0] * 4}
    for topic in tied.topics:
        topic.qualification = None
    add("ties-no-leader", tied, TimelineOptions(min_share=0.0))
    close = base()
    close.topic_weights = {
        "b": [0.5000000001] * 4,
        "a": [0.4999999999] * 4,
        "c": [0.0] * 4,
    }
    for topic in close.topics:
        topic.qualification = None
    add("isclose-no-leader", close, TimelineOptions(min_share=0.0))
    sampled = base()
    sampled.coverage.sampled_out_units = 1
    add("sampled-warning", sampled, TimelineOptions())
    undated = base()
    for member in undated.units:
        member.timestamps = []
    add("all-undated", undated, TimelineOptions())
    empty = base()
    empty.topics = []
    empty.topic_weights = {}
    add("no-topics-retains-activity", empty, TimelineOptions())
    selected = base()
    selected.provenance.request.selection.start = datetime.fromisoformat(
        "2025-01-08T11:00:00+00:00"
    )
    selected.provenance.request.selection.end = datetime.fromisoformat(
        "2025-01-16T00:00:00+00:00"
    )
    add(
        "selection-exclusive-and-drawn-end", selected, TimelineOptions(interval="month")
    )
    result = base()
    first = result.project_timeline().phases[0]
    add(
        "phase-and-topic-labels",
        result,
        TimelineOptions(),
        AnalysisPresentation(
            show_excluded=True,
            labels=[
                DisplayLabel(signature="signature-b", label="Renamed"),
                DisplayLabel(signature=first.id, label="Phase override"),
            ],
        ),
    )
    result = base()
    result.topics[0].signature = ""
    result.topics[0].qualification = None
    add("empty-signature-fallback-no-qualification", result, TimelineOptions())
    repeated = base()
    repeated.units[0].timestamps *= 3
    repeated.units[1].ref.chat_id = repeated.units[0].ref.chat_id
    repeated.units[1].ref.source_id = repeated.units[0].ref.source_id
    add("duplicate-times-distinct-chats", repeated, TimelineOptions())
    for stamp in (-62_135_596_800_001, 253_402_300_799_999):
        result = base()
        result.units[0].timestamps.append(stamp)
        add(
            f"unusable-period-{stamp}",
            result,
            TimelineOptions(interval="month"),
            presented=False,
        )
    for zone, stamp in (
        (None, -62_135_596_800_000),
        ("America/New_York", 253_402_200_000_000),
        ("Etc/GMT+12", 253_402_290_000_000),
    ):
        result = base()
        result.provenance.request.time_zone = zone
        result.provenance.request.selection.start = datetime.fromisoformat(
            "0001-01-01T00:00:00+00:00"
        )
        result.provenance.request.selection.end = datetime.fromisoformat(
            "9999-12-31T23:59:59.999999+00:00"
        )
        for member in result.units:
            member.timestamps = []
        result.units[0].timestamps = [stamp]
        add(f"full-year-selection-{zone}", result, TimelineOptions(interval="day"))
    gap = base()
    gap.provenance.request.time_zone = "Pacific/Apia"
    for member in gap.units:
        member.timestamps = []
    gap.units[0].timestamps = [
        int(datetime.fromisoformat("2011-12-29T11:00:00+00:00").timestamp() * 1000)
    ]
    gap.units[1].timestamps = [
        int(datetime.fromisoformat("2011-12-30T11:00:00+00:00").timestamp() * 1000)
    ]
    add("skipped-midnight-gap", gap, TimelineOptions(interval="day"))
    return {
        "source_revision": "07cf5ebd8d2170710e2a4b23dd865e1bd72ab4e8",
        "python": platform.python_version(),
        "cases": cases,
    }


if __name__ == "__main__":
    Path(__file__).with_name("goldens.json").write_bytes(
        orjson.dumps(generate(), option=orjson.OPT_INDENT_2) + b"\n"
    )
