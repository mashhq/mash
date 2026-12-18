"""Capture actual Python cluster fitting, semantic inputs and complete charts.

Synthetic only. The installed pinned environment is read-only. Complete legacy
results remain primary evidence; Rust engine/projection differences are separate.
Only random run ID and wall-clock execution time are fixed after the real fit,
then the real renderer-neutral presentation is reapplied to those fixed fields.
"""

from __future__ import annotations

import copy
import hashlib
import math
import platform
import struct
from dataclasses import dataclass
from importlib.metadata import version
from pathlib import Path

import orjson
from mash.insights.analysis.controls import AnalysisControls, SemanticFocus
from mash.insights.analysis.fit import clusters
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
from mash.insights.analysis.semantic import semantic_inputs
from mash.insights.errors import AnalyticsError
from mash.insights.models import QueryScope, Source
from threadpoolctl import threadpool_limits

OUTPUT = Path(__file__).with_name("goldens.json")
RUN_ID = "0123456789abcdef0123456789abcdef"
EXECUTED_AT = "2026-12-17T00:00:00+00:00"
TEXTS = [
    "apple orchard fruit picking harvest tree",
    "apple fruit orchard harvest tree growing",
    "orange fruit orchard citrus harvest picking",
    "orchard apple growing fruit tree harvest",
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
    batch: EmbeddingBatch | None


def unit(index: int, content: str) -> PreparedUnit:
    return PreparedUnit(
        ref=UnitRef(
            source_id=f"source-{index % 2}",
            chat_id=f"chat-{index}",
            turn_id=f"turn-{index}",
        ),
        title=f'Synthetic cluster "{index}" café',
        content=content,
        fingerprint=hashlib.sha256(f"{index}:{content}".encode()).hexdigest(),
        timestamps=[1_735_689_600_000 + (index % 4) * 86_400_000] * 2,
        first_message_id=f"message-{index}",
        project=["Example", "Other", None][index % 3],
        context_refs=[UnitRef(source_id="source-0", chat_id="context", turn_id="old")]
        if index == 1
        else [],
    )


def base(name: str, *, rows: list[list[float]] | None = None) -> Case:
    values = (
        rows or [[1.0, 0.0, 0.0]] * 4 + [[0.0, 1.0, 0.0]] * 3 + [[0.0, 0.0, 1.0]] * 3
    )
    units = [unit(index, TEXTS[index % len(TEXTS)]) for index in range(len(values))]
    prepared = PreparedAnalysis(
        source_revision="synthetic-cluster-revision",
        unit="turn",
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
        scope=QueryScope(projects=["Example", "Other"], exclude_subagents=True),
        coverage=AnalysisCoverage(
            selected_units=len(units) + 1,
            empty_units=0,
            sampled_out_units=0,
            eligible_units=len(units),
            attempted_units=len(units),
            selected_messages=len(units),
            text_bytes=sum(len(u.content) for u in units),
            unknown_time_messages=2,
            acknowledgement_excluded_units=1,
        ),
        warnings=["Synthetic preparation warning."],
        excluded_undated_messages=2,
        excluded_automated_messages=3,
        preparation_changes=PreparationChanges(
            removed_paths=1,
            affected_units=2,
            acknowledgement_messages=1,
        ),
        acknowledgement_excluded=[unit(100, "Thanks")],
    )
    options = AnalysisOptions(action="clusters", unit="turn", group_count=3)
    batch = EmbeddingBatch(
        vectors=[
            EmbeddingVector(fingerprint=u.fingerprint, values=v)
            for u, v in zip(units, values, strict=True)
        ],
        recipe="synthetic-embedding-recipe",
        model="synthetic-model",
        device="cpu",
        dimensions=len(values[0]),
    )
    return Case(name, prepared, options, batch)


def focus(case: Case, vector: list[float], threshold: float) -> None:
    assert case.batch is not None
    case.options.controls.focus = SemanticFocus(
        description="synthetic focus",
        min_similarity=threshold,
    )
    case.prepared.guidance.append(
        Guidance(
            key="focus",
            content="synthetic focus",
            fingerprint="focus-fingerprint",
        )
    )
    case.batch.vectors.append(
        EmbeddingVector(
            fingerprint="focus-fingerprint",
            values=vector,
        )
    )


def content(case: Case, index: int, value: str) -> None:
    assert case.batch is not None
    member = case.prepared.units[index]
    member.content = value
    member.fingerprint = hashlib.sha256(f"{index}:{value}".encode()).hexdigest()
    case.batch.vectors[index].fingerprint = member.fingerprint


def cases() -> list[Case]:
    output = []
    for seed in (0, 42):
        case = base(f"fixed_three_seed_{seed}")
        case.options.seed = seed
        output.append(case)
    one = base("one_unit", rows=[[2.0, -1.0]])
    one.options.group_count = 1
    output.append(one)
    feature = base("one_feature", rows=[[-2.0], [-1.0], [1.0], [2.0]])
    feature.options.group_count = 2
    output.append(feature)
    duplicates = base("normalized_duplicates_too_many", rows=[[1.0, -0.0], [2.0, 0.0]])
    duplicates.options.group_count = 2
    output.append(duplicates)
    excess = base("fixed_too_many_distinct")
    excess.options.group_count = 4
    output.append(excess)
    focused = base("focused_one_group")
    focused.options.group_count = 1
    focus(focused, [1.0, 0.0, 0.0], 0.5)
    output.append(focused)
    excluded = base("focus_excludes_all_skips_count_and_fit")
    excluded.options.group_count = 50
    focus(excluded, [-1.0, -1.0, -1.0], 0.9)
    output.append(excluded)
    density_excluded = copy.deepcopy(excluded)
    density_excluded.name = "density_focus_excludes_all_skips_explicit_sizes"
    density_excluded.options.group_count = "auto"
    density_excluded.options.controls.min_cluster_size = 200
    density_excluded.options.controls.min_samples = 100
    output.append(density_excluded)
    labels = base("display_exclusions_diversity_paths")
    labels.options.controls = AnalysisControls(
        label_exclude_terms=["orchard", "database", "piano"],
        label_exclude_paths=True,
        keyword_diversity=0.4,
    )
    content(
        labels,
        0,
        labels.prepared.units[0].content + " /home/example/path.rs\nfruit harvest",
    )
    output.append(labels)
    vocabulary = base("no_vocabulary_keeps_groups")
    for index in range(len(vocabulary.prepared.units)):
        content(vocabulary, index, "the and okay")
    output.append(vocabulary)
    for name in ("density_three_groups", "density_default", "density_identical"):
        case = base(name)
        case.options.group_count = "auto"
        if name != "density_default":
            case.options.controls.min_cluster_size = 2
            case.options.controls.min_samples = 2
        if name == "density_identical":
            assert case.batch is not None
            for vector in case.batch.vectors:
                vector.values = [1.0, 0.0, 0.0]
        output.append(case)
    tiny = base("density_one_unit", rows=[[1.0, 0.0]])
    tiny.options.group_count = "auto"
    output.append(tiny)
    minimum = copy.deepcopy(tiny)
    minimum.name = "density_explicit_minimum_exceeds_sample"
    minimum.options.controls.min_cluster_size = 2
    output.append(minimum)
    samples = base("density_explicit_samples_exceed_sample")
    samples.options.group_count = "auto"
    samples.options.controls.min_samples = 11
    output.append(samples)
    many = base(
        "density_more_than_fifty_groups",
        rows=[
            [
                math.cos(index * 2 * math.pi / 51 + offset),
                math.sin(index * 2 * math.pi / 51 + offset),
            ]
            for index in range(51)
            for offset in (-1e-5, 1e-5)
        ],
    )
    many.options.group_count = "auto"
    many.options.controls.min_cluster_size = 2
    many.options.controls.min_samples = 1
    output.append(many)
    missing = base("missing_batch_before_nonempty")
    missing.batch = None
    output.append(missing)
    empty = base("empty_with_batch")
    empty.prepared.units = []
    output.append(empty)
    empty_missing = copy.deepcopy(empty)
    empty_missing.name = "missing_batch_before_empty"
    empty_missing.batch = None
    output.append(empty_missing)
    duplicate = base("duplicate_batch_fingerprint")
    assert duplicate.batch is not None
    duplicate.batch.vectors.append(copy.deepcopy(duplicate.batch.vectors[0]))
    output.append(duplicate)
    dimensions = base("dimension_mismatch")
    assert dimensions.batch is not None
    dimensions.batch.vectors[0].values = [1.0]
    output.append(dimensions)
    zero = base("zero_embedding")
    assert zero.batch is not None
    zero.batch.vectors[0].values = [0.0, 0.0, 0.0]
    output.append(zero)
    return output


def bits(values: list[float]) -> list[int]:
    return [struct.unpack("=Q", struct.pack("=d", value))[0] for value in values]


def capture(case: Case) -> dict:
    record = {
        "name": case.name,
        "prepared": case.prepared.model_dump(mode="json"),
        "options": case.options.model_dump(mode="json"),
        "batch": case.batch.model_dump(mode="json") if case.batch else None,
        "batch_bits": [bits(v.values) for v in case.batch.vectors]
        if case.batch
        else None,
    }
    try:
        fitted = clusters(case.prepared, case.options, case.batch)
        fitted.run_id = RUN_ID
        fitted.provenance.run_id = RUN_ID
        fitted.provenance.executed_at = EXECUTED_AT
        fitted = fitted.with_presentation()
        prepared, vectors, _, excluded = semantic_inputs(
            case.prepared,
            case.options,
            case.batch,
        )
        record["normalized_bits"] = [bits(row) for row in vectors.tolist()]
        record["retained_fingerprints"] = [u.fingerprint for u in prepared.units]
        record["excluded_count"] = len(excluded)
        record["expected"] = fitted.model_dump(mode="json")
        coordinates = []
        for member in fitted.membership:
            assert member.x is not None and member.y is not None
            coordinates.append(bits([member.x, member.y]))
        record["coordinates_bits"] = coordinates
        record["focus_similarity_bits"] = bits(
            [item.similarity for item in fitted.focus_excluded]
        )
    except AnalyticsError as error:
        record["error"] = {"code": error.code, "message": str(error)}
    return record


def main() -> None:
    assert version("scikit-learn") == "1.9.1"
    assert version("numpy") == "2.5.5"
    with threadpool_limits(limits=1):
        captured = [capture(case) for case in cases()]
    source = Path(clusters.__code__.co_filename).parent
    paths = [
        source / name
        for name in (
            "fit.py",
            "semantic.py",
            "cluster_labels.py",
            "cluster_result.py",
            "models.py",
        )
    ]
    document = {
        "python": platform.python_version(),
        "packages": {
            name: version(name) for name in ("scikit-learn", "numpy", "scipy")
        },
        "thread_limits": 1,
        "source_sha256": {
            path.name: hashlib.sha256(path.read_bytes()).hexdigest()
            for path in [*paths, Path(__file__)]
        },
        "cases": captured,
    }
    OUTPUT.write_bytes(orjson.dumps(document, option=orjson.OPT_INDENT_2) + b"\n")
    print(f"Captured {len(captured)} actual complete Python cluster outcomes: {OUTPUT}")


if __name__ == "__main__":
    main()
