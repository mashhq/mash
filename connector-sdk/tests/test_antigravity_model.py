"""Antigravity model attribution against ``metadata.rs``.

``ModelAttribution::observed`` drops ``<synthetic>``. The Rust reader then
uses the other recorded name, or the positive generator enum. Charging
``<synthetic>`` itself as the observed model is the gap.
"""

from __future__ import annotations

from mash.connectors.antigravity_parts import _model


class _Meta:
    def __init__(
        self,
        chat: str | None,
        model: str | None,
        generator: int,
        requested: tuple[str, int] | None = None,
    ) -> None:
        self.chat_model_name = chat
        self.model_name = model
        self.generator_model = generator
        self.requested = requested


def test_synthetic_chat_model_falls_back_to_the_generator() -> None:
    observed, requested = _model(_Meta("<synthetic>", "<synthetic>", 7, ("alias", 4)))
    assert observed == "antigravity:model:7"
    assert requested == "antigravity:alias:4"


def test_synthetic_chat_model_keeps_a_real_provider_name() -> None:
    observed, requested = _model(_Meta("<synthetic>", "provider-model", 123))
    assert observed == "provider-model"
    assert requested is None


def test_recorded_name_wins_over_the_generator() -> None:
    observed, _requested = _model(_Meta("gemini-test", None, 7))
    assert observed == "gemini-test"
