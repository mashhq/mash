"""Antigravity model attribution against metadata.rs.

``ModelAttribution::observed`` rejects ``<synthetic>`` before the
generator enum is considered, so a synthetic recorded name falls
through to ``antigravity:model:N`` instead of being charged as the
observed model.
"""

from types import SimpleNamespace
from typing import cast

from mash.connectors.antigravity_parts import _model
from mash.connectors.antigravity_steps import _StepMetadata


def _metadata(
    chat: str | None, name: str | None, generator: int
) -> _StepMetadata:
    return cast(
        "_StepMetadata",
        SimpleNamespace(
            chat_model_name=chat,
            model_name=name,
            generator_model=generator,
            requested=None,
        ),
    )


def test_synthetic_model_falls_back_to_the_generator() -> None:
    observed, requested = _model(_metadata("<synthetic>", "", 123))
    assert observed == "antigravity:model:123"
    assert requested is None

    # A real second name still wins over the generator; only the
    # synthetic one is absent.
    observed, _requested = _model(_metadata("<synthetic>", "provider-model", 123))
    assert observed == "provider-model"

    # No positive generator enum, and no usable name, stays unattributed.
    observed, _requested = _model(_metadata("<synthetic>", "<synthetic>", 0))
    assert observed is None
