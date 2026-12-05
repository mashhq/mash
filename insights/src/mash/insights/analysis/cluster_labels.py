"""Cluster keywords weighted against the other groups in the same selection."""

import numpy as np
from numpy.typing import NDArray

from ..errors import AnalyticsError
from .controls import AnalysisControls
from .fit_common import ranked_terms, vocabulary
from .models import PreparedUnit


def keywords(
    units: list[PreparedUnit], labels: NDArray[np.int64], controls: AnalysisControls
) -> dict[int, list[str]]:
    groups = sorted({int(label) for label in labels if label >= 0})
    contents = {
        group: [units[index].content for index in np.flatnonzero(labels == group)]
        for group in groups
    }
    if not groups:
        return {}
    try:
        matrix, words = vocabulary(["\n".join(contents[group]) for group in groups])
    except AnalyticsError as error:
        if error.code != "no_vocabulary":
            raise
        return {group: [] for group in groups}
    result = {}
    for row, group in enumerate(groups):
        scores = matrix[row].toarray().ravel()
        result[group] = [
            str(words[index])
            for index in ranked_terms(scores, words, contents[group], controls, limit=6)
        ]
    return result
