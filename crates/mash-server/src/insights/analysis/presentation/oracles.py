"""Freeze actual retained topic-presentation methods using synthetic data only."""

import copy
import platform
from datetime import datetime
from pathlib import Path
from typing import Any

import orjson
from mash.insights.analysis.controls import (
    AnalysisPresentation,
    DisplayLabel,
    WordColor,
)
from mash.insights.analysis.models import AnalysisProvenance
from mash.insights.analysis.results import TopicResult


def base() -> TopicResult:
    dates = [
        ["2025-03-29T23:30:00Z", "2025-03-30T01:30:00Z", "2025-03-30T01:30:00Z"],
        ["2025-03-31T23:30:00Z", "2025-04-01T00:30:00Z"],
        ["1969-12-28T23:30:00Z", "2025-12-31T23:30:00Z"],
        [],
    ]
    weights = {
        "b": [0.8, 0.3, 0.1, 0.5],
        "a": [0.2, 0.7, 0.6, 0.5],
        "c": [0.0, 0.0, 0.3, 0.0],
    }
    return TopicResult.model_validate(
        {
            "run_id": "synthetic-run",
            "unit": "turn",
            "text": "user",
            "topics": [
                {
                    "id": key,
                    "label": "Same label" if key != "c" else "Hidden",
                    "keywords": [key],
                    "signature": f"signature-{key}",
                    "weighted_units": sum(values),
                    "matched_units": sum(value >= 0.6 for value in values),
                    "terms": [
                        {"term": f"term-{key}", "weight": 0.7},
                        {"term": f"other-{key}", "weight": 0.3},
                    ]
                    if key != "c"
                    else [],
                    "term_basis": "merged_stored_terms" if key == "a" else "model",
                    "representative_units": [],
                    "qualification": {
                        "status": "excluded" if key == "c" else "qualified",
                        "chats": 1,
                        "days": 2,
                        "projects": 1,
                        "units": 2,
                        "threshold": 0.6,
                        "reasons": ["min_units"] if key == "c" else [],
                    },
                }
                for key, values in weights.items()
            ],
            "units": [
                {
                    "ref": {
                        "source_id": "laptop",
                        "chat_id": f"chat-{index}",
                        "turn_id": str(index),
                    },
                    "title": "Synthetic",
                    "timestamps": [
                        int(datetime.fromisoformat(day).timestamp() * 1000)
                        for day in days
                    ],
                    "project": "mash",
                    "project_known": True,
                    "first_message_id": f"message-{index}",
                }
                for index, days in enumerate(dates)
            ],
            "topic_weights": weights,
            "coverage": {
                "selected_units": 4,
                "empty_units": 0,
                "eligible_units": 4,
                "sampled_out_units": 0,
                "attempted_units": 4,
                "analysed_units": 4,
                "unknown_time_messages": 1,
            },
            "warnings": ["Preserve this source warning only on the original analysis."],
            "provenance": {
                "operation": "topics",
                "source_revision": "synthetic-r1",
                "scope": {
                    "sources": ["laptop"],
                    "projects": ["mash"],
                    "agents": ["codex"],
                },
                "sources": [
                    {
                        "id": "laptop",
                        "node": "laptop",
                        "revision": 3,
                        "record_revision": "r1",
                        "schema_version": 68,
                        "coverage": "partial",
                    }
                ],
                "excluded_undated_messages": 7,
                "excluded_automated_messages": 11,
                "executed_at": "2026-12-18T00:00:00Z",
                "run_id": "synthetic-run",
                "request": {"action": "topics", "unit": "turn"},
                "input_fingerprint": "synthetic",
                "algorithm": "fixture",
                "software": {},
            },
        }
    )


def generate() -> dict[str, Any]:
    cases = []

    def add(
        name: str, result: TopicResult, requested: AnalysisPresentation | None
    ) -> None:
        snapshot = result.model_dump(mode="json")
        chosen = requested
        if chosen is None and "summary" in result.charts:
            provenance = result.charts["summary"].provenance
            if isinstance(provenance, AnalysisProvenance):
                chosen = provenance.presentation
        chosen = chosen or AnalysisPresentation()
        cases.append(
            {
                "name": name,
                "input": snapshot,
                "presentation": requested.model_dump(mode="json")
                if requested is not None
                else None,
                "visible": [
                    topic.model_dump(mode="json")
                    for topic in result.visible_topics(chosen)
                ],
                "summary": result.table(presentation=requested).model_dump(mode="json"),
                "timelines": {
                    interval: result.timeline(
                        interval=interval, presentation=requested
                    ).model_dump(mode="json")
                    for interval in ("day", "week", "month")
                },
                "clouds": {
                    topic.id: result.wordcloud(
                        topic.id, presentation=requested
                    ).model_dump(mode="json")
                    for topic in result.topics
                    if topic.terms
                },
                "presented": result.with_presentation(requested).model_dump(
                    mode="json"
                ),
            }
        )
        assert snapshot == result.model_dump(mode="json")

    for score in ("mixture", "cosine_similarity", "assignment"):
        for zone in (None, "Europe/Berlin", "America/New_York", "Pacific/Apia"):
            result = base()
            result.score_kind = score
            result.provenance.request.time_zone = zone
            add(f"{score}-{zone}", result, None)
    add(
        "show-excluded-labels",
        base(),
        AnalysisPresentation(
            show_excluded=True,
            labels=[DisplayLabel(signature="signature-b", label="Renamed")],
            wordcloud_color_mode="multicolor",
            word_colors=[WordColor(term="term-b", color="#112233")],
        ),
    )
    stored = base()
    stored.charts["summary"] = stored.table(
        presentation=AnalysisPresentation(
            labels=[DisplayLabel(signature="signature-b", label="Stored label")]
        )
    )
    stored.provenance.presentation = AnalysisPresentation(
        labels=[DisplayLabel(signature="signature-b", label="Ignored top-level label")]
    )
    add("stored-summary-fallback", stored, None)
    add("explicit-overrides-stored", stored, AnalysisPresentation())
    top = base()
    top.provenance.presentation = copy.deepcopy(stored.provenance.presentation)
    add("top-level-presentation-not-fallback", top, None)
    empty = base()
    empty.topics = []
    empty.topic_weights = {}
    add("empty-topics", empty, None)
    chat = base()
    chat.unit = "chat"
    chat.provenance.request.unit = "chat"
    add("chat-unit-labels", chat, None)
    signed = base()
    signed.score_kind = "cosine_similarity"
    signed.topic_weights["b"] = [-0.2, 0.3, -1.0, 0.0]
    signed.topics[0].matched_units = 0
    add("negative-cosines-are-not-matches", signed, None)
    for zone in (None, "America/New_York", "Etc/GMT+12"):
        edge = base()
        edge.provenance.request.time_zone = zone
        for member in edge.units:
            member.timestamps = []
        edge.units[0].timestamps = [253402300799000, 253402300799999]
        add(f"full-upper-year-{zone}", edge, None)
    for zone in (None, "Etc/GMT-14"):
        edge = base()
        edge.provenance.request.time_zone = zone
        for member in edge.units:
            member.timestamps = []
        edge.units[0].timestamps = [-62135596800000]
        add(f"full-lower-year-{zone}", edge, None)
    return {
        "source_revision": "07cf5ebd8d2170710e2a4b23dd865e1bd72ab4e8",
        "python": platform.python_version(),
        "cases": cases,
    }


if __name__ == "__main__":
    Path(__file__).with_name("goldens.json").write_bytes(
        orjson.dumps(generate(), option=orjson.OPT_INDENT_2) + b"\n"
    )
