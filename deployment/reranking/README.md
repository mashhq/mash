# Reranking worker

Mash's `mash-server` executable serves the authenticated bounded reranking
contract in [`openapi.json`](openapi.json): Core ML on Apple Silicon, DirectML
on Windows with a usable DirectX 12 GPU, and CPU elsewhere. Local CPU reranking
is the default and offline path. Core ML and DirectML worker acceleration are
experimental and off unless configured. CUDA/Modal Python workers are no longer
shipped.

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
