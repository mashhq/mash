"""Explicitly deploy an authenticated GPU worker; importing does not launch jobs."""

from __future__ import annotations

from pathlib import Path

import modal

app = modal.App("mash-embeddings")
MODEL_ROOT = Path("/opt/mash-model")


def download_pinned_model() -> None:
    """Runs during explicit image construction, before a GPU is allocated."""
    from service import download_model

    download_model(MODEL_ROOT)


image = (
    modal.Image.from_registry("nvidia/cuda:12.4.1-cudnn-runtime-ubuntu22.04", add_python="3.12")
    .pip_install(
        "onnxruntime-gpu==1.23.2",
        "numpy==2.2.6",
        "tokenizers==0.22.1",
        "huggingface-hub==0.36.2",
        "fastapi==0.162.2",
        "zstandard==0.25.0",
    )
    .add_local_file(Path(__file__).with_name("contract.py"), "/root/contract.py", copy=True)
    .add_local_file(Path(__file__).with_name("service.py"), "/root/service.py", copy=True)
    .run_function(download_pinned_model)
)

# These modules belong to the remote image, not the deployment client's environment.
# Explicit image file copies above include our modules even with deferred imports.
with image.imports():
    from fastapi import Request, Response

    from service import answer, load_engine


@app.cls(
    image=image,
    gpu=["L4", "A10"],
    cpu=2,
    memory=8192,
    timeout=120,
    startup_timeout=180,
    max_containers=1,
    min_containers=0,
    scaledown_window=30,
    retries=0,
)
@modal.concurrent(max_inputs=2)
class Worker:
    @modal.enter()
    def load(self) -> None:
        # CUDA only: the worker fails rather than serving from the container's CPU.
        self.engine = load_engine(MODEL_ROOT)

    @modal.fastapi_endpoint(method="POST", requires_proxy_auth=True, docs=False)
    async def embed(self, request: Request) -> Response:
        return await answer(request, self.engine.infer)
