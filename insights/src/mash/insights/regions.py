"""Native Vega membership packing shared with the dashboard renderer."""

from __future__ import annotations

import math
from importlib.resources import files
from typing import TYPE_CHECKING, cast

import orjson

from .errors import AnalyticsError
from .models import ChartSpec

if TYPE_CHECKING:
    from .result import QueryResult


def validate_regions(result: QueryResult, specification: ChartSpec) -> None:
    assert specification.y is not None
    if (
        specification.type != "scatter"
        or specification.color is None
        or specification.facet is not None
    ):
        raise AnalyticsError(
            "invalid_chart", "Regions require a scatter chart, color and no facet."
        )
    names = [column.name for column in result.columns]
    color_index = names.index(specification.color)
    groups = {orjson.dumps(row[color_index]) for row in result.rows}
    if len(result.rows) > 10_000 or len(groups) > 51:
        raise AnalyticsError(
            "invalid_chart", "Regions support at most 10000 points and 51 groups."
        )
    if any(name.startswith("__mash_") for name in names):
        raise AnalyticsError("invalid_chart", "Regions reserve __mash_ fields.")
    coordinates = (names.index(specification.x), names.index(specification.y))
    if any(
        isinstance(value, bool)
        or not isinstance(value, (int, float))
        or not math.isfinite(value)
        for row in result.rows
        for value in (row[coordinates[0]], row[coordinates[1]])
    ):
        raise AnalyticsError(
            "invalid_chart", "Region coordinates must be finite numbers."
        )


def region_spec(result: QueryResult, specification: ChartSpec) -> dict:
    """Keep measured rows intact and add an independent membership hierarchy.

    Only the groups are packed, each sized by its members, with stable group
    keys; members are placed inside their group from their own coordinates.
    The neutral strip always reserves the same space, keeping assigned groups
    stable when it is hidden.
    """
    assert specification.y is not None
    names = [column.name for column in result.columns]
    rows = [
        {**dict(zip(names, row, strict=True)), "__mash_row": index}
        for index, row in enumerate(result.rows)
    ]
    members: list[dict] = []
    ungrouped: list[dict] = []
    groups: dict[str, dict] = {}
    for row in rows:
        group = row[cast(str, specification.color)]
        # JSON encoding keeps null, strings, booleans and numeric SQL groups distinct.
        group_key = "group:" + orjson.dumps(group).decode()
        label = str(row.get("label", group)) if group is not None else "Ungrouped"
        leaf = {
            **row,
            "__mash_key": f"row:{row['__mash_row']:05d}",
            "__mash_parent": group_key if group is not None else "root",
            "__mash_group": group,
            "__mash_label": label,
            "__mash_semantic_x": row[specification.x],
            "__mash_semantic_y": row[specification.y],
        }
        if group is None:
            ungrouped.append(leaf)
        else:
            groups[group_key] = {
                "__mash_key": group_key,
                "__mash_parent": "root",
                "__mash_group": group,
                "__mash_label": label,
                "__mash_size": groups.get(group_key, {}).get("__mash_size", 0) + 1,
            }
            members.append(leaf)
    hierarchy: list[dict] = [{"__mash_key": "root", "__mash_parent": None}]
    hierarchy.extend(groups[key] for key in sorted(groups))
    output = orjson.loads(
        files(__package__).joinpath("cluster_regions.json").read_bytes()
    )
    datasets = {entry["name"]: entry for entry in output["data"]}
    datasets["rows"]["values"] = rows
    datasets["hierarchy"]["values"] = hierarchy
    datasets["members"]["values"] = members
    datasets["ungrouped"]["values"] = ungrouped
    output["scales"][0]["domain"] = specification.color_domain or [
        groups[key]["__mash_group"] for key in sorted(groups)
    ]
    output["usermeta"]["mash.insights"] = result.provenance.model_dump(mode="json")
    output["usermeta"]["mash.color"] = specification.color
    output["usermeta"]["mash.x"] = specification.x
    output["usermeta"]["mash.y"] = specification.y
    output["title"] = {
        "text": specification.title or "Related chats",
        "subtitle": "Position shows group membership.",
        "subtitleColor": "#aaa69e",
        "subtitleFontSize": 12,
        "subtitlePadding": 9,
    }
    return output
