# Remote embeddings

Mash embeds locally through Core ML on Apple Silicon, Windows ML with a DirectML
fallback on Windows, and the CPU elsewhere. Install the selected models with
`mash models install`. Optional indexing inference can run on a Windows ML
worker or on Modal's GPUs.

The optional authenticated remote client remains available for an explicitly
configured endpoint implementing [`openapi.json`](openapi.json). Query embeddings stay local and offline-capable;
remote indexing sends prepared dialogue text and therefore needs the person's
explicit configuration. The endpoint gets no database access.

## Run a Windows ML worker

Install Mash and its models on a Windows machine with a supported GPU. Build
the standalone worker from the repository root in an x64 Windows build
environment.

```powershell
mash models install
cargo build --locked --release -p mash-search --bin mash-embedding-worker
.\target\release\mash-embedding-worker.exe --listen 127.0.0.1:56875 --models "$env:USERPROFILE\.mash\models" --token-file "$env:USERPROFILE\.mash\embedding-worker\token"
```

Give the worker a private token file containing 32 random bytes encoded as
64 hexadecimal digits. Use the same token in the Mash server's
`MASH_EMBEDDING_TOKEN` setting and configure the worker's HTTPS `/embed` URL.
On a native Mash server, set `MASH_EMBEDDINGS=remote`, `MASH_EMBEDDINGS_URL`
and `MASH_EMBEDDING_TOKEN` in the service's `.env` file.

The worker listens on loopback. Use a private HTTPS reverse proxy such as
Tailscale Serve for access from another machine. For unattended operation,
run it under a Windows account that can access the installed model and Windows
ML provider, and supervise it with Windows Task Scheduler. It keeps one model
session loaded and exits if the installed recipe or Windows ML is unavailable.

## Deploy on Modal

From this directory, using your configured Modal account:

```sh
uv sync --locked
uv run --locked modal deploy modal_worker.py
```

The default locked environment installs the Modal client, not ONNX Runtime,
CUDA, PyTorch or local inference libraries. Deployment explicitly builds a
remote CUDA image and downloads the pinned model into it; invocation starts
billable GPU work. Ordinary Mash startup does neither.

Create a dedicated [Modal proxy token](https://modal.com/docs/guide/webhook-proxy-auth).
Set `MASH_EMBEDDING_TOKEN` to its ID and secret joined by a period in the Mash
service environment, and configure the emitted endpoint URL under
`[embeddings]` with `backend = "remote"` and
`token_env = "MASH_EMBEDDING_TOKEN"`. Keep the account credential used to deploy
separate from this invocation token. Proxy authentication is required at the
Modal edge, before a request reaches the handler.

The app allows one L4/A10 container, two concurrent inputs, a 120-second
invocation bound, no warm pool and no automatic retries. A per-device lock
serializes inference in batches of at most 32; the loaded model remains while
warm and scales down after 30 idle seconds. Missing or failed CUDA refuses
startup; it never silently serves from CPU.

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
for local Mash inference remain exclusive to `mash models install`. The cloud
model is downloaded only by the explicit Modal image build.

See [embedding inference](../../docs/configuration.md#embedding-inference) for
configuration, credential handling and the explicit small-batch local threshold.

## Offline development checks

`uv run --locked --group dev pytest`, `uv run --locked --group dev ruff check .`
and `uv run --locked --group dev ty check` exercise the binary contract,
request handling and deployment isolation without models or cloud calls.
The opt-in development group adds test and numerical libraries, never a local
ONNX Runtime or CUDA installation.
