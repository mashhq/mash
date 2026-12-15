#!/usr/bin/env python3
"""Planted ground truth for topics, in the manner of Clio's synthetic
check: invented chats whose topic phrases come from known subtopics of
known areas, grouped by the real pipeline, and recovery measured per level.

    plant   write DIR/phrases.json: chats, each about one planted subtopic,
            with two to four topic phrases worded as the annotator words
            them (now and then one from a neighbouring subtopic of the same
            area), and a fifth of the chats held out to arrive later
    score   read DIR/assignments.json, the topics the pipeline gave each
            phrase (written by mash-server's ignored test
            `topics::evaluation`), and write DIR/topic-report.json: per
            level, purity (the share of phrases in a topic whose most common
            planted label is theirs) and recall (per planted label, the share
            of its phrases in the one topic holding most of them), against
            subtopics and areas; and for the held-out chats, how many of their
            phrases joined a topic without a rebuild and how many of those
            joined one of their own subtopic, for all of them and for the
            wordings the grouped chats never used

Nothing here calls a model or reads a credential.
"""

from __future__ import annotations

import argparse
import json
import random
from collections import Counter, defaultdict
from collections.abc import Sequence
from pathlib import Path

# Each area's subtopics, each with phrases worded as the annotator words
# topic phrases: two to six words, specific, noun-phrase style.
AREAS: dict[str, dict[str, tuple[str, ...]]] = {
    "search": {
        "ranking": (
            "search ranking fusion weights",
            "reciprocal rank fusion tuning",
            "BM25 versus dense ranking",
            "reranker score calibration",
            "search result ordering",
            "hybrid search ranking",
            "cross-encoder reranking pass",
            "ranking quality regression",
            "relevance scoring changes",
            "search ranking evaluation",
        ),
        "qdrant": (
            "Qdrant collection schema",
            "Qdrant payload indexes",
            "vector collection migration",
            "Qdrant gRPC publication",
            "HNSW index parameters",
            "Qdrant snapshot restore",
            "vector store collection settings",
            "Qdrant point upserts",
            "dense vector collection",
            "Qdrant filter indexes",
        ),
        "embeddings": (
            "embedding model loading",
            "MiniLM embedding batches",
            "Core ML embedding engine",
            "remote embedding worker",
            "DirectML embedding fallback",
            "embedding vector cache",
            "sentence embedding throughput",
            "ONNX embedding inference",
            "embedding recipe versioning",
            "GPU embedding worker",
        ),
        "query": (
            "search query parsing",
            "query intent detection",
            "phrase query matching",
            "search filter syntax",
            "query tokenizer for search",
            "typo tolerant search queries",
            "prefix search on words",
            "query expansion for search",
            "search query language",
            "literal search verification",
        ),
    },
    "dashboard": {
        "sidebar": (
            "dashboard sidebar icons",
            "sidebar navigation layout",
            "collapsible sidebar menu",
            "sidebar active item state",
            "navigation rail redesign",
            "sidebar section ordering",
            "sidebar width on phones",
            "sidebar icon weights",
            "dashboard navigation menu",
            "sidebar keyboard focus",
        ),
        "charts": (
            "insights chart colours",
            "bar chart axis labels",
            "chart tooltip formatting",
            "time series chart rendering",
            "chart legend placement",
            "stacked bar chart",
            "chart colour palette",
            "line chart for activity",
            "chart hint validation",
            "sparkline in report cards",
        ),
        "settings": (
            "dashboard settings page",
            "settings form validation",
            "settings toggle switches",
            "time zone setting field",
            "settings page layout",
            "assistant model setting",
            "settings revision conflicts",
            "memory capture setting",
            "settings save button",
            "settings page copy",
        ),
        "transcript": (
            "chat transcript rendering",
            "transcript scroll position",
            "message bubbles in transcript",
            "transcript tool call folding",
            "live transcript updates",
            "transcript code block styling",
            "transcript markdown sanitizer",
            "long transcript performance",
            "transcript chapter headings",
            "transcript copy button",
        ),
    },
    "database": {
        "migrations": (
            "PostgreSQL schema migration",
            "SQLx migration numbering",
            "migration renumbering on rebase",
            "schema upgrade in one transaction",
            "migration lock timeout",
            "database migration guard",
            "upgrade test for schema",
            "released migration immutability",
            "schema version fencing",
            "migration checksum mismatch",
        ),
        "views": (
            "analytics view definitions",
            "security barrier views",
            "scoped analytical views",
            "view column append only",
            "tombstone filtering in views",
            "coverage view fields",
            "logical views for analytics",
            "authorized scope function",
            "view grants for reader role",
            "analytics view upgrade",
        ),
        "performance": (
            "slow analytics query plan",
            "hash join for sessions",
            "statement timeout tuning",
            "PostgreSQL index for messages",
            "query planner estimates",
            "nested loop slowdown",
            "explain analyze profiling",
            "database disk stalls",
            "vacuum and bloat",
            "connection pool sizing",
        ),
        "export": (
            "history export format",
            "portable import of history",
            "export round trip test",
            "archive import validation",
            "export file versioning",
            "import of earlier exports",
            "export excludes credentials",
            "backup and restore of history",
            "export compression",
            "import conflict handling",
        ),
    },
    "release": {
        "ci": (
            "GitHub Actions CI pipeline",
            "merge queue required checks",
            "CI cache for Rust builds",
            "flaky CI job retries",
            "CI workflow for Windows",
            "CI runner disk space",
            "CI matrix for platforms",
            "nextest in CI",
            "CI timeout on tests",
            "pre-push hook checks",
        ),
        "packaging": (
            "macOS app notarization",
            "Windows installer signing",
            "release asset packaging",
            "service bundle tarball",
            "Homebrew formula update",
            "Linux package build",
            "container image publishing",
            "release binary stamping",
            "desktop app bundle",
            "code signing certificates",
        ),
        "deploy": (
            "fleet deployment playbook",
            "Ansible deploy preflight",
            "rolling deploy to nodes",
            "deploy rollback plan",
            "dev fleet redeploy",
            "deploy readiness checks",
            "systemd service restart",
            "deploy of dashboard binary",
            "fleet inventory targets",
            "deploy logs review",
        ),
        "changelog": (
            "release notes drafting",
            "changelog entries",
            "version bump for release",
            "release checklist steps",
            "cargo release configuration",
            "semantic versioning policy",
            "release tag creation",
            "upgrade notes for users",
            "release announcement text",
            "changelog formatting",
        ),
    },
    "agents": {
        "mcp": (
            "MCP server tools",
            "MCP tool descriptions",
            "rmcp stdio server",
            "MCP reconnect after upgrade",
            "MCP tool schema validation",
            "MCP search tool output",
            "MCP mutation serialization",
            "MCP help text",
            "MCP server startup time",
            "MCP tool annotations",
        ),
        "plugins": (
            "Claude Code plugin skills",
            "plugin marketplace entry",
            "session start hook",
            "plugin skill descriptions",
            "plugin hooks for indexing",
            "Codex plugin install",
            "plugin version metadata",
            "skill triggering rules",
            "plugin command files",
            "hook timeout handling",
        ),
        "providers": (
            "Codex session parsing",
            "Cursor history adapter",
            "OpenCode database reader",
            "Copilot chat history",
            "Antigravity session format",
            "provider adapter enum",
            "Claude Code JSONL parsing",
            "provider timestamp handling",
            "subagent session detection",
            "provider message roles",
        ),
        "memory": (
            "memory record review queue",
            "saved decision records",
            "memory recall ranking",
            "memory evidence citations",
            "conflicting memory records",
            "memory capture from sessions",
            "memory record withdrawal",
            "project scoped memories",
            "memory record revisions",
            "memory staleness checks",
        ),
    },
    "infra": {
        "native": (
            "native service owner process",
            "pinned PostgreSQL download",
            "native Qdrant binary",
            "service crash loop limit",
            "native runtime on macOS",
            "child process supervision",
            "SHA-256 verified downloads",
            "native service ports",
            "service start progress",
            "native service logs",
        ),
        "compose": (
            "Docker Compose stack",
            "Compose memory limits",
            "Podman compose support",
            "Compose volume layout",
            "container health checks",
            "Compose environment file",
            "container networks internal",
            "Compose image pinning",
            "Compose on Windows",
            "container restart policy",
        ),
        "tailscale": (
            "Tailscale remote dashboard",
            "tailnet sign in",
            "private address binding",
            "remote access over tailnet",
            "Tailscale serve setup",
            "dashboard behind sign in",
            "tailnet host checks",
            "remote dashboard tokens",
            "Tailscale certificate",
            "phone access over tailnet",
        ),
        "secrets": (
            "Infisical secret fetching",
            "API key environment variables",
            "credential masking in output",
            "service token rotation",
            "secret files permissions",
            "key never in configuration",
            "machine credential storage",
            "token redaction in logs",
            "secret store identity",
            "credential prompts removal",
        ),
    },
}


def plant(chats: int, seed: int) -> list[dict[str, object]]:
    """`chats` chats, each about one subtopic, with two to four of its
    phrases and now and then one of another subtopic in its area; a fifth
    are held out."""
    chosen = random.Random(seed)
    labels = [(area, sub) for area, subs in AREAS.items() for sub in subs]
    planted: list[dict[str, object]] = []
    for number in range(chats):
        area, subtopic = labels[chosen.randrange(len(labels))]
        held_out = chosen.random() < 0.2
        # Chats grouped first never use a subtopic's last two phrases, so
        # held-out chats bring wordings the topics have not seen.
        wordings = AREAS[area][subtopic] if held_out else AREAS[area][subtopic][:-2]
        phrases = chosen.sample(wordings, chosen.randint(2, 4))
        if chosen.random() < 0.2:
            others = [sub for sub in AREAS[area] if sub != subtopic]
            other = others[chosen.randrange(len(others))]
            phrases.append(chosen.choice(AREAS[area][other][:-2]))
        planted.append(
            {
                "chat_id": f"planted-{number:04d}",
                "area": area,
                "subtopic": f"{area}/{subtopic}",
                "phrases": phrases,
                "held_out": held_out,
            }
        )
    return planted


def labels(planted: Sequence[dict[str, object]]) -> dict[str, tuple[str, str]]:
    """Each phrase's planted subtopic and area, by the phrase: a phrase
    belongs to the subtopic whose list holds it, whichever chat named it."""
    by_phrase: dict[str, tuple[str, str]] = {}
    for area, subtopics in AREAS.items():
        for subtopic, phrases in subtopics.items():
            for phrase in phrases:
                by_phrase[phrase] = (f"{area}/{subtopic}", area)
    return by_phrase


def purity_recall(pairs: Sequence[tuple[str, str]]) -> dict[str, float | int]:
    """For (topic, label) pairs: purity, recall and how many topics and
    labels there were."""
    by_topic: dict[str, Counter[str]] = defaultdict(Counter)
    by_label: dict[str, Counter[str]] = defaultdict(Counter)
    for topic, label in pairs:
        by_topic[topic][label] += 1
        by_label[label][topic] += 1
    total = len(pairs)
    if total == 0:
        return {"topics": 0, "labels": 0, "purity": 0.0, "recall": 0.0}
    purity = sum(max(counts.values()) for counts in by_topic.values()) / total
    recall = sum(
        max(counts.values()) / sum(counts.values()) for counts in by_label.values()
    ) / len(by_label)
    return {
        "topics": len(by_topic),
        "labels": len(by_label),
        "purity": round(purity, 4),
        "recall": round(recall, 4),
    }


def score(
    planted: Sequence[dict[str, object]], assigned: dict[str, object]
) -> dict[str, object]:
    """Recovery per level against subtopics and areas, and joining."""
    truth = labels(planted)
    rows = list(assigned["phrases"])  # type: ignore[call-overload]
    levels = sorted({int(level) for row in rows for level in row["path"]})
    report: dict[str, object] = {"phrases": len(rows), "levels": {}}
    for level in levels:
        pairs_sub, pairs_area = [], []
        for row in rows:
            topic = row["path"].get(str(level))
            if topic is None:
                continue
            subtopic, area = truth[row["phrase"]]
            pairs_sub.append((topic, subtopic))
            pairs_area.append((topic, area))
        report["levels"][str(level)] = {  # type: ignore[index]
            "subtopics": purity_recall(pairs_sub),
            "areas": purity_recall(pairs_area),
        }
    held = list(assigned.get("held_out", []))  # type: ignore[call-overload]
    majority: dict[str, Counter[str]] = defaultdict(Counter)
    for row in rows:
        base = row["path"].get("0")
        if base is not None:
            majority[base][truth[row["phrase"]][0]] += 1
    seen = {row["phrase"] for row in rows}
    report["joining"] = {
        "all": joining(held, majority, truth),
        "new_wordings": joining(
            [row for row in held if row["phrase"] not in seen], majority, truth
        ),
    }
    return report


def joining(
    held: Sequence[dict[str, object]],
    majority: dict[str, Counter[str]],
    truth: dict[str, tuple[str, str]],
) -> dict[str, object]:
    """How many held-out phrases joined a base topic, and how many of those
    joined one whose most common planted subtopic is theirs."""
    joined = [row for row in held if row.get("joined")]
    right = sum(
        1
        for row in joined
        if majority[str(row["joined"])]
        and majority[str(row["joined"])].most_common(1)[0][0]
        == truth[str(row["phrase"])][0]
    )
    return {
        "phrases": len(held),
        "joined": len(joined),
        "join_rate": round(len(joined) / len(held), 4) if held else None,
        "joined_to_own_subtopic": round(right / len(joined), 4) if joined else None,
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("command", choices=["plant", "score"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--chats", type=int, default=400)
    parser.add_argument("--seed", type=int, default=374)
    arguments = parser.parse_args(argv)
    out: Path = arguments.out
    out.mkdir(parents=True, exist_ok=True)
    if arguments.command == "plant":
        planted = plant(arguments.chats, arguments.seed)
        (out / "phrases.json").write_text(
            json.dumps(planted, indent=1) + "\n", encoding="utf-8"
        )
        print(f"{len(planted)} planted chats in {out / 'phrases.json'}")
        return 0
    planted = json.loads((out / "phrases.json").read_text(encoding="utf-8"))
    assigned = json.loads((out / "assignments.json").read_text(encoding="utf-8"))
    report = score(planted, assigned)
    (out / "topic-report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
