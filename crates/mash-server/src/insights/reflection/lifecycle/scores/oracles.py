"""Capture real paid-score lifecycle calls on synthetic data, with only time fixed."""

from __future__ import annotations

import hashlib
import sys
import tempfile
from pathlib import Path
from unittest import mock

import orjson
from mash.insights.errors import AnalyticsError
from mash.insights.reflection import context, history, service
from mash.insights.reflection.models import MessageRef
from mash.insights.reflection.writeup_models import (
    PromptScore,
    Pushback,
    ReflectionRequest,
)
from mash.insights.reports.reflections import ReflectionStore
from pydantic import BaseModel
from test_reflection import PERIOD, november, writeup

FIRST = "2026-12-17T00:00:00+00:00"
LATER = "2026-12-17T01:00:00+00:00"


def score(name: str, *, source: str = "source", value: float = 0.9) -> PromptScore:
    return PromptScore(
        ref=MessageRef(source_id=source, chat_id="chat", message_id=name),
        score=value,
        input="synthetic-input",
    )


def pushback(values: list[PromptScore], **changes: object) -> Pushback:
    return Pushback.model_validate(
        {
            "service": "typesafe",
            "model": "synthetic-model",
            "scorer": "synthetic-scorer",
            "threshold": 0.5,
            "input_tokens": 575,
            "scores": values,
            **changes,
        }
    )


def wire(value: BaseModel) -> object:
    return value.model_dump(mode="json", exclude_none=True)


def raw(store: ReflectionStore) -> bytes:
    return store._scores_path(None, PERIOD).read_bytes()


def record(name: str, earlier: Pushback | None, incoming: Pushback) -> dict:
    return {
        "name": name,
        "earlier": None if earlier is None else wire(earlier),
        "incoming": wire(incoming),
        "expected": wire(service.join(earlier, incoming)),
    }


def phase(name: str, incoming: Pushback, *, corrupt: bool = False) -> dict:
    built = november()
    request = ReflectionRequest(
        operation="reflection",
        dataset=built.dataset(),
        period=PERIOD,
        pushback=incoming,
    )
    with (
        tempfile.TemporaryDirectory() as directory,
        mock.patch.object(service, "now", return_value=FIRST),
    ):
        store = ReflectionStore(Path(directory))
        if corrupt:
            store._scores_path(None, PERIOD).write_bytes(b"not-json")
        held = service.kept_scores(store, None, request)
        assert held[0] is not None
        first = raw(store)
        read_request = request.model_copy(update={"pushback": None})
        read = service.kept_scores(store, None, read_request)
        assert read[0] is not None
        after_read = raw(store)
        actual_history = history.read(request.dataset, PERIOD)
        with mock.patch.object(service, "now", return_value=LATER):
            settled = service.settled(
                store, None, request, (held[0], held[1]), actual_history
            )
        after_settle = raw(store)
        return {
            "name": name,
            "dataset": request.dataset.model_dump(mode="json"),
            "period": PERIOD.model_dump(mode="json"),
            "incoming": wire(incoming),
            "corrupt": corrupt,
            "held": wire(held[0]),
            "digest": held[1],
            "first": first.decode(),
            "read": wire(read[0]),
            "read_digest": read[1],
            "after_read": after_read.decode(),
            "settled": wire(settled[0]),
            "settled_digest": settled[1],
            "after_settle": after_settle.decode(),
        }


def capture() -> dict:
    old = pushback([score("a"), score("b"), score("a", value=0.1)])
    joins = [
        record("no-earlier", None, pushback([score("c")])),
        record("same-scorer-new-last", old, pushback([score("b", value=0.1)])),
        record("other-source-same-id", old, pushback([score("a", source="other")])),
        record("duplicate-new", old, pushback([score("a"), score("a", value=0.1)])),
        record("different-scorer", old, pushback([score("c")], scorer="new-scorer")),
        record("skipped-keeps-earlier", old, pushback([], skipped="too_many_prompts")),
        record(
            "same-scorer-new-metadata",
            old,
            pushback([], model="different-model", threshold=0.8),
        ),
    ]
    boundary_old = pushback([score(f"old-{index}") for index in range(12_000)])
    boundary_new = pushback([score("new"), score("old-0")])
    boundary = service.join(boundary_old, boundary_new)
    boundary_raw = orjson.dumps(wire(boundary))
    built = november()
    found = context.scorable(history.read(built.dataset(), PERIOD))
    real = [PromptScore(ref=item.ref, input=item.input, score=0.9) for item in found]
    legacy = [item.model_copy(update={"input": None}) for item in real]
    mismatched = [item.model_copy(update={"input": "changed-input"}) for item in real]
    phases = [
        phase("unchanged", pushback(real)),
        phase("legacy-gains-input", pushback(legacy)),
        phase("changed-input-drops", pushback(mismatched)),
        phase("departed-prompt-drops", pushback([*real, score("departed")])),
        phase("corrupt-replaced-only-with-incoming", pushback(real), corrupt=True),
    ]
    with (
        tempfile.TemporaryDirectory() as directory,
        mock.patch.object(service, "now", return_value=FIRST),
    ):
        bad_writer = writeup(generated_by={"via": "agent", "agent": "codex"})
        request = ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            pushback=pushback(real),
            writeup=bad_writer,
        )
        try:
            service.execute(request, Path(directory))
        except AnalyticsError as error:
            late_error = error.code
        else:
            raise AssertionError("the original must reject an agent writeup")
        failed_raw = raw(ReflectionStore(Path(directory))).decode()
    source_paths = [
        "reflection/service.py",
        "reflection/friction.py",
        "reflection/context.py",
        "reflection/writeup_models.py",
        "reports/reflections.py",
    ]
    package = Path(service.__file__).resolve().parents[1]
    return {
        "source_hashes": {
            name: hashlib.sha256((package / name).read_bytes()).hexdigest()
            for name in source_paths
        },
        "joins": joins,
        "boundary": {
            "count": len(boundary.scores),
            "sha256": hashlib.sha256(boundary_raw).hexdigest(),
        },
        "phases": phases,
        "late_failure": {"error": late_error, "paid_file": failed_raw},
    }


if __name__ == "__main__":
    Path(sys.argv[1]).write_bytes(
        orjson.dumps(capture(), option=orjson.OPT_INDENT_2) + b"\n"
    )
