"""Dispatch ``python -m mash.connectors <name>`` to a registered connector.

The Python counterpart of the Rust reader binary's provider argument:
one entry point, every registered connector behind it.
"""

from __future__ import annotations

import sys

from mash.connectors.registry import load


def main() -> None:
    specs = load()
    if len(sys.argv) != 2 or sys.argv[1] not in specs:
        names = ", ".join(sorted(specs))
        raise SystemExit(f"usage: python -m mash.connectors <name> (one of: {names})")
    specs[sys.argv[1]].load_main()()


if __name__ == "__main__":
    main()
