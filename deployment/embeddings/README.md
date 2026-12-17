# Remote embedding contract

Mash embeds locally through Core ML on Apple Silicon, DirectML on Windows,
and the CPU elsewhere. Install the selected models with `mash models install`.
The CUDA/Modal Python workers are no longer shipped.

The optional authenticated remote client remains available for an explicitly
configured endpoint implementing [`openapi.json`](openapi.json). Mash does not
ship a remote embedding server. Query embeddings stay local and offline-capable;
remote indexing sends prepared dialogue text and therefore needs the person's
explicit configuration. The endpoint gets no database access.

## Contract

The document is generated from `crates/mash-search/src/semantic/remote.rs` and
checked by `committed_embedding_worker_contract_matches_the_code`. Requests are
bounded to 256 inputs and one MiB of UTF-8 text, with an eight-MiB frame limit.
The client validates request identity, the exact model recipe, vector dimensions
and finite values before using a reply. Compatible stored vectors are reused.

Requests and replies use versioned binary frames (`MSH1`/`MSR1`). Inputs are
length-prefixed UTF-8; replies use little-endian f16. Bodies above one kilobyte
are zstd compressed with `Content-Encoding: zstd`.

The recipe pins the MiniLM model revision, FP32 ONNX inference, 512-token
truncation, attention-mask mean pooling and L2 normalization. An arbitrary
embedding API is not interchangeable. No request is automatically retried and
failure never silently switches a remote batch to local inference. Downloads
remain exclusive to `mash models install`.

See [embedding inference](../../docs/configuration.md#embedding-inference) for
configuration, credential handling and the explicit small-batch local threshold.
