"""Run fleet probe acceptance against a dedicated, disposable Mash service."""

from __future__ import annotations

import argparse
import subprocess
import tempfile
from pathlib import Path

from smoke_service import TOKEN, environment, running


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    arguments = parser.parse_args()
    if not arguments.command:
        parser.error("a fleet test command is required")
    binary = arguments.binary.resolve()
    with tempfile.TemporaryDirectory(prefix="fleet-probe-") as temporary:
        with running(binary, Path(temporary)) as service:
            subprocess.run(
                arguments.command,
                check=True,
                env={
                    **environment(),
                    "MASH_TEST_CLI_BINARY": str(binary),
                    "MASH_TEST_FLEET_URL": service.address,
                    "MASH_TEST_FLEET_GROUP": service.group,
                    "MASH_TEST_FLEET_NODE": "machine",
                    "MASH_TEST_FLEET_TOKEN": TOKEN,
                },
            )


if __name__ == "__main__":
    main()
