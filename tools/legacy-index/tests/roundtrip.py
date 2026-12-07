"""Independent canonical row comparison after actual PostgreSQL import/export."""

import io
import sqlite3
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory

import blake3
import orjson
import zstandard


def normalized(value: object) -> object:
    # Serde's default/skip rules can omit absent optional fields and empty tools.
    # Keep false and zero, which have canonical meaning.
    if isinstance(value, dict):
        return {
            key: item if key == "input" else normalized(item)
            for key, item in value.items()
            if item is not None
            and (key == "input" or (item != [] and item != {}))
            and not (key == "context" and item == {"kind": "linear"})
        }
    if isinstance(value, list):
        return [normalized(item) for item in value]
    return value


@contextmanager
def archive_lines(path: Path):
    with path.open("rb") as file:
        if path.suffix == ".zst":
            with zstandard.ZstdDecompressor().stream_reader(file) as stream:
                yield io.BufferedReader(stream)
        else:
            yield file


def compare(original: Path, restored: Path) -> dict[str, int]:
    # Store only row digests and multiplicities on disk, keeping real corpora
    # bounded in memory. BLAKE3 compares normalized bytes independently of order.
    with TemporaryDirectory(prefix="parity-", dir=original.parent) as directory:
        with sqlite3.connect(Path(directory) / "rows.sqlite3") as database:
            database.execute("PRAGMA journal_mode=OFF")
            database.execute("PRAGMA cache_size=-8192")
            database.execute(
                "CREATE TABLE rows(kind TEXT,digest BLOB,balance INTEGER,"
                "PRIMARY KEY(kind,digest)) WITHOUT ROWID"
            )
            counts: dict[str, int] = {}
            headers = []
            for path, increment in [(original, 1), (restored, -1)]:
                with archive_lines(path) as file:
                    headers.append(orjson.loads(next(file)))
                    for line in file:
                        row = orjson.loads(line)
                        kind = row["type"]
                        if kind == "end":
                            continue
                        encoded = orjson.dumps(normalized(row), option=orjson.OPT_SORT_KEYS)
                        digest = blake3.blake3(encoded).digest()
                        database.execute(
                            "INSERT INTO rows VALUES(?,?,?) ON CONFLICT(kind,digest) "
                            "DO UPDATE SET balance=balance+excluded.balance",
                            (kind, digest, increment),
                        )
                        if increment == 1:
                            counts[kind] = counts.get(kind, 0) + 1
            source, target = headers
            assert source["record_owner"] == target["record_owner"]
            assert source["record_revision"] == target["record_revision"]
            assert source["source_instance"] != target["source_instance"]
            source_coverage = source.get("coverage") or {}
            target_coverage = target.get("coverage") or {}
            assert {key: value for key, value in source_coverage.items() if key != "revision"} == {
                key: value for key, value in target_coverage.items() if key != "revision"
            }
            mismatch = database.execute(
                "SELECT kind,count(*) FROM rows WHERE balance<>0 GROUP BY kind"
            ).fetchall()
            assert not mismatch, mismatch
            return counts
