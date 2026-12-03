"""Source-qualified topic support and content-bound display signatures."""

import hashlib
from typing import Literal

import orjson

from .models import AnalysisOptions, PreparedUnit, QualificationResult


def qualify(
    units: list[PreparedUnit],
    weights,
    options: AnalysisOptions,
    *,
    categories: bool = False,
) -> QualificationResult:
    settings = options.controls.qualification
    threshold = max(
        settings.min_weight, options.controls.category_threshold if categories else 0.0
    )
    supporting = [
        unit
        for unit, weight in zip(units, weights, strict=True)
        if weight > 0 and weight >= threshold
    ]
    chats = len({(unit.ref.source_id, unit.ref.chat_id) for unit in supporting})
    days = len({day for unit in supporting for day in unit.timestamps})
    projects = len({unit.project for unit in supporting if unit.project})
    reasons: list[Literal["min_chats", "min_days", "min_projects"]] = []
    if chats < settings.min_chats:
        reasons.append("min_chats")
    if days < settings.min_days:
        reasons.append("min_days")
    if projects < settings.min_projects:
        reasons.append("min_projects")
    return QualificationResult(
        status="excluded" if reasons else "qualified",
        chats=chats,
        days=days,
        projects=projects,
        units=len(supporting),
        threshold=threshold,
        reasons=reasons,
    )


def signature(algorithm: str, units: list[PreparedUnit], weights) -> str:
    # Ignore numerical noise from equivalent SDK and Rust JSON round trips.
    members = sorted(
        (
            (unit.ref.model_dump(), round(float(weight), 10))
            for unit, weight in zip(units, weights, strict=True)
        ),
        key=lambda item: orjson.dumps(item[0]),
    )
    return hashlib.sha256(orjson.dumps([algorithm, members])).hexdigest()
