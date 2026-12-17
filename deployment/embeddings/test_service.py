"""Modal handler boundary without cloud calls, models or credentials."""

import json
import struct
from collections.abc import Callable
from pathlib import Path

import numpy as np
import zstandard
from fastapi import FastAPI, Request, Response
from fastapi.testclient import TestClient

import contract
from contract import DIMENSIONS, MAX_BODY_BYTES, REQUEST_ID_BYTES, VECTOR_BYTES, Input
from service import Vectors, answer
from test_contract import REQUEST_ID, pack

AUTHORIZED: dict[str, str] = {}
HEADER_BYTES = 4 + REQUEST_ID_BYTES + 8


def basis(index: int) -> bytes:
    vector = np.zeros(DIMENSIONS, dtype="<f2")
    vector[index] = 1.0
    return vector.tobytes()


class Lengths:
    """Stands in for the model: each input's vector points along its length."""

    def __init__(self) -> None:
        self.calls = 0

    def infer(self, inputs: list[Input]) -> Vectors:
        self.calls += 1
        return 7, [(item.id, basis(len(item.text))) for item in inputs]


def create_app(infer: Callable[[list[Input]], Vectors]) -> FastAPI:
    """Exercise the remote handler; authentication belongs to Modal's proxy."""
    app = FastAPI(docs_url=None, redoc_url=None, openapi_url=None)

    @app.post("/embed")
    async def handle(request: Request) -> Response:
        return await answer(request, infer)

    return app


def client(model: Lengths | None = None) -> TestClient:
    return TestClient(create_app((model or Lengths()).infer))


def unpack(reply: bytes) -> tuple[int, dict[int, int]]:
    """Inference milliseconds, and for each input ID the axis its vector points along."""
    assert reply[:4] == b"MSR1"
    assert reply[4 : 4 + REQUEST_ID_BYTES] == REQUEST_ID
    milliseconds, count = struct.unpack_from("<II", reply, 4 + REQUEST_ID_BYTES)
    assert len(reply) == HEADER_BYTES + count * (4 + VECTOR_BYTES)
    axes = {}
    for index in range(count):
        offset = HEADER_BYTES + index * (4 + VECTOR_BYTES)
        (input_id,) = struct.unpack_from("<I", reply, offset)
        vector = np.frombuffer(reply, dtype="<f2", count=DIMENSIONS, offset=offset + 4)
        axes[input_id] = int(vector.argmax())
    return milliseconds, axes


def test_vectors_come_back_keyed_by_input_id() -> None:
    response = client().post(
        "/embed", content=pack([(1, "four"), (0, "sixsix")]), headers=AUTHORIZED
    )
    assert response.status_code == 200
    assert response.headers["content-type"] == "application/octet-stream"
    assert unpack(response.content) == (7, {1: 4, 0: 6})


def test_a_compressed_request_is_embedded_like_a_plain_one() -> None:
    body = zstandard.ZstdCompressor(level=3).compress(pack([(0, "東京")]))
    response = client().post(
        "/embed", content=body, headers={**AUTHORIZED, "content-encoding": "zstd"}
    )
    assert unpack(response.content) == (7, {0: 2})


def test_malformed_oversized_and_unsupported_requests_are_refused() -> None:
    model = Lengths()
    worker = client(model)
    cases = [
        (b"not a frame", {}, 400),
        (pack([(0, "x")], recipe="another-model"), {}, 400),
        (pack([]), {}, 400),
        (b"x" * (MAX_BODY_BYTES + 1), {}, 413),
        (pack([(0, "x")]), {"content-encoding": "gzip"}, 415),
        (b"not zstd", {"content-encoding": "zstd"}, 400),
    ]
    for body, extra, status in cases:
        response = worker.post("/embed", content=body, headers={**AUTHORIZED, **extra})
        assert response.status_code == status
        # A refusal never echoes what was sent.
        assert response.json() == {"detail": response.json()["detail"]}
        assert "another-model" not in response.text
    assert model.calls == 0


def test_a_vector_of_the_wrong_size_is_an_error_not_a_reply() -> None:
    def short(inputs: list[Input]) -> Vectors:
        return 1, [(item.id, b"\x00" * 10) for item in inputs]

    worker = TestClient(create_app(short))
    assert worker.post("/embed", content=pack([(0, "x")]), headers=AUTHORIZED).status_code == 500


def test_only_the_embed_route_exists() -> None:
    worker = client()
    for path in ["/", "/docs", "/openapi.json", "/redoc"]:
        assert worker.get(path, headers=AUTHORIZED).status_code == 404


def test_the_worker_matches_the_published_contract() -> None:
    """openapi.json is generated from Mash's client; this worker answers to it."""
    # Plain json: the file is a build artifact read once, not a hot path.
    document = json.loads(Path(__file__).with_name("openapi.json").read_text())
    assert document["x-mash-contract"] == {
        "recipe": contract.RECIPE,
        "request_magic": contract.REQUEST_MAGIC.decode(),
        "response_magic": contract.RESPONSE_MAGIC.decode(),
        "request_id_bytes": contract.REQUEST_ID_BYTES,
        "dimensions": contract.DIMENSIONS,
        "max_inputs": contract.MAX_INPUTS,
        "max_input_bytes": contract.MAX_INPUT_BYTES,
        "max_body_bytes": contract.MAX_BODY_BYTES,
    }
    routes = {
        (path, method.lower())
        for route in create_app(Lengths().infer).routes
        for path, methods in [(getattr(route, "path", ""), getattr(route, "methods", None) or [])]
        for method in methods
    }
    published = {
        (path, method) for path, operations in document["paths"].items() for method in operations
    }
    assert routes == published
    statuses = set(document["paths"]["/embed"]["post"]["responses"])
    assert {"200", "400", "401", "413", "415", "500"} == statuses
