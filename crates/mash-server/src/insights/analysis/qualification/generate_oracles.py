"""Freeze synthetic outputs from the existing qualification function.

Run with the already locked Insights environment, from the repository root.
No model, database, network, or agent history is used.
"""

import math
import random
import struct
import sys
from pathlib import Path

import orjson

ROOT = Path(__file__).resolve().parents[6]
sys.path.insert(0, str(ROOT / "insights" / "src"))

from mash.insights.analysis.controls import (  # noqa: E402
    AnalysisControls,
    TopicQualification,
)
from mash.insights.analysis.models import (  # noqa: E402
    AnalysisOptions,
    Member,
    PreparedUnit,
    QualificationResult,
    UnitRef,
)
from mash.insights.analysis.qualification import qualify, signature  # noqa: E402
from pydantic import BaseModel  # noqa: E402


class Case(BaseModel):
    name: str
    units: list[PreparedUnit]
    members: list[Member] | None = None
    weights: list[float]
    options: AnalysisOptions
    categories: bool = False
    expected: QualificationResult


def unit(
    source: str, chat: str, turn: str, days: list[int], project: str | None
) -> PreparedUnit:
    return PreparedUnit(
        ref=UnitRef(source_id=source, chat_id=chat, turn_id=turn),
        title="Synthetic example",
        content="Made-up topic wording.",
        fingerprint=f"synthetic-{source}-{chat}-{turn}",
        timestamps=days,
        project=project,
    )


UNITS = [
    unit("a", "same", "one", [0, 0, 86_400_000], "one"),
    unit("a", "same", "two", [0], "one"),
    unit("b", "same", "three", [-86_400_000], None),
    unit("a", "other", "four", [], ""),
]
CASES: list[Case] = []


def add(
    name: str,
    weights: list[float],
    *,
    empty: bool = False,
    settings: dict[str, int | float] | None = None,
    categories: bool = False,
    category_threshold: float = 0.35,
    known: list[bool] | None = None,
) -> None:
    units = [] if empty else UNITS
    members = (
        None
        if known is None
        else [
            Member(
                ref=item.ref,
                title=item.title,
                timestamps=item.timestamps,
                project=item.project,
                project_known=is_known,
            )
            for item, is_known in zip(units, known, strict=True)
        ]
    )
    options = AnalysisOptions(
        action="topics",
        controls=AnalysisControls(
            qualification=TopicQualification.model_validate(settings or {}),
            category_threshold=category_threshold,
        ),
    )
    expected = qualify(
        units if members is None else members, weights, options, categories=categories
    )
    CASES.append(
        Case(
            name=name,
            units=units,
            members=members,
            weights=weights,
            options=options,
            categories=categories,
            expected=expected,
        )
    )


add("empty-default", [], empty=True)
add("empty-all-reasons", [], empty=True, settings={"min_days": 1, "min_projects": 1})
add("source-qualified-chats-and-deduplicated-days", [1.0, 1.0, 1.0, 1.0])
add("zero-is-not-support", [0.0, -0.0, 0.0, 0.0])
add("negative-mixture-does-not-support", [-0.5, 0.0, -1.0, 0.0])
add(
    "inclusive-weight-threshold",
    [0.199999999, 0.2, 0.7, 1.0],
    settings={"min_weight": 0.2},
)
add("only-chat-threshold-fails", [1.0] * 4, settings={"min_chats": 4})
add("only-day-threshold-fails", [1.0] * 4, settings={"min_days": 4})
add("only-project-threshold-fails", [1.0] * 4, settings={"min_projects": 2})
add("only-unit-threshold-fails", [1.0] * 4, settings={"min_units": 5})
add(
    "category-threshold-is-inclusive",
    [0.499999999, 0.5, 0.7, 1.0],
    categories=True,
    category_threshold=0.5,
)
add(
    "qualification-threshold-overrides-category",
    [0.2, 0.5, 0.7, 1.0],
    categories=True,
    settings={"min_weight": 0.8},
)
add("unknown-member-project", [1.0] * 4, known=[True, False, True, True])
add(
    "unsupported-unknown-project-is-irrelevant",
    [1.0, 0.0, 0.0, 0.0],
    known=[True, False, False, False],
)
add("no-members-is-complete", [0.0] * 4, known=[False] * 4)

Path(__file__).with_name("oracles.json").write_bytes(
    orjson.dumps([case.model_dump(mode="json") for case in CASES]) + b"\n"
)


class SignatureCase(BaseModel):
    references: list[UnitRef]
    weights_bits: list[int]
    expected: str


algorithm = 'synthetic;theme-recipe;"雪"\\\n'
references = [
    UnitRef(source_id=source, chat_id=chat, turn_id=turn)
    for source, chat, turn in [
        ("z", "first", None),
        ("a", 'quote"\\\n', "turn-2"),
        ("雪", "é", ""),
        ("a", "first", None),
    ]
]
random_source = random.Random(42)
weights = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.12345678905,
    0.12345678915,
    0.00000000005,
    -0.00000000005,
    0.00000000105,
    0.00000000115,
    math.nextafter(0.12345678905, -math.inf),
    math.nextafter(0.12345678905, math.inf),
    *[random_source.uniform(-1, 1) for _ in range(244)],
]
signature_cases = []
for index in range(0, len(weights), 4):
    selected = weights[index : index + 4]
    units = [
        PreparedUnit(ref=reference, title="", content="", fingerprint="", timestamps=[])
        for reference in references
    ]
    signature_cases.append(
        SignatureCase(
            references=references,
            weights_bits=[
                int.from_bytes(struct.pack(">d", weight)) for weight in selected
            ],
            expected=signature(algorithm, units, selected),
        )
    )
Path(__file__).with_name("signatures.json").write_bytes(
    orjson.dumps(
        {
            "algorithm": algorithm,
            "cases": [case.model_dump(mode="json") for case in signature_cases],
        }
    )
    + b"\n"
)
