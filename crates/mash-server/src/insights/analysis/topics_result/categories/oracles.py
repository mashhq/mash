"""Private full-result category references from the retained real Python pipeline.

Synthetic only; run in the already installed locked Insights environment. This
draft records legacy software identity honestly; Rust identity is a separate,
explicit migration decision. Only run/time fields are frozen before reapplying
the actual renderer-neutral presentation.
"""

import copy
import hashlib
import platform
import struct
import subprocess
from dataclasses import dataclass
from importlib.metadata import version
from pathlib import Path

import orjson
from mash.insights.analysis.controls import (
    AnalysisCategory,
    AnalysisControls,
    AnalysisPresentation,
    DisplayLabel,
    SemanticFocus,
    TimelineOptions,
    TopicQualification,
)
from mash.insights.analysis.models import (
    AnalysisCoverage,
    AnalysisOptions,
    EmbeddingBatch,
    EmbeddingVector,
    Guidance,
    PreparationChanges,
    PreparedAnalysis,
    PreparedUnit,
    UnitRef,
)
from mash.insights.analysis.topic_fit import topics
from mash.insights.errors import AnalyticsError
from mash.insights.models import Source
from threadpoolctl import threadpool_limits

ROOT = Path(__file__).resolve().parents[7]
OUTPUT = Path(__file__).with_name("goldens.json")
RUN_ID = "0123456789abcdef0123456789abcdef"
EXECUTED_AT = "2026-12-17T00:00:00+00:00"
TEXTS = [
    "apple orchard fruit picking harvest tree",
    "apple fruit orchard harvest tree growing",
    "orange fruit orchard citrus harvest picking",
    "database query sqlite transaction index table",
    "database sqlite query table index joins",
    "database sql transaction table query rows",
    "jazz piano music rhythm concert song",
    "jazz music piano melody song concert",
    "music piano jazz rhythm melody instrument",
]


@dataclass
class Case:
    name: str
    prepared: PreparedAnalysis
    options: AnalysisOptions
    batch: EmbeddingBatch
    presentation: AnalysisPresentation | None = None


def unit(index: int, content: str) -> PreparedUnit:
    return PreparedUnit(
        ref=UnitRef(source_id=f"source-{index % 2}", chat_id=f"chat-{index}"),
        title=f"Synthetic category {index}",
        content=content,
        fingerprint=hashlib.sha256(f"{index}:{content}".encode()).hexdigest(),
        timestamps=[1_735_689_600_000 + (index % 4) * 86_400_000] * 2,
        first_message_id=f"message-{index}",
        project=["Example", "Other", None][index % 3],
        context_refs=[UnitRef(source_id="source-0", chat_id="context", turn_id="old")]
        if index == 1
        else [],
    )


def base(name: str, *, texts: list[str] | None = None) -> Case:
    contents = TEXTS if texts is None else texts
    units = [unit(index, content) for index, content in enumerate(contents)]
    prepared = PreparedAnalysis(
        source_revision="synthetic-category-revision",
        unit="chat",
        text="user",
        units=units,
        sources=[
            Source(
                id=f"source-{index}",
                node=f"machine-{index}",
                revision=7,
                record_revision="synthetic-records",
                schema_version=23,
                coverage="complete",
            )
            for index in range(2)
        ],
        coverage=AnalysisCoverage(
            selected_units=len(units) + 1,
            empty_units=0,
            sampled_out_units=0,
            eligible_units=len(units),
            attempted_units=len(units),
            analysed_units=len(units),
            selected_messages=len(units),
            text_bytes=sum(len(value.encode()) for value in contents),
            unknown_time_messages=2,
            acknowledgement_excluded_units=1,
        ),
        warnings=["Synthetic preparation warning."],
        excluded_undated_messages=2,
        excluded_automated_messages=3,
        preparation_changes=PreparationChanges(
            removed_paths=1, affected_units=2, acknowledgement_messages=1
        ),
        acknowledgement_excluded=[unit(100, "Thanks")],
    )
    options = AnalysisOptions(
        action="topics",
        controls=AnalysisControls(
            categories=[
                AnalysisCategory(
                    id="fruit",
                    name="Fruit growing",
                    description="orchard fruit",
                    examples=["apple harvest"],
                ),
                AnalysisCategory(
                    id="database", name="Database queries", description="database query"
                ),
            ],
            category_threshold=0.5,
        ),
    )
    vectors = [
        EmbeddingVector(
            fingerprint=value.fingerprint,
            values=[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]][
                min(index // 3, 2)
            ],
        )
        for index, value in enumerate(units)
    ]
    for key, values in [
        ("category:fruit:description", [1.0, 0.0, 0.0]),
        ("category:fruit:example:0", [1.0, 0.0, 0.0]),
        ("category:database:description", [0.0, 1.0, 0.0]),
    ]:
        prepared.guidance.append(Guidance(key=key, content=key, fingerprint=key))
        vectors.append(EmbeddingVector(fingerprint=key, values=values))
    return Case(
        name,
        prepared,
        options,
        EmbeddingBatch(
            vectors=vectors,
            recipe="synthetic-remote-recipe",
            model="synthetic-model",
            device="synthetic-device",
            dimensions=3,
        ),
    )


def focus(case: Case, threshold: float, vector: list[float]) -> None:
    case.options.controls.focus = SemanticFocus(
        description="focus", min_similarity=threshold
    )
    case.prepared.guidance.append(
        Guidance(key="focus", content="focus", fingerprint="focus")
    )
    case.batch.vectors.append(EmbeddingVector(fingerprint="focus", values=vector))


def cases() -> list[Case]:
    result = [
        base("baseline"),
        base("overlapping-centroids"),
        base("all-unqualified"),
        base("qualification-threshold"),
        base("turn-source-day-project-support"),
        base("focus-some"),
        base("focus-all"),
        base("terms-no-vocabulary", texts=["the and yes"] * 9),
        base("negative-zero-cosines"),
        base("stable-score-ties"),
        base("label-exclusions-and-diversity"),
        base("presentation-labels-show-excluded"),
        base("phases"),
        base(
            "category-vocabulary-keeps-ubiquitous",
            texts=[f"orchard ubiquitous apple variety{index}" for index in range(24)],
        ),
        base("zero-centroid-error"),
        base("empty-analysis-error", texts=[]),
    ]
    by_name = {case.name: case for case in result}
    by_name["overlapping-centroids"].batch.vectors[-2].values = [0.0, 1.0, 0.0]
    by_name["overlapping-centroids"].options.controls.category_threshold = 0.6
    by_name["all-unqualified"].options.controls.qualification.min_chats = 10
    by_name["qualification-threshold"].options.controls.qualification.min_weight = 0.9
    varied = by_name["turn-source-day-project-support"]
    varied.options.unit = varied.prepared.unit = "turn"
    varied.options.controls.qualification = TopicQualification(
        min_chats=3, min_days=3, min_projects=2, min_units=3
    )
    for index, value in enumerate(varied.prepared.units):
        value.ref.chat_id = f"chat-{index // 3}"
        value.ref.turn_id = f"turn-{index}"
    focus(by_name["focus-some"], 0.8, [0.0, 1.0, 0.0])
    focus(by_name["focus-all"], 0.99, [-1.0, -1.0, -1.0])
    by_name["negative-zero-cosines"].batch.vectors[0].values = [-1.0, 0.0, 0.0]
    by_name["negative-zero-cosines"].options.controls.category_threshold = 0.0
    tied = by_name["stable-score-ties"]
    tied.batch.vectors.reverse()
    for vector in tied.batch.vectors:
        if vector.fingerprint in {value.fingerprint for value in tied.prepared.units}:
            vector.values = [0.6, 0.8, 0.0]
    display = by_name["label-exclusions-and-diversity"]
    display.options.controls.label_exclude_terms = ["apple", "database"]
    display.options.controls.label_exclude_paths = True
    display.options.controls.keyword_diversity = 0.8
    shown = by_name["presentation-labels-show-excluded"]
    shown.options.controls.qualification.min_chats = 10
    shown.presentation = AnalysisPresentation(
        show_excluded=True,
        labels=[DisplayLabel(signature="category:fruit", label="Orchards")],
    )
    by_name["phases"].options.timeline = TimelineOptions(
        interval="day", min_units=1, min_share=0.0
    )
    ubiquitous = by_name["category-vocabulary-keeps-ubiquitous"]
    for vector in ubiquitous.batch.vectors[:24]:
        vector.values = [1.0, 0.0, 0.0]
    by_name["zero-centroid-error"].batch.vectors[-2].values = [-1.0, 0.0, 0.0]
    for threshold in [0.6, float.fromhex("0x1.3333333333334p-1")]:
        boundary = copy.deepcopy(tied)
        boundary.name = f"threshold-{threshold.hex()}"
        boundary.options.controls.category_threshold = threshold
        result.append(boundary)
    return result


def main() -> None:
    frozen = []
    for case in cases():
        row = {
            "name": case.name,
            "prepared": case.prepared.model_dump(mode="json"),
            "options": case.options.model_dump(mode="json"),
            "batch": case.batch.model_dump(mode="json"),
            "batch_bits": [
                [
                    struct.unpack(">Q", struct.pack(">d", value))[0]
                    for value in vector.values
                ]
                for vector in case.batch.vectors
            ],
            "category_threshold_bits": struct.unpack(
                ">Q", struct.pack(">d", case.options.controls.category_threshold)
            )[0],
            "presentation": case.presentation.model_dump(mode="json")
            if case.presentation is not None
            else None,
        }
        with threadpool_limits(limits=1):
            try:
                actual = topics(case.prepared, case.options, case.batch)
                actual.run_id = actual.provenance.run_id = RUN_ID
                actual.provenance.executed_at = EXECUTED_AT
                actual = actual.with_presentation(case.presentation)
                row["expected"] = actual.model_dump(mode="json")
            except AnalyticsError as error:
                row["error"] = {"code": error.code, "message": str(error)}
        frozen.append(row)
    source = ROOT / "insights/src/mash/insights/analysis"
    OUTPUT.write_bytes(
        orjson.dumps(
            {
                "source_revision": subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
                ).strip(),
                "python": platform.python_version(),
                "packages": {
                    name: version(name)
                    for name in ["numpy", "scipy", "scikit-learn", "orjson", "pydantic"]
                },
                "source_sha256": {
                    name: hashlib.sha256((source / name).read_bytes()).hexdigest()
                    for name in [
                        "topic_fit.py",
                        "semantic.py",
                        "fit_common.py",
                        "qualification.py",
                        "results.py",
                        "result_common.py",
                    ]
                },
                "cases": frozen,
            },
            option=orjson.OPT_INDENT_2,
        )
        + b"\n"
    )
    print(f"{len(frozen)} cases -> {OUTPUT}")


if __name__ == "__main__":
    main()
