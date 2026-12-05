import os
import shlex

import pytest

from mash.insights import AnalyticsError, Limits, connect


@pytest.mark.skipif(os.name == "nt", reason="Fixture executable uses a POSIX shell")
def test_real_source_process_with_space_in_executable(result_fixture, tmp_path):
    result = result_fixture([("n", "BIGINT")], [[2]])
    payload = tmp_path / "result.json"
    payload.write_text(result.model_dump_json())
    executable = tmp_path / "fake mash"
    executable.write_text(
        '#!/bin/sh\n[ "$1" = "--config" ] && [ "$3" = "query" ] && '
        '[ "$4" = "--insights-request" ] || exit 7\n'
        f"cat {shlex.quote(str(payload))}\n"
    )
    executable.chmod(0o700)
    with connect(
        executable=str(executable), config=tmp_path / "config file"
    ) as session:
        assert session.sql("SELECT count(*) AS n FROM chats").rows == [[2]]


@pytest.mark.skipif(os.name == "nt", reason="Fixture executable uses a POSIX shell")
def test_bounded_service_output(tmp_path):
    executable = tmp_path / "fake-mash"
    executable.write_text("#!/bin/sh\nhead -c 2048 /dev/zero\n")
    executable.chmod(0o700)
    with pytest.raises(AnalyticsError) as error:
        connect(executable=str(executable)).sql(
            "SELECT 1", limits=Limits(max_bytes=1024)
        )
    assert error.value.code == "result_too_large"


def test_missing_source_executable(tmp_path):
    with pytest.raises(AnalyticsError) as error:
        connect(executable=str(tmp_path / "nonexistent")).sql("SELECT 1")
    assert error.value.code == "source_unavailable"
