"""Synthetic observations of the original reflection period/history functions."""

from __future__ import annotations

import hashlib
import platform
import subprocess
from datetime import datetime
from importlib.metadata import version
from pathlib import Path

import orjson
from mash.insights.models import Chat, Dataset, Message, Source
from mash.insights.reflection import history
from mash.insights.reflection.models import Period
from mash.insights.reports.reflections import key

ROOT = Path(__file__).resolve().parents[5]
OUTPUT = Path(__file__).with_name("goldens.json")


def periods() -> list[dict]:
    cases = [
        ("utc", "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "UTC"),
        (
            "alias",
            "2026-11-01T00:00:00+07:00",
            "2026-12-01T00:00:00+07:00",
            "Asia/Saigon",
        ),
        (
            "alias-target",
            "2026-10-31T17:00:00Z",
            "2026-11-30T17:00:00Z",
            "Asia/Ho_Chi_Minh",
        ),
        (
            "dst",
            "2026-03-01T00:00:00+01:00",
            "2026-04-01T00:00:00+02:00",
            "Europe/Berlin",
        ),
        ("fall", "2026-10-24T00:30:00Z", "2026-10-26T00:30:00Z", "Europe/Berlin"),
        (
            "historical-seconds",
            "1900-01-01T00:00:00Z",
            "1900-01-02T00:00:00Z",
            "Europe/Paris",
        ),
        (
            "microseconds",
            "1969-12-31T23:59:59.999999Z",
            "1970-01-01T00:00:00.001001Z",
            "UTC",
        ),
        ("basic-week", "2026W441T010203,123456+010203.5", "2026W442T010203+01", "UTC"),
        ("leap-year", "2024-01-01T00:00:00Z", "2025-01-01T00:00:00Z", "UTC"),
        ("first-year", "0001-01-01T00:00:00Z", "0001-01-02T00:00:00Z", "UTC"),
        ("last-year", "9999-12-30T23:00:00Z", "9999-12-31T23:59:59.999999Z", "UTC"),
    ]
    result = []
    for name, start, end, zone in cases:
        period = Period(start=start, end=end, time_zone=zone)
        locals_ = []
        for milliseconds in [period.bounds_ms()[0], period.bounds_ms()[1] - 1]:
            local = datetime.fromtimestamp(milliseconds / 1000, period.zone)
            locals_.append(
                {
                    "milliseconds": milliseconds,
                    "fields": [
                        local.year,
                        local.month,
                        local.day,
                        local.hour,
                        local.minute,
                        local.second,
                        local.microsecond,
                    ],
                }
            )
        result.append(
            {
                "name": name,
                "period": period.model_dump(mode="json"),
                "identity": period.identity(),
                "bounds_ms": period.bounds_ms(),
                "locals": locals_,
                "keys": [
                    key(nodes, period) for nodes in [None, [], ["β", "alpha", "alpha"]]
                ],
            }
        )
    return result


def dataset() -> Dataset:
    sources = [
        Source(
            id=name,
            node=name,
            revision=1,
            record_revision="r",
            schema_version=53,
            coverage="complete",
        )
        for name in ["a", "b"]
    ]
    chats = [
        Chat(
            source_id=source.id,
            id=name,
            agent="codex",
            project_key="repo:α",
            project_name="Résumé",
        )
        for source in sources
        for name in ["chat", "assistant-only", "notice-only", "subagent"]
    ]
    for chat in chats:
        chat.is_subagent = chat.id == "subagent"
    messages = []
    for chat in chats:
        for ordinal, (role, content) in enumerate(
            [
                ("assistant", "Before prompt"),
                (
                    "user",
                    "[Request interrupted by user]\n"
                    if chat.id == "notice-only"
                    else "hello\u001cworld",
                ),
                ("assistant", "After prompt"),
            ]
        ):
            if chat.id == "assistant-only" and role == "user":
                continue
            messages.append(
                Message.model_validate(
                    {
                        "source_id": chat.source_id,
                        "chat_id": chat.id,
                        "id": f"{chat.id}-{ordinal}",
                        "ordinal": ordinal,
                        "role": role,
                        "content": content,
                        "created_at": 1_793_491_200_000 + ordinal,
                    }
                )
            )
    chat = chats[0]
    for ordinal, (content, created, extra) in enumerate(
        [
            ("raw tool envelope", 1_793_491_200_003, {"dialogue_text": ""}),
            ("raw structured", 1_793_491_200_004, {"dialogue_text": "masked dialogue"}),
            ("automated", 1_793_491_200_005, {"origin": "agent"}),
            ("undated", None, {}),
            ("outside", 0, {}),
        ],
        start=3,
    ):
        messages.append(
            Message.model_validate(
                {
                    "source_id": chat.source_id,
                    "chat_id": chat.id,
                    "id": f"extra-{ordinal}",
                    "ordinal": ordinal,
                    "role": "user",
                    "content": content,
                    "created_at": created,
                }
                | extra
            )
        )
    return Dataset(
        source_revision="r1",
        sources=sources,
        chats=chats,
        messages=list(reversed(messages)),
    )


def histories() -> list[dict]:
    data = dataset()
    period = Period(
        start="2026-11-01T00:00:00Z",
        end="2026-12-01T00:00:00Z",
        time_zone="Europe/Berlin",
    )
    result = []
    for exclude in [True, False]:
        selected = history.read(data, period, exclude_subagents=exclude)
        result.append(
            {
                "exclude_subagents": exclude,
                "dataset": data.model_dump(mode="json"),
                "period": period.model_dump(mode="json"),
                "fingerprint": selected.fingerprint(),
                "chats": sorted(selected.chats),
                "messages": [
                    list(key) + [message.content]
                    for key, message in sorted(selected.messages.items())
                ],
                "prompts": [
                    {
                        "key": [
                            prompt.message.source_id,
                            prompt.message.chat_id,
                            prompt.message.id,
                        ],
                        "text": prompt.text,
                        "local": prompt.local.isoformat(),
                    }
                    for prompt in selected.prompts
                ],
                "undated_messages": selected.undated_messages,
                "subagent_chats_excluded": selected.subagent_chats_excluded,
            }
        )
    return result


def main() -> None:
    paths = [
        ROOT / f"insights/src/mash/insights/{name}"
        for name in [
            "reflection/models.py",
            "reflection/history.py",
            "analysis/runtime_notices.py",
            "reports/reflections.py",
        ]
    ]
    result = {
        "source_revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip(),
        "python": platform.python_version(),
        "packages": {name: version(name) for name in ["pydantic", "orjson"]},
        "source_sha256": {
            str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in paths
        },
        "generator_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "periods": periods(),
        "histories": histories(),
    }
    OUTPUT.write_bytes(orjson.dumps(result, option=orjson.OPT_INDENT_2) + b"\n")
    print(
        f"{len(result['periods'])} period + {len(result['histories'])} history cases -> {OUTPUT}"
    )


if __name__ == "__main__":
    main()
