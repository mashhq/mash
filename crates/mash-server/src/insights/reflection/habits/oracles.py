"""Observe original exact/near-repeat application facts on made-up prompts."""

from __future__ import annotations

import hashlib
from pathlib import Path

import orjson
from mash.insights.models import Chat, Dataset, Message, Source
from mash.insights.reflection import history, repeats, similar
from mash.insights.reflection.lineage import lineage
from mash.insights.reflection.models import Period

ROOT = Path(__file__).resolve().parents[6]
PERIOD = Period(
    start="2026-11-01T00:00:00Z", end="2026-12-01T00:00:00Z", time_zone="UTC"
)
EXACT = "Always validate synthetic invoices before the final commit"


def dataset(
    texts: list[list[str]], *, headless: bool = False, copied: bool = False
) -> Dataset:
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
    chats = []
    messages = []
    for chat_number, prompts in enumerate(texts):
        source = sources[chat_number % 2].id
        chat = f"chat-{chat_number // 2}"
        chats.append(
            Chat(
                source_id=source,
                id=chat,
                agent="codex",
                started="headless"
                if headless and chat_number == len(texts) - 1
                else "interactive",
            )
        )
        for ordinal, text in enumerate(prompts):
            messages.append(
                Message(
                    source_id=source,
                    chat_id=chat,
                    id=f"{chat}:message-{ordinal}",
                    ordinal=ordinal,
                    role="user",
                    content=text,
                    created_at=1_793_491_200_000
                    + (0 if copied else chat_number * 1000)
                    + ordinal,
                )
            )
    return Dataset(
        source_revision="synthetic",
        sources=sources,
        chats=chats,
        messages=list(reversed(messages)),
    )


def observe(name: str, data: Dataset) -> dict:
    selected = history.read(data, PERIOD)
    copied = lineage(selected.prompts)
    person = [
        p
        for p in selected.prompts
        if selected.chats[(p.message.source_id, p.message.chat_id)].started
        != "headless"
    ]
    return {
        "name": name,
        "dataset": data.model_dump(mode="json"),
        "repeated": [
            item.model_dump(mode="json")
            for item in repeats.repeated_instructions(person, copied)
        ],
        "similar": [
            item.model_dump(mode="json")
            for item in similar.similar_instructions(person, copied)
        ],
    }


def main() -> None:
    cases = [
        observe(
            "exact-case-spacing-first-reference",
            dataset(
                [
                    [EXACT, EXACT],
                    [EXACT.upper()],
                    ["  " + EXACT.replace(" ", "\t") + "  "],
                ]
            ),
        ),
        observe(
            "all-copies-one-lineage", dataset([[EXACT], [EXACT], [EXACT]], copied=True)
        ),
        observe(
            "headless-does-not-establish-habit",
            dataset([[EXACT], [EXACT], [EXACT]], headless=True),
        ),
        observe(
            "near-lines-and-most-frequent-wording",
            dataset(
                [
                    [EXACT],
                    ["Always validate synthetic invoices before committing changes"],
                    ["Validate synthetic invoices before final changes"],
                    ["Always validate synthetic invoices before committing changes"],
                ]
            ),
        ),
        observe(
            "links-paths-numbers",
            dataset(
                [
                    [
                        "Carefully check synthetic invoices in report123.csv before submission"
                    ],
                    [
                        "Carefully check synthetic invoices in C:\\work\\report999.csv before submission"
                    ],
                    [
                        "Carefully check synthetic invoices at https://example.test/345 before submission"
                    ],
                ]
            ),
        ),
        observe(
            "top-ten-and-eight-reference-caps",
            dataset(
                [
                    [
                        "\n".join(
                            f"Always validate synthetic invoice category {number} carefully"
                            for number in range(15)
                        )
                    ]
                    for _ in range(12)
                ]
            ),
        ),
        observe("empty", dataset([])),
    ]
    raw_lines = [
        EXACT + "\r\n" + EXACT.upper(),
        "  " + EXACT + "\u0085" + EXACT + "\u2028" + EXACT,
        "``` " + EXACT + "\n> " + EXACT + "\n$ " + EXACT + "\n~~~ " + EXACT,
        "tiny\n" + "long " * 100,
        "Check\u001fthese synthetic invoices carefully",
    ]
    word_lines = [
        EXACT,
        "Inspect C:\\work\\report.csv before synthetic invoice validation",
        "Inspect https://example.test/words before synthetic invoice validation",
        "Yes please continue the same next steps",
        "Customer’s résumé has123invoice file.name",
    ]
    paths = [
        ROOT / f"insights/src/mash/insights/reflection/{name}.py"
        for name in ["repeats", "similar", "lineage"]
    ]
    result = {
        "source_sha256": {
            str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in paths
        },
        "period": PERIOD.model_dump(mode="json"),
        "cases": cases,
        "lines": [
            [text, list(repeats.instruction_lines(text).items())] for text in raw_lines
        ],
        "words": [[text, sorted(similar.words(text))] for text in word_lines],
    }
    output = Path(__file__).with_name("goldens.json")
    output.write_bytes(orjson.dumps(result, option=orjson.OPT_INDENT_2) + b"\n")
    print(
        f"{len(cases)} complete repeat/near-repeat cases plus line/word boundaries -> {output}"
    )


if __name__ == "__main__":
    main()
