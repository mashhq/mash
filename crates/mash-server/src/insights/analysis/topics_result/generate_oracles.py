"""Synthetic full-result goldens from the retained Python lexical analysis.

Run with the already locked Insights environment. Numerical engine identity is
explicitly the new Rust recipe; measured outputs still come from the actual
retained Python pipeline. No history, models or service are involved.
"""

import hashlib
import sys
from importlib.metadata import version
from pathlib import Path

import orjson
from threadpoolctl import threadpool_limits

ROOT = Path(__file__).resolve().parents[6]
sys.path.insert(0, str(ROOT / "insights" / "src"))

from mash.insights.analysis.controls import AnalysisControls, TopicQualification  # noqa: E402
from mash.insights.analysis.models import (  # noqa: E402
    AnalysisCoverage,
    AnalysisOptions,
    PreparationChanges,
    PreparedAnalysis,
    PreparedUnit,
    UnitRef,
)
from mash.insights.analysis.qualification import signature  # noqa: E402
from mash.insights.analysis.topic_fit import topics  # noqa: E402
from mash.insights.models import Source  # noqa: E402

FROZEN = ROOT / "crates/mash-server/src/insights/analysis/topics/tests/fixtures.json"
CONTENTS = orjson.loads(FROZEN.read_bytes())["existing_75_unit_support_reference"][
    "contents"
]
assert all(content.isascii() for content in CONTENTS)
RUN_ID = "0123456789abcdef0123456789abcdef"
EXECUTED_AT = "2026-12-17T00:00:00+00:00"


def unit(index: int, content: str, *, turn: bool) -> PreparedUnit:
    return PreparedUnit(
        ref=UnitRef(
            source_id=f"source-{index % 2}",
            chat_id=f"chat-{index}",
            turn_id=f"turn-{index}" if turn else None,
        ),
        title=f'Synthetic "topic" {index}',
        content=content,
        fingerprint=hashlib.sha256(content.encode()).hexdigest(),
        timestamps=[(index % 4) * 86_400_000, (index % 4) * 86_400_000],
        first_message_id=f"message-{index}",
        project=["Example", "Other", None][index % 3],
        context_refs=[
            UnitRef(source_id="source-0", chat_id="context", turn_id="previous")
        ]
        if index == 1
        else [],
    )


def rust_recipe(lda: bool) -> str:
    features = "count" if lda else "tfidf-sublinear-l2"
    method = (
        "lda-batch-vb50-as103-mt19937-v1"
        if lda
        else "nmf-randomized-lu-nalgebra0.35.0-nndsvda-cd500-v1;"
        "nmf-zero-baseline-eps-v1"
    )
    return (
        f"mash-rust-topic-v1;{features}-ucd15-nfkd-unicode-1-2gram-20000-"
        "english-conversational-v1-stopwords-mindf2-maxdf0.5;"
        f"feature-frequency-lexical-ties-v1;{method};row-normalized;"
        "distinctive-labels-v1;broad-last-2.5x-v1"
    )


cases = []
for lda, seed, excluded, turn in [
    (False, 0, False, False),
    (False, 42, False, False),
    (True, 0, False, False),
    (True, 42, False, False),
    (False, 0, True, False),
    (True, 42, False, True),
]:
    units = [unit(index, content, turn=turn) for index, content in enumerate(CONTENTS)]
    count = len(units)
    prepared = PreparedAnalysis(
        source_revision="synthetic-source-revision",
        unit="turn" if turn else "chat",
        text="user",
        units=units,
        sources=[
            Source(
                id=f"source-{index}",
                node=f"machine-{index}",
                revision=7,
                record_revision="synthetic-record-revision",
                schema_version=23,
                coverage="complete",
            )
            for index in range(2)
        ],
        coverage=AnalysisCoverage(
            selected_units=count + 1,
            empty_units=0,
            eligible_units=count,
            sampled_out_units=0,
            attempted_units=count,
            analysed_units=count,
            selected_messages=count,
            unknown_time_messages=2,
            text_bytes=sum(len(value.encode()) for value in CONTENTS),
            acknowledgement_excluded_units=1,
        ),
        warnings=["Synthetic preparation warning."],
        excluded_undated_messages=2,
        excluded_automated_messages=3,
        preparation_changes=PreparationChanges(
            removed_paths=1, affected_units=2, acknowledgement_messages=1
        ),
        acknowledgement_excluded=[unit(100, "Thanks", turn=turn)],
    )
    options = AnalysisOptions(
        action="topics",
        unit=prepared.unit,
        seed=seed,
        topic_count=4,
        controls=AnalysisControls(
            topic_algorithm="lda" if lda else "nmf",
            qualification=TopicQualification(min_chats=100 if excluded else 3),
        ),
    )
    with threadpool_limits(limits=1):
        result = topics(prepared, options)
    legacy_algorithm = result.provenance.algorithm
    algorithm = rust_recipe(lda)
    result.run_id = result.provenance.run_id = RUN_ID
    result.provenance.executed_at = EXECUTED_AT
    result.provenance.algorithm = algorithm
    result.provenance.software = {"mash-server": "checked-against-running-crate"}
    if not lda:
        result.provenance.software["nalgebra"] = "0.35.0"
    for topic in result.topics:
        topic.signature = signature(
            algorithm, result.units, result.topic_weights[topic.id]
        )
    # Rebuild actual presentation after the explicitly versioned engine identity
    # so charts retain truthful provenance as well as the measured rows.
    result = result.with_presentation()
    cases.append(
        {
            "name": (
                f"{'lda' if lda else 'nmf'}-seed{seed}-excluded{excluded}-turn{turn}"
            ),
            "prepared": prepared.model_dump(mode="json"),
            "options": options.model_dump(mode="json"),
            "legacy_algorithm": legacy_algorithm,
            "expected": result.model_dump(mode="json"),
        }
    )

Path(__file__).with_name("goldens.json").write_bytes(
    orjson.dumps(
        {
            "python": sys.version.split()[0],
            "packages": {
                name: version(name)
                for name in ["numpy", "scipy", "scikit-learn", "orjson", "pydantic"]
            },
            "source_sha256": {
                name: hashlib.sha256(
                    (ROOT / "insights/src/mash/insights/analysis" / name).read_bytes()
                ).hexdigest()
                for name in [
                    "topic_fit.py",
                    "fit_common.py",
                    "qualification.py",
                    "semantic.py",
                    "results.py",
                    "result_common.py",
                ]
            },
            "cases": cases,
        }
    )
    + b"\n"
)
