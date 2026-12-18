# Reflection memory facts reference

`oracles.py` calls the original `mash.insights.reflection.memory` module with
synthetic, supplied service rows. It captures complete typed facts, sorted
source-qualified record names, revision fingerprints, standing/rank decisions,
and project basename results in `goldens.json`. The fixture records the original
source and generator SHA-256 hashes and Python/package versions. It does not
replace, edit, or skip the original Python tests.

The 21 cases cover missing versus known empty memory/read coverage; established,
candidate, stale, superseded and withdrawn states; effective review state;
earliest ranked evidence; project aliases, duplicate labels and empty strings;
source-qualified replacements; stable duplicate links and duplicate records;
inclusive start/exclusive end; Unicode excerpts; display caps with full counts;
masked supplied text; negative milliseconds; DST and historical offset seconds.
Ten further basename cases cover addresses, paths, suffixes and empty values.

The original implementation counts every saved row, keeps the last lookup row
for a duplicate source/id or project key, and preserves stable ties. A withdrawn
replacement target can appear in both replacement and withdrawal facts. Reads
are neither filtered by record standing nor included in revision fingerprints
or the record names retained for forget invalidation. These behaviors are
preserved explicitly rather than inferred from the prose description.

The Rust entry point accepts already authorized, scoped, masked `MemoryRows`
and the resolved period. It performs no service reads or model calls. Admission
counts actual borrowed input capacities, bounded sorting/map scratch and owned
outputs simultaneously before allocation; loops check cancellation/deadline.
`retained_bytes` counts only the owned heap of `MemoryFacts`: the enclosing
Context owns its inline header, and input rows are charged separately. Tests
exercise oversized undisplayed input/read capacity, cancellation, deadline,
schema bounds, calendar failure and retained output capacity.
`input_bytes` counts the inline `MemoryRows` header and all of its owned heap
capacities once, without the fact output or sorting/map workspace. A caller
including that header elsewhere must exclude that duplicate header charge.

The enclosing reflection module remains behind its existing test gate. Actual
authenticated reads, cache freshness, forget invalidation and production caller
activation remain separate integration work; these unit references do not
establish that those paths are complete.

To regenerate, use the complete offline development interpreter with the checkout's
`insights/src` on `PYTHONPATH`, `PYTHONDONTWRITEBYTECODE=1`, and the repository's
`agent-test` resource launcher. No installation or model download is needed.
