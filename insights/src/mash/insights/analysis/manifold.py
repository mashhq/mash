"""Seeded semantic reduction with explicit recipes and bounded worker usage."""

from importlib.metadata import version

import numpy as np
from numpy.typing import NDArray


def reduce(
    vectors: NDArray[np.float64], dimensions: int, seed: int
) -> tuple[NDArray[np.float64], str]:
    from umap import UMAP

    neighbors = min(15, len(vectors) - 1)
    coordinates = UMAP(
        n_components=dimensions,
        n_neighbors=neighbors,
        min_dist=0.0,
        metric="cosine",
        random_state=seed,
        n_jobs=1,
        init="random",
        compatibility_layout=True,
    ).fit_transform(vectors)
    recipe = (
        f"umap-{version('umap-learn')};dimensions={dimensions};metric=cosine;"
        f"neighbors={neighbors};min_dist=0;init=random;seed={seed};"
        "n_jobs=1;compatibility_layout=true"
    )
    return coordinates, recipe
