"""Capture actual Python cluster chart results over synthetic source members."""

from __future__ import annotations

import hashlib
import platform
from importlib.metadata import version
from pathlib import Path

import orjson
from mash.insights.analysis import cluster_result, result_common
from mash.insights.analysis.controls import (
    AnalysisControls,
    AnalysisPresentation,
    DisplayLabel,
)
from mash.insights.analysis.models import AnalysisOptions, Cluster, Projection
from mash.insights.analysis.results import ClusterResult, TopicResult


def base() -> ClusterResult:
    """Reuse the adjacent, synthetic source fixture, not its derived answers."""
    path = Path(__file__).parents[1] / "goldens.json"
    source = TopicResult.model_validate(
        orjson.loads(path.read_bytes())["cases"][0]["input"]
    )
    options = AnalysisOptions(
        action="clusters",
        unit="turn",
        group_count=2,
        seed=7,
        controls=AnalysisControls(cluster_algorithm="kmeans", projection="pca"),
    )
    source.provenance.operation = "clusters"
    source.provenance.request = options
    members = source.units
    for index, member in enumerate(members):
        member.cluster_id = ("group-2", "group-1", None, "group-1")[index]
        member.x = [0.25, -2.0, 3.5, 1.0][index]
        member.y = [-0.0, 1.25, -3.0, 8.0][index]
        member.title = f"Synthetic 東京 🐈 {index}"
    members[0].ref.source_id = "laptop-東京"
    members[1].ref.chat_id = 'chat-"\\\n'
    members[2].ref.turn_id = None
    return ClusterResult(
        run_id=source.run_id,
        unit=source.unit,
        text=source.text,
        clusters=[
            Cluster(
                id="group-2",
                label="Same label",
                keywords=["fruit"],
                unit_count=1,
                representative_units=[members[0].ref],
                signature="signature-2",
            ),
            Cluster(
                id="group-1",
                label="Same label",
                keywords=["sql"],
                unit_count=2,
                representative_units=[members[1].ref],
                signature="signature-1",
            ),
        ],
        ungrouped_count=1,
        membership=members,
        coverage=source.coverage,
        provenance=source.provenance,
        warnings=["Preserve the original warning."],
        projection=Projection(method="pca", seed=7),
    )


def generate() -> dict[str, object]:
    cases = []

    def add(
        name: str,
        result: ClusterResult,
        presentation: AnalysisPresentation | None = None,
        maximum: int = 2000,
        seed: int = 7,
    ) -> None:
        cases.append(
            {
                "name": name,
                "input": result.model_dump(mode="json"),
                "presentation": presentation.model_dump(mode="json")
                if presentation
                else None,
                "maximum": maximum,
                "seed": seed,
                "summary": result.table(presentation=presentation).model_dump(
                    mode="json"
                ),
                "map": result.map(
                    max_points=maximum, seed=seed, presentation=presentation
                ).model_dump(mode="json"),
                "groups": result.map(
                    max_points=maximum,
                    seed=seed,
                    presentation=presentation,
                    layout="groups",
                ).model_dump(mode="json"),
                "presented": result.with_presentation(presentation).model_dump(
                    mode="json"
                ),
            }
        )

    add("default-unicode-and-controls", base())
    hidden = AnalysisPresentation(
        show_ungrouped=False,
        labels=[
            DisplayLabel(signature="signature-1", label="Renamed 東京"),
            DisplayLabel(signature="signature-2", label="Renamed 東京"),
        ],
    )
    for maximum in (1, 2, 3, 4):
        add(f"hidden-noise-sample-{maximum}", base(), hidden, maximum)
    add("seed-maximum", base(), maximum=2, seed=2**32 - 1)
    stored = base().with_presentation(hidden)
    add("stored-summary-fallback", stored)
    add("explicit-overrides-stored", stored, AnalysisPresentation())
    top = base()
    top.provenance.presentation = hidden
    add("top-provenance-is-not-fallback", top)
    skipped = base()
    skipped.projection.fitted = False
    skipped.projection.reason = "insufficient_variation"
    add("unfitted-map-warning-only", skipped)
    empty = base()
    empty.membership = []
    empty.clusters = []
    empty.ungrouped_count = 0
    empty.projection.fitted = False
    add("empty", empty)
    noise = base()
    noise.clusters = []
    for member in noise.membership:
        member.cluster_id = None
    noise.ungrouped_count = len(noise.membership)
    add("only-noise", noise, hidden)
    tied = base()
    tied.membership[1].ref = tied.membership[0].ref.model_copy(deep=True)
    add("duplicate-reference-stable-sampling", tied, maximum=2)
    chat = base()
    chat.unit = "chat"
    chat.provenance.request.unit = "chat"
    add("chat-unit-label", chat)
    paths = {
        "cluster_result.py": Path(cluster_result.__file__),
        "result_common.py": Path(result_common.__file__),
        "source-fixture": Path(__file__).parents[1] / "goldens.json",
        "generator": Path(__file__),
    }
    return {
        "source_revision": "1286db86cc41d477ccaacf51261d49bcdb1d7720",
        "python": platform.python_version(),
        "packages": {name: version(name) for name in ("pydantic", "orjson")},
        "sha256": {
            name: hashlib.sha256(path.read_bytes()).hexdigest()
            for name, path in paths.items()
        },
        "cases": cases,
    }


if __name__ == "__main__":
    Path(__file__).with_name("goldens.json").write_bytes(
        orjson.dumps(generate(), option=orjson.OPT_INDENT_2) + b"\n"
    )
