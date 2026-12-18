"""Exact CPython 3.12 math.fsum bits for finite nonnegative phase support."""

import json
import math
import platform
import struct
from pathlib import Path


def bits(value: float) -> int:
    return struct.unpack(">Q", struct.pack(">d", value))[0]


def generate() -> dict[str, object]:
    inputs = [
        [],
        [-0.0],
        [1e-16, 1.0, 1e16],
        [1e16, 1.0, 1e-16],
        [0.1] * 1000,
        [math.ulp(0.0)] * 1000,
        [1.0, 2**-53, 2**-54],
        [1.0, 2**-53],
        [2**-1022, math.ulp(0.0), math.ulp(0.0)],
        [float.fromhex("0x1.fffffffffffffp+1023"), 1.0],
        [float.fromhex("0x1.fffffffffffffp+1023")] * 2,
        [2.0**power for power in range(-1074, 1024, 7)],
    ]
    cases = []
    for values in inputs:
        try:
            expected = bits(math.fsum(values))
        except OverflowError:
            expected = None
        cases.append(
            {"input_bits": [bits(value) for value in values], "output_bits": expected}
        )
    return {"python": platform.python_version(), "cases": cases}


if __name__ == "__main__":
    Path(__file__).with_name("fsum_goldens.json").write_text(
        json.dumps(generate(), indent=2) + "\n"
    )
