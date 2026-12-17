"""Boundary regressions without downloads or billable GPU work."""

import json
import struct
from pathlib import Path

import numpy as np
import pytest
import zstandard
from tokenizers import Tokenizer, models, pre_tokenizers, processors

from contract import (
    MAX_DOCUMENT_BYTES,
    MAX_DOCUMENTS,
    MAX_QUERY_BYTES,
    RECIPE,
    REQUEST_ID_BYTES,
    REVISION,
    ContractError,
    decode_batch,
    decompress_request,
    encode_reply,
)
from scoring import BATCH_SIZE, load_tokenizer, score

REQUEST_ID = b"a" * REQUEST_ID_BYTES


@pytest.mark.parametrize("declared_size", [True, False])
def test_compressed_frame_cannot_expand_past_the_body_bound(declared_size: bool) -> None:
    from contract import MAX_BODY_BYTES

    compressed = zstandard.ZstdCompressor(write_content_size=declared_size).compress(
        b"x" * (MAX_BODY_BYTES + 1)
    )
    with pytest.raises(ContractError):
        decompress_request(compressed)


def pack(
    query: str,
    documents: list[tuple[int, str]],
    *,
    recipe: str = RECIPE,
    body_id: bytes = REQUEST_ID,
) -> bytes:
    encoded_recipe = recipe.encode()
    encoded_query = query.encode()
    body = bytearray(b"MRK1")
    body += struct.pack("<H", len(encoded_recipe))
    body += encoded_recipe
    body += body_id
    body += struct.pack("<I", len(encoded_query))
    body += encoded_query
    body += struct.pack("<I", len(documents))
    for document_id, text in documents:
        encoded = text.encode()
        body += struct.pack("<II", document_id, len(encoded))
        body += encoded
    return bytes(body)


def test_batch_accepts_unicode_and_preserves_document_identity() -> None:
    batch = decode_batch(pack("寿司 recipe", [(1, "東京"), (0, "hello")]))
    assert batch.request_id == REQUEST_ID
    assert batch.query == "寿司 recipe"
    assert [(item.id, item.text) for item in batch.documents] == [(1, "東京"), (0, "hello")]


def test_empty_batch_is_a_warm_up_only_without_a_query() -> None:
    warm_up = decode_batch(pack("", []))
    assert (warm_up.query, warm_up.documents) == ("", [])
    with pytest.raises(ContractError):
        decode_batch(pack("query", []))
    with pytest.raises(ContractError):
        decode_batch(pack("", [(0, "document")]))


@pytest.mark.parametrize("ids", [[0, 0], [1], [0, 2], list(range(MAX_DOCUMENTS + 1))])
def test_batch_rejects_missing_duplicate_or_out_of_bounds_ids(ids: list[int]) -> None:
    with pytest.raises(ContractError):
        decode_batch(pack("q", [(document_id, "x") for document_id in ids]))


def test_byte_limits_count_utf8_bytes() -> None:
    with pytest.raises(ContractError, match="document byte limit"):
        decode_batch(pack("q", [(0, "é" * (MAX_DOCUMENT_BYTES // 2 + 1))]))
    with pytest.raises(ContractError, match="query byte limit"):
        decode_batch(pack("é" * (MAX_QUERY_BYTES // 2 + 1), [(0, "x")]))


def test_batch_rejects_unknown_recipe_and_malformed_frames() -> None:
    with pytest.raises(ContractError, match="recipe"):
        decode_batch(pack("q", [(0, "x")], recipe="another-model"))
    valid = pack("q", [(0, "x")])
    for malformed in [b"", valid[:5], valid[:-1], valid + b"x", b"MSH1" + valid[4:]]:
        with pytest.raises(ContractError):
            decode_batch(malformed)
    with pytest.raises(ContractError):
        decode_batch(pack("q", [(0, "x")])[:-1] + b"\xff")


def test_recipe_pins_the_reranker_revision() -> None:
    assert REVISION in RECIPE
    assert len(REVISION) == 40


def test_compressed_requests_round_trip_and_reject_malformed_input() -> None:
    valid = pack("query", [(0, "hello"), (1, "東京")])
    compressed = zstandard.ZstdCompressor(level=3).compress(valid)
    assert decompress_request(compressed) == valid
    assert decode_batch(decompress_request(compressed)).documents[1].text == "東京"
    with pytest.raises(ContractError):
        decompress_request(b"not a zstd frame")


def test_reply_is_fixed_width_f32_and_bounded() -> None:
    reply = encode_reply(REQUEST_ID, 7, [(1, -2.5), (0, 1.25)])
    assert reply[:4] == b"MRR1"
    assert reply[4:36] == REQUEST_ID
    assert struct.unpack_from("<II", reply, 36) == (7, 2)
    assert struct.unpack_from("<IfIf", reply, 44) == (1, -2.5, 0, 1.25)
    assert len(reply) == 44 + 2 * 8
    assert encode_reply(REQUEST_ID, 0, []) == b"MRR1" + REQUEST_ID + struct.pack("<II", 0, 0)
    for invalid in [float("nan"), float("inf"), 1e300, 1001.0]:
        with pytest.raises(ContractError):
            encode_reply(REQUEST_ID, 7, [(0, invalid)])
    with pytest.raises(ContractError):
        encode_reply(REQUEST_ID, 7, [(1, 0.0)])


class Recorder:
    """Stands in for an ONNX session: one logit per pair, its token count."""

    def __init__(self) -> None:
        self.batches: list[int] = []

    def run(self, output_names: None, input_feed: dict[str, np.ndarray]) -> list[np.ndarray]:
        mask = input_feed["attention_mask"]
        self.batches.append(mask.shape[0])
        return [mask.sum(axis=1, keepdims=True).astype(np.float32)]


def test_scores_keep_input_order_across_length_sorted_batches(tmp_path: Path) -> None:
    # A tiny local tokenizer exercises the actual pair/padding/truncation path
    # without fetching model assets or needing an inference runtime.
    tokenizer = Tokenizer(
        models.WordLevel(
            {"[PAD]": 0, "[UNK]": 1, "<s>": 2, "</s>": 3, "query": 4, "word": 5},
            unk_token="[UNK]",
        )
    )
    # tokenizers' stub omits these writable properties' setters.
    tokenizer.pre_tokenizer = pre_tokenizers.WhitespaceSplit()  # ty: ignore[invalid-assignment]
    tokenizer.post_processor = processors.TemplateProcessing(  # ty: ignore[invalid-assignment]
        single="<s> $A </s>",
        pair="<s> $A </s> </s> $B </s>",
        special_tokens=[("<s>", 2), ("</s>", 3)],
    )
    tokenizer.save(str(tmp_path / "tokenizer.json"))
    # Match the foreign model configuration files consumed by load_tokenizer.
    for name, value in {
        "config.json": {"pad_token_id": 0},
        "tokenizer_config.json": {"pad_token": "[PAD]", "model_max_length": 512},
        "special_tokens_map.json": {"bos_token": "<s>", "eos_token": "</s>"},
    }.items():
        (tmp_path / name).write_text(json.dumps(value))
    root = tmp_path
    tokenizer = load_tokenizer(root)
    texts = [("word " * (index % 7 + 1)).strip() for index in range(BATCH_SIZE * 2 + 3)]
    session = Recorder()
    scores = score(session, tokenizer, "query", texts)
    assert session.batches == [BATCH_SIZE, BATCH_SIZE, 3]
    # <s> query </s></s> text </s>: four specials, one query token, one per word.
    assert scores == [float(5 + index % 7 + 1) for index in range(len(texts))]
    long = score(session, tokenizer, "query", ["word " * 2000])
    assert long == [512.0]
