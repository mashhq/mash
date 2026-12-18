"""Capture real reflection files and scoped identities using synthetic history."""

from __future__ import annotations

import hashlib
import platform
import tempfile
from pathlib import Path
from unittest.mock import patch

import orjson
from mash.insights.reflection import service
from mash.insights.reflection.models import Period
from mash.insights.reflection.writeup_models import ReflectionRequest
from mash.insights.reports.document_scope import Scope
from mash.insights.reports.reflections import ReflectionStore, forget
from test_reflection import PERIOD, november, writeup
from test_reflection_cache import judged


def main() -> None:
    built = november()
    _, scores = judged(built)
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        with patch.object(service, "now", return_value="2026-12-01T12:00:00+00:00"):
            service.execute(
                ReflectionRequest(
                    operation="reflection",
                    dataset=built.dataset(),
                    period=PERIOD,
                    writeup=writeup(),
                    fingerprint="synthetic-history-fingerprint",
                    pushback=scores,
                ),
                root,
            )
        directory = root / "reflections"
        initial = {
            path.name: path.read_text() for path in sorted(directory.glob("*.json"))
        }
        equivalent = Period(
            start="2026-11-01T04:00:00Z",
            end="2026-12-01T05:00:00.000+00:00",
            time_zone=PERIOD.time_zone,
        )
        selections: list[tuple[str, list[str] | None, Scope | None, Period]] = [
            ("monthly", None, None, PERIOD),
            ("empty-machines", [], None, PERIOD),
            ("duplicate-machines", ["b", "a", "a"], None, PERIOD),
            ("default-scope", None, Scope(), PERIOD),
            ("machines-only", ["a", "b"], Scope(nodes=["b", "a"]), PERIOD),
            ("projects", None, Scope(projects=["b", "a", "a"]), PERIOD),
            ("exporters", None, Scope(exporters=["custom"]), PERIOD),
            ("agents", None, Scope(agents=["codex"]), PERIOD),
            ("sources", None, Scope(sources=["s-laptop"]), PERIOD),
            ("topics", None, Scope(topics=["topic"]), PERIOD),
            ("subjects", None, Scope(subjects=["subject"]), PERIOD),
            ("subagents", None, Scope(exclude_subagents=False), PERIOD),
            ("equivalent-instants", None, None, equivalent),
            ("unicode", None, Scope(projects=["🍵", "café", "a"]), PERIOD),
        ]
        keys = [
            {
                "name": name,
                "nodes": nodes,
                "scope": scope.model_dump(mode="json") if scope else None,
                "period": period.model_dump(mode="json"),
                "key": ReflectionStore(root, scope)._path(nodes, period).stem,
            }
            for name, nodes, scope, period in selections
        ]
        store = ReflectionStore(root)
        kept = store.scores(None, PERIOD)
        assert kept is not None
        first_digest = kept.digest
        store.delete(None, PERIOD)
        after_delete = sorted(path.name for path in directory.glob("*.json"))
        for name, raw in initial.items():
            (directory / name).write_text(raw)
        (directory / ".report-interrupted").write_text("synthetic interrupted text")
        removed = forget(root, {"billing"})
        after_forget = {
            path.name: path.read_text() for path in sorted(directory.glob("*.json"))
        }
        kept_after = store.scores(None, PERIOD)
        assert kept_after is not None
        sources = [
            Path(service.__file__),
            Path(__file__),
            Path(service.__file__).parent.parent / "reports/reflections.py",
            Path(service.__file__).parent.parent / "reports/document_scope.py",
            Path(service.__file__).parent.parent / "reports/store.py",
        ]
        captured = {
            "python": platform.python_version(),
            "source_sha256": {
                str(path): hashlib.sha256(path.read_bytes()).hexdigest()
                for path in sources
            },
            "period": PERIOD.model_dump(mode="json"),
            "initial": initial,
            "keys": keys,
            "scores_digest": first_digest,
            "after_delete": after_delete,
            "forgotten_chat": "billing",
            "forgotten_count": removed,
            "after_forget": after_forget,
            "after_forget_digest": kept_after.digest,
        }
        output = Path(__file__).with_name("goldens.json")
        output.write_bytes(orjson.dumps(captured, option=orjson.OPT_INDENT_2) + b"\n")
        print(f"Captured three real files, {len(keys)} identities, delete and forget.")


if __name__ == "__main__":
    main()
