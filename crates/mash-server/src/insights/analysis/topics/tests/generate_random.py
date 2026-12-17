"""Freeze integer and cached-normal streams with the pinned NumPy2.5.5 interpreter.

Argument: output random.json. Stdlib JSON avoids adding an oracle dependency.
"""

import json
import sys
from pathlib import Path

import numpy as np

assert sys.version_info[:2] == (3, 12)
assert np.__version__ == "2.5.5"

streams = []
for seed in (0, 42, 4_294_967_295):
    rng = np.random.RandomState(seed)
    integers = rng.randint(0, 4_294_967_296, size=1300, dtype=np.uint32).tolist()
    rng = np.random.RandomState(seed)
    streams.append({
        "seed": seed, "integers": integers, "normals": rng.normal(size=1301).tolist()
    })

Path(sys.argv[1]).write_text(json.dumps(streams, separators=(",", ":"), allow_nan=False) + "\n")
