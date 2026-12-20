# Reranking worker

Mash's `mash-server` executable serves the authenticated bounded reranking
contract in [`openapi.json`](openapi.json): Core ML on Apple Silicon, DirectML
on Windows with a usable DirectX 12 GPU, and CPU elsewhere. Windows defaults
to its managed DirectML worker with CPU fallback. Core ML reranking and
standalone worker deployments remain experimental. Optional remote GPU reranking on Modal
is also supported; standalone NVIDIA workers and local CUDA packages are not shipped.

## Deploy on Modal

From this directory, using your configured Modal account:

```sh
uv sync --locked
uv run --locked modal deploy modal_worker.py
```

The default locked environment installs only the Modal deployment client and
its dependencies. CUDA, ONNX Runtime and model libraries are installed inside
the remote image; no local GPU runtime or PyTorch is needed. Deployment builds
that image and downloads the pinned model explicitly. Invocations are billable.

Create a dedicated [Modal proxy token](https://modal.com/docs/guide/webhook-proxy-auth).
Set `MASH_RERANKING_TOKEN` to its ID and secret joined by a period in every
searching process. Use the emitted endpoint URL under `[reranking]`, with
`backend = "remote"` and `token_env = "MASH_RERANKING_TOKEN"`. Keep deployment
account credentials separate. The Modal edge requires this invocation token.

This app is separate from embedding, so searches do not queue behind indexing.
It allows one T4/L4 container, four concurrent inputs, a 60-second invocation
bound, no warm pool and zero automatic retries. A device lock serializes model
inference; a warm container scales down after 15 idle minutes. Missing or
failed CUDA refuses startup rather than silently using CPU. A cold start may
exceed Mash's shorter search deadline; that pass falls back locally as described below.

## Start a worker explicitly

Install the models with `mash models install`, then start the executable that
ships with Mash:

```sh
export MASH_RERANKING_TOKEN="$(openssl rand -hex 32)"
mash-server --reranking-worker 127.0.0.1:8000
```

Set the node's `[reranking]` to `backend = "remote"`,
`url = "http://127.0.0.1:8000/rerank"` and
`token_env = "MASH_RERANKING_TOKEN"`, with the same token wherever Mash searches.
The worker refuses a missing token and listens on loopback only. To serve other
machines, put it behind HTTPS and configure that authenticated endpoint.

For this computer's own searches on Apple Silicon or Windows, opt-in
`[reranking] accelerated = true` starts and stops the same worker automatically;
see [GPU reranking](../../docs/configuration.md#faster-reranking-on-your-gpu-experimental).
The first Core ML start compiles model shapes; later starts reuse them. Loading
the model once per search would be slow, so accelerated reranking lives in the
worker. A Core ML failure logs the reason and serves from CPU. On Linux the
worker uses CPU and offers no acceleration over local reranking.

## Contract and failure behavior

Each request holds one query of at most 16 KiB and at most 64 documents totalling
one MiB of UTF-8 text. Request bodies and errors never log or echo dialogue.
The Rust worker/client tests cover authorization, byte/recipe/identity checks,
refused requests reaching no model, result ordering and the committed OpenAPI
document. Requests and replies use binary frames (`MRK1`/`MRR1`); an empty batch
and query are a text-free warm-up, without inference. Replies carry a
little-endian f32 raw logit per document ID. Requests above one kilobyte use zstd.

The recipe pins `jinaai/jina-reranker-v1-turbo-en` at the revision Mash installs,
FP32 ONNX inference, pair tokenization with 512-token longest-first truncation,
batch-longest padding and the first logit. The client validates the exact recipe
and every reply. A failed, incompatible or timed-out request falls back to CPU
for the whole pass, reports why in diagnostics and is never automatically retried.
No models are downloaded while serving or searching.

## Offline development checks

`uv run --locked --group dev pytest`, `uv run --locked --group dev ruff check .`
and `uv run --locked --group dev ty check` check the remote contract and
handler without models or cloud calls, using a generated tiny tokenizer for
pair encoding and batching. The development group includes numerical test
libraries, never ONNX Runtime or CUDA packages.
