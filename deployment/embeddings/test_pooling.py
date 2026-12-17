"""Numerical cloud recipe checks using synthetic tokens and ONNX outputs."""

import numpy as np
import pytest
from tokenizers import Tokenizer, models, pre_tokenizers

from contract import DIMENSIONS
from service import BATCH_SIZE, embed


class Session:
    def __init__(self) -> None:
        self.batches: list[int] = []

    def run(self, output_names: None, input_feed: dict[str, np.ndarray]) -> list[np.ndarray]:
        tokens = input_feed["input_ids"]
        self.batches.append(len(tokens))
        outputs = np.zeros((*tokens.shape, DIMENSIONS), dtype=np.float32)
        # Padding deliberately has nonzero output; the mask must exclude it.
        outputs[:, :, 0] = tokens
        outputs[:, :, 1] = 1
        return [outputs]


def test_masked_mean_normalized_f16_vectors_preserve_input_order_and_batch_bound() -> None:
    tokenizer = Tokenizer(
        models.WordLevel({"[PAD]": 0, "[UNK]": 1, "a": 2, "b": 4}, unk_token="[UNK]")
    )
    # tokenizers' stub omits these writable properties' setters.
    tokenizer.pre_tokenizer = pre_tokenizers.WhitespaceSplit()  # ty: ignore[invalid-assignment]
    tokenizer.enable_padding(pad_id=0, pad_token="[PAD]")
    texts = ["a", "a b"] * BATCH_SIZE + ["b"]
    session = Session()
    vectors = embed(session, tokenizer, texts)
    assert session.batches == [BATCH_SIZE, BATCH_SIZE, 1]
    decoded = np.frombuffer(b"".join(vectors), dtype="<f2").reshape(len(texts), DIMENSIONS)
    for row, mean in zip(decoded, [2, 3] * BATCH_SIZE + [4], strict=True):
        expected = np.zeros(DIMENSIONS, dtype=np.float32)
        expected[:2] = [mean, 1]
        expected /= np.linalg.norm(expected)
        np.testing.assert_allclose(row, expected, atol=0.0005)


@pytest.mark.parametrize(
    "output",
    [
        np.zeros((1, 1, DIMENSIONS - 1), dtype=np.float32),
        np.full((1, 1, DIMENSIONS), float("nan"), dtype=np.float32),
    ],
)
def test_malformed_model_vectors_are_refused(output: np.ndarray) -> None:
    tokenizer = Tokenizer(models.WordLevel({"a": 1, "[UNK]": 0}, unk_token="[UNK]"))

    class Invalid:
        def run(self, output_names: None, input_feed: dict[str, np.ndarray]) -> list[np.ndarray]:
            return [output]

    with pytest.raises(ValueError, match="invalid model output"):
        embed(Invalid(), tokenizer, ["a"])
