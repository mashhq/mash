"""Tier A live-shape regression fixtures for the codex-store reader (F2).

The F2 diagnosis (factory ``orgkit/run-1/ragabond-f2-diagnosis-2026-12-26.md``)
found a real Codex reread aborting on three store shapes Tier A lacked:
single messages over the SDK's old 4 MiB per-message cap, a thread past
65,537 messages, and a thread past the SDK's old 100k serve cap. These
tests stage those shapes with ``parity.live_shapes`` and drive the real
reader through the parity harness's tolerant driver, asserting every
thread reads clean and complete — the big messages are expected to PASS,
not to be rejected more gracefully.
"""

from __future__ import annotations

import base64
import sys

import pytest

from mash.connectors.codex_store_normalize import _normalize_item

from parity.driver import run_reader
from parity.live_shapes import (
    BIG_DIFF_BYTES,
    BIG_OUTPUT_BYTES,
    EXPECTED_MESSAGES,
    SMALL_DIFF_BYTES,
    THREAD_BIG_DIFF,
    THREAD_BIG_OUTPUT,
    THREAD_MANY_65K,
    THREAD_MANY_100K,
    THREAD_SMALL_DIFF,
    stage_live_shapes,
)

MIB = 1024 * 1024


@pytest.fixture(scope="module")
def live_run(tmp_path_factory: pytest.TempPathFactory):
    root = stage_live_shapes(tmp_path_factory.mktemp("codex-store-live"))
    argv = [sys.executable, "-m", "mash.connectors.codex_store"]
    run = run_reader(argv, [root])
    assert run.transport_error is None
    assert run.scan.failure is None
    assert run.scan.complete is True
    reads = {}
    for read in run.reads:
        assert read.chat is not None
        reads[read.chat["id"]] = read
    return reads


def _contents(read) -> list[str]:
    return [row["content"] for row in read.rows]


def test_every_live_thread_reads_complete(live_run) -> None:
    assert set(live_run) == set(EXPECTED_MESSAGES)
    for thread, expected in EXPECTED_MESSAGES.items():
        read = live_run[thread]
        assert read.failure is None, thread
        assert read.outcome == "complete", thread
        assert len(read.rows) == expected, thread


def test_big_file_change_message_reads_clean(live_run) -> None:
    contents = _contents(live_run[THREAD_BIG_DIFF])
    big = [text for text in contents if len(text) > 4 * MIB]
    assert len(big) == 1
    assert len(big[0]) >= BIG_DIFF_BYTES
    assert "x" * 1000 in big[0]


def test_big_command_output_message_reads_clean(live_run) -> None:
    contents = _contents(live_run[THREAD_BIG_OUTPUT])
    big = [text for text in contents if len(text) > 4 * MIB]
    assert len(big) == 1
    assert len(big[0]) >= BIG_OUTPUT_BYTES
    assert "x" * 1000 in big[0]


def test_just_over_the_old_cap_reads_clean(live_run) -> None:
    contents = _contents(live_run[THREAD_SMALL_DIFF])
    assert len(contents) == 1
    assert len(contents[0]) >= SMALL_DIFF_BYTES > 4 * MIB


def test_thread_past_the_old_staging_cutoff_is_complete(live_run) -> None:
    read = live_run[THREAD_MANY_65K]
    assert read.outcome == "complete"
    assert len(read.rows) == EXPECTED_MESSAGES[THREAD_MANY_65K]


def test_thread_past_the_old_serve_cap_is_complete(live_run) -> None:
    read = live_run[THREAD_MANY_100K]
    assert read.outcome == "complete"
    assert len(read.rows) == EXPECTED_MESSAGES[THREAD_MANY_100K]


def test_six_exact_4mib_data_urls_match_rust_attachment_accounting() -> None:
    """Six exact 4 MiB images, charged as ``Source::Base64`` capacities.

    Base64 of 4 MiB is 5,592,408 bytes. Six of those, plus the ``image`` and
    ``image/png`` labels Rust stores on the source, are the message builder's
    spill charge. The exported text stays the ``[Image]`` markers: inlining
    the base64 is 33,554,448 bytes, 16 past the 32 MiB connector frame, and
    Rust still emits the markers after spilling.
    """

    payload = base64.b64encode(b"\0" * (4 * MIB)).decode()
    assert len(payload) == 5_592_408
    url = f"data:image/png;base64,{payload}"
    text = _normalize_item(
        {
            "id": "images",
            "type": "userMessage",
            "content": [{"type": "image", "url": url} for _ in range(6)],
        }
    )
    assert text is not None
    assert text.canonical == "\n".join(["[Image]"] * 6)
    assert payload not in text.canonical
    per_source = len("image") + len("image/png") + len(payload)
    assert text.attachment_retained == 6 * per_source
    assert 6 * len(payload) == 32 * MIB + 16
