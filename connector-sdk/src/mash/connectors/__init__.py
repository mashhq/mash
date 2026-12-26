"""Built-in history connectors, implemented in Python on the connector SDK.

One module per provider family, replacing the Rust readers in
``crates/mash-ingest`` behind the same framed process protocol. Each module
exposes ``discover`` / ``read`` pairs for :func:`mash.connector.serve` and is
gated by the parity harness in ``connector-sdk/parity`` against the Rust
baseline before it may replace it.
"""
