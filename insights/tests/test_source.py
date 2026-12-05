import os
import shlex

import pytest

from mash.insights import AnalyticsError, connect, source


@pytest.mark.skipif(os.name == "nt", reason="Fixture executable uses a POSIX shell")
def test_real_source_process_with_space_in_executable(snapshot, tmp_path):
    snapshot.loaded_tables = ["sources", "chats"]
    snapshot.messages = []
    snapshot.turns = []
    snapshot.memories = []
    snapshot.evidence = []
    payload = tmp_path / "snapshot.json"
    payload.write_text(snapshot.model_dump_json())
    executable = tmp_path / "fake mash"
    executable.write_text(
        '#!/bin/sh\n[ "$1" = "--config" ] && [ "$3" = "--db" ] && '
        '[ "$4" = "custom silver.sqlite3" ] && [ "$5" = "query" ] && '
        '[ "$6" = "--analytics-plan" ] && [ "$7" = "--shared" ] || exit 7\n'
        f"cat {shlex.quote(str(payload))}\n"
    )
    executable.chmod(0o700)
    with connect(
        executable=str(executable),
        config=tmp_path / "config file",
        database="custom silver.sqlite3",
        shared=True,
    ) as session:
        assert session.sql("SELECT count(*) AS n FROM chats").rows == [[2]]


@pytest.mark.skipif(os.name == "nt", reason="Fixture executable uses a POSIX shell")
def test_bounded_source_output(monkeypatch, tmp_path):
    executable = tmp_path / "fake-mash"
    executable.write_text("#!/bin/sh\nprintf '12345678901234567890'\n")
    executable.chmod(0o700)
    monkeypatch.setattr(source, "MAX_SOURCE_BYTES", 10)
    with pytest.raises(AnalyticsError) as error:
        with connect(executable=str(executable)) as session:
            session.sql("SELECT 1")
    assert error.value.code == "source_too_large"


def test_missing_source_executable(tmp_path):
    with pytest.raises(AnalyticsError) as error:
        with connect(executable=str(tmp_path / "nonexistent")) as session:
            session.sql("SELECT 1")
    assert error.value.code == "source_unavailable"
