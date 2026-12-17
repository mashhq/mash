"""Freeze real CPython 3.12 text primitives without importing numerical packages."""

import ast

# This oracle intentionally runs inside dependency-free CPython 3.12.
import json
import platform
import re
import runpy
import struct
from datetime import datetime
from pathlib import Path

# CPython's actual private table is intentionally absent from typeshed.
from re._casefix import _EXTRA_CASES  # ty: ignore[import-not-found]


def definitions(path: Path, names: set[str]) -> dict:
    """Compile selected actual pure source definitions, not substitute functions."""
    module = ast.parse(path.read_text())
    selected: list[ast.stmt] = []
    for node in module.body:
        if (isinstance(node, ast.FunctionDef) and node.name in names) or (
            isinstance(node, ast.Assign)
            and any(
                isinstance(target, ast.Name) and target.id in names
                for target in node.targets
            )
        ):
            selected.append(node)
    namespace = {"re": re}
    # Execute only explicitly named definitions from this checkout's trusted source.
    exec(  # noqa: S102
        compile(ast.Module(body=selected, type_ignores=[]), str(path), "exec"),
        namespace,
    )
    return namespace


def main() -> None:
    assert platform.python_version().startswith("3.12.")
    here = Path(__file__).resolve().parent
    root = next(parent for parent in here.parents if (parent / "PILLARS.md").is_file())
    source = root / "insights/src/mash/insights/analysis"
    notices = runpy.run_path(str(source / "runtime_notices.py"))[
        "remove_runtime_notices"
    ]
    ack = definitions(
        source / "acknowledgements.py",
        {
            "WORDS",
            "ACKNOWLEDGEMENTS",
            "PHRASES",
            "LONGEST_PHRASE",
            "is_acknowledgement",
        },
    )["is_acknowledgement"]
    cleaning = definitions(source / "cleaning.py", {"PATHS", "phrase_pattern"})
    words = [
        "yes",
        "yeah",
        "yep",
        "yup",
        "okay",
        "ok",
        "thanks",
        "sure",
        "lgtm",
        "thank you",
        "sounds good",
        "looks good",
        "looks great",
        "go ahead",
        "go for it",
        "let s do it",
        "let s go",
        "do it",
        "makes sense",
        "got it",
        "okok",
        "okokok",
    ]
    texts = set(words + [word.upper() for word in words])
    texts.update(
        [
            "",
            "...",
            "go",
            "good",
            "yes, use PostgreSQL",
            "`yes`",
            "> yes",
            "yes()",
            '"yes"',
        ]
    )
    for point in range(128, 0x110000):
        ch = chr(point)
        folded = ch.casefold()
        if folded.isascii() and folded.isalpha():
            for word in words:
                if folded in word:
                    texts.add(word.replace(folded, ch))
    ack_cases = [{"text": text, "expected": ack(text)} for text in sorted(texts)]
    notice_cases = []
    bodies = [
        "<side-sessions-event>x</side-sessions-event>",
        "<side-sessions-event>\nbody\n</side-sessions-event>",
        "<side-sessions-event>unfinished",
        "inline <side-sessions-event>x</side-sessions-event>",
        "<side-sessions-event><side-sessions-event>x</side-sessions-event></side-sessions-event>",
        "<side-sessions-event>x</side-sessions-event> trailing",
        "[Request interrupted by user]",
        "[Request interrupted by user for tool use]",
    ]
    for body in bodies:
        for prefix in ("", " ", "   ", "    ", "> ", "```\n", "~~~xml\n"):
            for ending in (
                "",
                "\n",
                "\r\n",
                "\r",
                "\v",
                "\f",
                "\x1c",
                "\x85",
                "\u2028",
                "\u2029",
            ):
                text = prefix + body + ending
                output, count = notices(text)
                notice_cases.append({"text": text, "output": output, "count": count})
    phrase_cases = []
    for point, extras in _EXTRA_CASES.items():
        text = " ".join(chr(char) for char in (point, *extras))
        terms = [chr(point)]
        output, count = cleaning["phrase_pattern"](terms).subn(" ", text)
        phrase_cases.append(
            {"text": text, "terms": terms, "output": output, "count": count}
        )
    for text, terms in [
        ("Σ σ ς ΣΣ _σ σ_", ["σ"]),
        ("İ I i ı i̇", ["i"]),
        ("abc ab abc- ab+c abcde", ["ab", "abc", "ab+c"]),
        ("word\x1cword WORD", ["word"]),
        ("\u1c89 \u1c8a", ["\u1c89"]),
        ("a.b aXb [a]", ["a.b", "[a]"]),
    ]:
        output, count = cleaning["phrase_pattern"](terms).subn(" ", text)
        phrase_cases.append(
            {"text": text, "terms": terms, "output": output, "count": count}
        )
    path_cases = []
    for path in (
        "/tmp/file.txt",
        "./src/main.rs",
        "../src/main.rs",
        "~/file",
        "C:\\folder\\file.txt",
        "naïve/été.rs",
        "foo/bar.rs",
        "a/b/c.ext",
        "a/b",
        "/",
        "https://host/file.rs",
        "\u1c89/file.rs",
        "α/β.rs",
    ):
        for prefix in ("", " ", "a", ":", "/", "α", "_", "(", "\u1c89"):
            for suffix in ("", "\x1cafter", "\u2028after", "'after", ">after"):
                text = prefix + path + suffix
                output, count = cleaning["PATHS"].subn(" ", text)
                path_cases.append({"text": text, "output": output, "count": count})
    dates = [
        "20261217T123456Z",
        "2026W514T12:34+0102",
        "2026-W51T00Z",
        "2026-W51-4T12:34:56+01:02:03.123456",
        "20261217💡12Z",
        "1969-12-31T23:59:59.999999Z",
        "2026-12-17T12:34:56+00:00:00.5",
    ]
    for year in (1, 1000, 1900, 1969, 1970, 2025, 9999):
        for micro in (
            0,
            1,
            3988,
            6979,
            8973,
            10967,
            11964,
            19940,
            15625,
            123456,
            999999,
        ):
            dates.append(f"{year:04}-01-01T00:00:00.{micro:06}+00:00")
    # Freeze IEEE bits: serde_json's default float parser is not an oracle for
    # CPython rounding (e.g 3.9880000000000004 must not become3.988).
    date_cases = [
        {
            "text": text,
            "milliseconds_bits": struct.unpack(
                "<Q", struct.pack("<d", datetime.fromisoformat(text).timestamp() * 1000)
            )[0],
        }
        for text in dates
    ]
    result = {
        "python": platform.python_version(),
        "source_revision": "07cf5ebd8d2170710e2a4b23dd865e1bd72ab4e8",
        "acknowledgements": ack_cases,
        "notices": notice_cases,
        "phrases": phrase_cases,
        "paths": path_cases,
        "dates": date_cases,
    }
    here.joinpath("primitive_goldens.json").write_text(
        json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    )


if __name__ == "__main__":
    main()
