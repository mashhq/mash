# Mash exporter SDK

Stream another agent's chats to Mash over a local pipe:

```python
from mash import exporter

exporter.serve(discover, read)
```

The package requires Python 3.12 or later, Pydantic and filelock.
It shares the `mash` namespace with the separately installed Insights package,
but does not depend on Insights or install its numerical packages.
It is developed and tested in this repository; it is not published to PyPI.

See the [exporter guide](../docs/custom-agents.md#run-a-pipe-connector) for
connector packaging, configuration, stable IDs and tool activity. The
[reference CSV connector](examples/reference.py) streams a CSV history
directly from its configured path.

From the repository root, run `just exporter-check`. Rust owns the versioned
schemas in `src/mash/exporter/schemas`; its tests reject drift. Python tests
validate the writer's output against those schemas and compare the fixture
files that Rust's inbox tests read. Regenerate schemas with
`MASH_WRITE_EXPORTER_SCHEMA=1 just test mash-ingest --lib -E
'test(inbox_contract_schemas_are_current)' --no-tests fail` and fixtures with
`MASH_WRITE_EXPORTER_FIXTURES=1 uv run --project exporter pytest
exporter/tests/test_contract.py`.

`uv run --project exporter python exporter/examples/measure.py` measures write
time and bytes for synthetic snapshot and append updates. On Xenia, run that
command through `agent-test`. End-to-end ingestion measurements use disposable
services and are separate from this filesystem measurement.
