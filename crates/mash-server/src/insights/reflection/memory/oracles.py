"""Genuine original memory facts on bounded synthetic service rows only.

No cache/service/model calls. UUID, clock and mathematical substitutes are not
needed: original facts, fingerprint, names, project_name, stands and rank are
pure domain operations. The existing pinned environment stays read-only.
"""

from __future__ import annotations

import copy
import hashlib
import platform
from dataclasses import dataclass
from datetime import datetime
from importlib.metadata import version
from pathlib import Path
from zoneinfo import ZoneInfo

import orjson
from mash.insights.reflection import memory
from mash.insights.reflection.memory import (
    MemoryLink,
    MemoryRead,
    MemoryRow,
    MemoryRows,
)
from mash.insights.reflection.models import Period


@dataclass
class Case:
    name: str
    rows: MemoryRows | None
    period: Period


PERIOD = Period(
    start="2026-11-01T00:00:00-04:00",
    end="2026-12-01T00:00:00-05:00",
    time_zone="America/New_York",
)


def at(day: int, hour: int = 0) -> int:
    return int(
        datetime(2026, 11, day, hour, tzinfo=ZoneInfo(PERIOD.time_zone)).timestamp()
        * 1000
    )


def row(name: str, saved: int | None = None, **fields: object) -> MemoryRow:
    return MemoryRow.model_validate(
        {
            "source_id": "s-laptop",
            "node": "laptop",
            "id": name,
            "revision": 1,
            "kind": "decision",
            "body": f"Statement of {name}.",
            "state": "accepted",
            "review": "established",
            "project": "https://github.com/acme/billing-api.git",
            "agent": "claude-code",
            "first_saved_at": at(3, 17) if saved is None else saved,
            "evidence": {
                "chat_id": "billing",
                "message_id": "billing-m0",
                "quote": "Round invoices half-even",
            },
        }
        | fields
    )


def link(new: str, old: str, when: int, source: str = "s-laptop") -> MemoryLink:
    return MemoryLink(source_id=source, record_id=new, target_id=old, linked_at=when)


def read(name: str, asked: int, agents: list[str], **fields: object) -> MemoryRead:
    return MemoryRead(
        record=row(name, at(1) - 86400000 * 5, **fields), asked=asked, agents=agents
    )


def cases() -> list[Case]:
    old = at(1) - 86400000 * 5
    original = MemoryRows(
        records=[
            row("old-deploy", old, state="superseded", body="Deploy from release."),
            row("new-deploy", at(18, 9), body="Deploy from main."),
            row("rounding"),
            row("tabs", at(5, 9), kind="preference", project=None, evidence=None),
            row("weekly", old, state="withdrawn", ended_at=at(25, 9)),
            row("december", at(30, 23) + 86400000 * 3),
        ],
        links=[link("new-deploy", "old-deploy", at(18, 9))],
    )
    out = [
        Case("unknown_rows", None, PERIOD),
        Case("known_empty_unknown_reads", MemoryRows(records=[], links=[]), PERIOD),
        Case(
            "known_empty_quiet_reads",
            MemoryRows(records=[], links=[], reads=[]),
            PERIOD,
        ),
        Case("original_settled", original, PERIOD),
    ]
    asked = [
        read("pnpm", 5, ["codex", "claude-code", "codex"]),
        read("plan", 14, ["claude-code"]),
        read("tokens", 9, ["codex-mcp-client"], evidence=None),
        read("deploys", 3, ["claude-code"]),
        read("alpha", 5, []),
    ]
    out.append(
        Case(
            "original_ranked_reads",
            MemoryRows(records=[row("rounding")], links=[], reads=asked),
            PERIOD,
        )
    )
    out.append(
        Case(
            "reads_do_not_change_revision",
            original.model_copy(update={"reads": asked}),
            PERIOD,
        )
    )
    before = MemoryRows(
        records=[row("retries", review="candidate"), row("briefly", state="active")],
        links=[],
    )
    out.append(Case("candidate_and_active_stand", before, PERIOD))
    after = before.model_copy(deep=True)
    after.records[0].review = "established"
    after.records[1].state, after.records[1].ended_at = "withdrawn", at(20, 9)
    out.append(Case("review_changes_state_and_revision", after, PERIOD))
    long = row("unicode", body="🙂界e\u0301" * 100, project="C:\\work\\mash.git\\")
    assert long.evidence is not None
    long.evidence.quote = "é\n🙂" * 200
    out.append(
        Case(
            "unicode_codepoint_truncation", MemoryRows(records=[long], links=[]), PERIOD
        )
    )
    ranks = MemoryRows(
        records=[
            row("withdrawn-first", at(1), state="withdrawn"),
            row("standing-no-cite", at(2), evidence=None),
            row("standing-cite", at(3), state="stale", review="candidate"),
            row("later-cite", at(4), state=None),
            row("superseded", at(5), state="superseded"),
        ],
        links=[],
    )
    out.append(Case("standing_then_evidence_then_earliest", ranks, PERIOD))
    labels = MemoryRows(
        records=[
            row(
                "p1",
                project="https://one/repo.git",
                project_key="one",
                project_name="Same",
            ),
            row(
                "p2",
                project="https://two/repo.git",
                project_key="two",
                project_name="Same",
            ),
            row("global", project=None, project_name="Same"),
            row("empty-key", project="", project_key="", project_name=""),
            row(
                "last-label",
                project="https://one/repo.git",
                project_key="one",
                project_name="Same",
            ),
        ],
        links=[],
    )
    out.append(Case("project_key_disambiguation_and_empty_values", labels, PERIOD))
    scoped = MemoryRows(
        records=[
            row("old", old),
            row("new", at(8)),
            row("old", old, source_id="s-other", body="Other source"),
            row("withdrawn", old, state="withdrawn", ended_at=at(10)),
        ],
        links=[
            link("new", "old", at(8)),
            link("new", "missing", at(9)),
            link("new", "old", at(9), "s-other"),
            link("new", "withdrawn", at(10)),
            link("new", "old", at(1) - 1),
            link("new", "old", PERIOD.bounds_ms()[1]),
        ],
    )
    out.append(Case("source_qualified_links_and_withdrawn_target", scoped, PERIOD))
    tied = MemoryRows(
        records=[row("old-a", old), row("old-b", old), row("new")],
        links=[
            link("new", "old-b", at(10)),
            link("new", "old-a", at(10)),
            link("new", "old-b", at(10)),
        ],
    )
    out.append(Case("link_ties_and_duplicates_stay_stable", tied, PERIOD))
    duplicate = MemoryRows(
        records=[row("same", body="First"), row("same", body="Last"), row("new")],
        links=[link("new", "same", at(10))],
    )
    out.append(Case("last_lookup_does_not_deduplicate_saved", duplicate, PERIOD))
    start, end = PERIOD.bounds_ms()
    edges = MemoryRows(
        records=[
            row("before", start - 1),
            row("start", start),
            row("last", end - 1),
            row("end", end),
            row("ended-start", old, state="withdrawn", ended_at=start),
            row("ended-end", old, state="withdrawn", ended_at=end),
        ],
        links=[],
    )
    out.append(Case("inclusive_start_exclusive_end", edges, PERIOD))
    dst = MemoryRows(
        records=[row("fall-before", 1793511000123), row("fall-after", 1793514600987)],
        links=[],
    )
    out.append(Case("dst_local_second_precision", dst, PERIOD))
    cap = MemoryRows(
        records=[
            row(f"p{i}", project=f"https://example/project-{i}.git") for i in range(10)
        ],
        links=[],
        reads=[],
    )
    for i in range(7):
        cap.records += [
            row(f"old-{i}", old, state="superseded"),
            row(f"new-{i}", at(10 + i)),
            row(f"ended-{i}", old, state="withdrawn", ended_at=at(20 + i)),
        ]
        cap.links.append(link(f"new-{i}", f"old-{i}", at(10 + i)))
    cap.reads = [read(f"read-{i}", i + 1, ["z", "a", "z"]) for i in range(5)]
    out.append(Case("display_caps_keep_full_totals", cap, PERIOD))
    reversed_rows = copy.deepcopy(original)
    reversed_rows.records.reverse()
    reversed_rows.links.reverse()
    out.append(Case("unique_input_permutation_fingerprint", reversed_rows, PERIOD))
    masked = MemoryRows(
        records=[row("masked", body="Deploy with [masked] token.")],
        links=[],
        reads=[read("read", 2, ["codex"], body="Already [masked]")],
    )
    out.append(Case("masked_input_remains_masked", masked, PERIOD))
    epoch = Period(
        start="1969-12-31T23:59:59Z", end="1970-01-01T00:00:01Z", time_zone="UTC"
    )
    out.append(
        Case(
            "negative_epoch_millisecond",
            MemoryRows(records=[row("negative", -1), row("zero", 0)], links=[]),
            epoch,
        )
    )
    historic = Period(
        start="1899-12-31T00:00:00Z",
        end="1900-01-02T00:00:00Z",
        time_zone="Asia/Kolkata",
    )
    out.append(
        Case(
            "historical_offset_seconds",
            MemoryRows(records=[row("historic", -2208988800000)], links=[]),
            historic,
        )
    )
    return out


def main() -> None:
    captured = []
    for case in cases():
        rows = case.rows
        expected = memory.facts(rows, case.period)
        captured.append(
            {
                "name": case.name,
                "period": case.period.model_dump(mode="json"),
                "rows": rows.model_dump(mode="json") if rows is not None else None,
                "expected": expected.model_dump(mode="json")
                if expected is not None
                else None,
                "fingerprint": rows.fingerprint() if rows is not None else None,
                "names": sorted(rows.names()) if rows is not None else [],
                "stands": [memory.stands(row) for row in rows.records]
                if rows is not None
                else [],
                "ranks": [memory.rank(row) for row in rows.records]
                if rows is not None
                else [],
            }
        )
    projects = [
        None,
        "",
        "/",
        "\\",
        ".git",
        "https://example/repo.git/",
        "C:\\work\\Repo.git\\",
        "repo.GIT",
        "🙂/café.git",
        "ssh://git@host/one.git.git",
    ]
    source = Path(memory.__file__)
    document = {
        "python": platform.python_version(),
        "pydantic": version("pydantic"),
        "source_sha256": {
            str(path): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in [source, Path(__file__)]
        },
        "project_names": [
            {"value": p, "expected": memory.project_name(p)} for p in projects
        ],
        "cases": captured,
    }
    output = Path(__file__).with_name("goldens.json")
    output.write_bytes(orjson.dumps(document, option=orjson.OPT_INDENT_2) + b"\n")
    print(
        f"Captured {len(captured)} actual memory cases and "
        f"{len(projects)} project-name boundaries: {output}"
    )


if __name__ == "__main__":
    main()
