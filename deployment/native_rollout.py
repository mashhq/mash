"""Ansible's internal native rollout entry; no public CLI or node dependencies."""

import os
import sys
from pathlib import Path

from native.config import Config
from native.operations import Failure, Operations
from native.rollout import Rollout


def main() -> int:
    os.umask(0o077)
    if len(sys.argv) != 3 or sys.platform != "linux":
        print("native rollout requires CONFIG NEW_JOB on Linux", file=sys.stderr)
        return 2
    try:
        config = Config.read(Path(sys.argv[1]))
        operations = Operations(Path(sys.argv[2]))
        Rollout(config, operations).run()
    except (Failure, OSError, ValueError, TypeError) as error:
        print(f"Native rollout stopped: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
