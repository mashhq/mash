"""FingerprintMemo: store facts follow the stamp, never the clock."""

from pathlib import Path

from mash.connectors.common import FingerprintMemo, WireStamp


def _stamp(fingerprint: str) -> WireStamp:
    return WireStamp(size_bytes=1, modified_ns=1, fingerprint=fingerprint)


def test_hit_only_under_the_same_fingerprint(tmp_path: Path):
    memo: FingerprintMemo[str] = FingerprintMemo()
    path = tmp_path / "store.db"
    assert memo.get(path, _stamp("a")) is None
    memo.put(path, _stamp("a"), "session-1")
    assert memo.get(path, _stamp("a")) == "session-1"
    # A changed store fingerprints differently and misses.
    assert memo.get(path, _stamp("b")) is None
    # Another path with the same fingerprint is a different store.
    assert memo.get(tmp_path / "other.db", _stamp("a")) is None


def test_fingerprintless_stamps_are_never_cached(tmp_path: Path):
    memo: FingerprintMemo[str] = FingerprintMemo()
    path = tmp_path / "plain.jsonl"
    memo.put(path, _stamp(""), "unused")
    assert memo.get(path, _stamp("")) is None


def test_the_cache_clears_rather_than_grow_past_its_limit(tmp_path: Path):
    memo: FingerprintMemo[int] = FingerprintMemo(limit=2)
    path = tmp_path / "store.db"
    memo.put(path, _stamp("a"), 1)
    memo.put(path, _stamp("b"), 2)
    memo.put(path, _stamp("c"), 3)
    assert memo.get(path, _stamp("a")) is None
    assert memo.get(path, _stamp("c")) == 3
