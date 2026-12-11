"""The topic icons a writeup may hold, and the check that each is one of them.

The list is fixed: ``crates/mash-model/src/topic_icons.json`` is its one
source, shared with Mash's own types and the dashboard's glyphs, and
``tests/test_reflection_icons.py`` keeps these names equal to it. It only
grows. A writer picks an icon for each topic, strength, habit, friction item
and its fix, repeat, question and the time pattern; an item without one is
drawn with a fallback, and a name outside the list is refused like a citation
the period lacks. A saved writeup is not checked again when it is read, so
one holding a name a newer Mash added still reads.
"""

from __future__ import annotations

from .writeup_models import ReflectionWriteup

ICONS: tuple[str, ...] = (
    "database",
    "hard-drives",
    "table",
    "cloud-arrow-up",
    "archive",
    "lock",
    "key",
    "shield-check",
    "rocket",
    "git-branch",
    "git-commit",
    "terminal-window",
    "bell",
    "flag",
    "arrows-clockwise",
    "wrench",
    "paint-brush",
    "layout",
    "device-mobile",
    "chart-bar",
    "sliders-horizontal",
    "test-tube",
    "bug",
    "check-circle",
    "lightning",
    "gauge",
    "heartbeat",
    "magnifying-glass",
    "funnel",
    "book-open",
    "pencil-simple",
    "chat-text",
    "users",
    "handshake",
    "list-checks",
    "question",
    "credit-card",
    "receipt",
    "clock",
    "calendar-blank",
    "hourglass",
    "moon",
    "globe",
    "plugs-connected",
    "package",
    "code",
    "broom",
    "envelope-simple",
    "dots-three-circle",
)
_LISTED = frozenset(ICONS)


def problems(writeup: ReflectionWriteup) -> list[str]:
    """Every icon that is not of the list, as ``field: problem`` lines."""
    held: list[tuple[str, str | None]] = [
        *((f"topics[{i}].icon", item.icon) for i, item in enumerate(writeup.topics)),
        *(
            (f"observations[{i}].icon", item.icon)
            for i, item in enumerate(writeup.observations)
        ),
        *(
            (f"projects[{p}].tendencies[{i}].icon", item.icon)
            for p, project in enumerate(writeup.projects)
            for i, item in enumerate(project.tendencies)
        ),
    ]
    for i, friction in enumerate(writeup.frictions):
        held.append((f"frictions[{i}].icon", friction.icon))
        held.append((f"frictions[{i}].fix.icon", friction.fix.icon))
    held.extend(
        (f"automations[{i}].icon", item.icon)
        for i, item in enumerate(writeup.automations)
    )
    held.extend(
        (f"questions[{i}].icon", item.icon) for i, item in enumerate(writeup.questions)
    )
    held.append(("time_pattern_icon", writeup.time_pattern_icon))
    found = [
        f"{field}: is not a topic icon; use one of: {', '.join(ICONS)}."
        for field, icon in held
        if icon is not None and icon not in _LISTED
    ]
    if writeup.time_pattern is None and writeup.time_pattern_icon is not None:
        found.append("time_pattern_icon: must be null without time_pattern.")
    return found
