"""Compile the clustering kernels once, in the runtime server's fork server.

Imported only as the last fork-server preload (see ``server.py``). Every
request's worker is forked from that process, so the Numba kernels UMAP compiles
on first use (over ten seconds) are compiled here once instead of in every
clustering request. The fit runs on made-up vectors with the reduction's own
settings, so the same specialisations are compiled.

This relies on Numba's fork-safe threading layer, which the server selects
before the fork server starts: GNU OpenMP's would be launched here and then
refuse to run in every forked worker.
"""

import numpy as np

from .analysis.manifold import reduce


def warm() -> None:
    vectors = np.random.default_rng(0).random((12, 8))
    for dimensions in (5, 2):
        reduce(vectors, dimensions, 42)


try:
    warm()
except Exception:
    # Only a head start: the fork server survives no other failure in a
    # preload than ImportError, and a worker compiles whatever is missing.
    pass
