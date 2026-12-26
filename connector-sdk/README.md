# Mash Connector SDK

Stream another agent's chats to Mash over a local pipe:

```python
from mash import connector

connector.serve(discover, read)
```

The package requires Python 3.12 or later and Pydantic.
It shares the `mash` namespace with the separately installed Insights package,
but does not depend on Insights or install its numerical packages.
It is developed and tested in this repository; it is not published to PyPI.

See the [connector guide](../docs/custom-agents.md#run-a-pipe-connector) for
connector packaging, configuration, stable IDs and tool activity. The
[reference CSV connector](examples/reference.py) streams a CSV history
directly from its configured path.

## Built-in connector foundation

`mash.connector.foundation` carries the framework pieces the built-in
provider connectors share, so each connector implements only its own store
format: Rust-compatible source identities and connector keys (BLAKE3,
length-delimited), file/WAL-aware revision stamps, deterministic root
walking with per-root problem isolation, per-store enumeration isolation (a
malformed store loses only its own sources), `ReadDiagnostics` in the Rust
`RecordIssue` wire shape, and chat inventories for Rust/Python parity checks.
The wire-serving layer models every request the Rust host can send; requests
for capabilities this SDK does not advertise are refused per request and
never terminate the connector.

The checkout's `connector-sdk` directory installs the `mash-connector-sdk` distribution.

From the repository root, run `just connector-sdk-check`. Python tests check that
the rows sent through the pipe match the message records in the old inbox
fixtures. Mash still reads those files for imports. Rust owns the legacy
schemas in `src/mash/connector/schemas`. Regenerate them with
`MASH_WRITE_EXPORTER_SCHEMA=1 just test mash-ingest --lib -E
'test(inbox_contract_schemas_are_current)' --no-tests fail`.
