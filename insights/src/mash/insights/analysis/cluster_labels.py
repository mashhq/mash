"""Cluster keywords weighted against the other groups in the same selection."""

import numpy as np
from numpy.typing import NDArray

from ..errors import AnalyticsError
from .cleaning import display_mask
from .controls import AnalysisControls
from .fit_common import vocabulary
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
        allowed = display_mask(list(words), contents[group], controls)
        result[group] = [
            str(words[index])
            for index in np.argsort(-scores, kind="stable")
            if scores[index] > 0 and allowed[index]
        ][:6]
    return result
