The cluster chart fixtures are synthetic captures from the existing Python
`ClusterResult.table`, `map` and `with_presentation` methods. They exercise
summary labels, Unicode and escaped reference keys, stable hash sampling,
duplicate references, stored versus explicit presentation, noise filtering
before or after sampling, skipped projections and empty selections.

Run `oracles.py` with the Insights source on `PYTHONPATH` and the existing
development dependencies installed. It records Python/package versions and
SHA-256 hashes of the generator, source methods and adjacent synthetic source
fixture. No model, network, indexed history or numerical fit is involved.

Rust compares the complete typed results, including chart hints, provenance,
sampling order, warnings and truncation. Source membership and fitted
coordinates remain unchanged. The service caller separately owns canonical
authorization, request admission and the final freshness check. This module
remains under `cfg(test)` until that caller is integrated; these tests do not
claim that the complete Insights runtime has been replaced.
