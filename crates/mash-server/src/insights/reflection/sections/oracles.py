"""Capture original written-section checks using existing synthetic journeys."""

from __future__ import annotations

import hashlib
import sys
from pathlib import Path

import orjson
from mash.insights.errors import AnalyticsError
from mash.insights.models import Dataset
from mash.insights.reflection import history
from mash.insights.reflection.models import Period, ReflectionContext
from mash.insights.reflection.writeup_models import ReflectionWriteup
from mash.insights.reports import section_drafts


def capture(case):
    value = ReflectionWriteup.model_validate(case["writeup"])
    provenance = section_drafts.Provenance.model_validate(
        value.model_dump(include=set(section_drafts.Provenance.model_fields))
    )
    dataset = Dataset.model_validate(case["dataset"])
    period = Period.model_validate(case["period"])
    facts = ReflectionContext.model_validate(case["facts"])
    held = history.read(dataset, period)
    outcomes = []
    for draft in section_drafts.split(value):
        error = None
        output = None
        try:
            output = section_drafts.checked(draft, provenance, held, facts)
        except AnalyticsError as failure:
            error = {"code": failure.code, "message": str(failure)}
        outcomes.append(
            {
                "input": draft.model_dump(mode="json"),
                "output": None if output is None else output.model_dump(mode="json"),
                "error": error,
            }
        )
    return {
        "name": case["name"],
        "dataset": case["dataset"],
        "period": case["period"],
        "facts": case["facts"],
        "provenance": provenance.model_dump(mode="json"),
        "writeup": value.model_dump(mode="json"),
        "drafts": outcomes,
    }


def main() -> None:
    source = Path(sys.argv[1])
    cases = orjson.loads(source.read_bytes())["cases"]
    baseline = cases[0]
    for name, changes in (
        ("wrong-section-revision", {"source_revision": "another-revision"}),
        ("foreign-section-writer", {"generated_by": {"via": "agent"}}),
    ):
        cases.append(
            {**baseline, "name": name, "writeup": {**baseline["writeup"], **changes}}
        )
    result = {
        "source_sha256": hashlib.sha256(
            Path(section_drafts.__file__).read_bytes()
        ).hexdigest(),
        "checks_fixture_sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
        "cases": [capture(case) for case in cases],
    }
    raw = orjson.dumps(result, option=orjson.OPT_INDENT_2) + b"\n"
    Path(sys.argv[2]).write_bytes(raw)
    print(
        f"captured {len(cases) * 9} original section outcomes; sha256={hashlib.sha256(raw).hexdigest()}"
    )


if __name__ == "__main__":
    main()
