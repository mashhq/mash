---
name: results
description: Recover and compare historical experiment or benchmark results from Mash with their conditions and evidence. Use /mash:results or ask what experiments showed, which approach performed better, or whether a reported result was measured.
---

# Recover experiment evidence

Identify the experiment, comparison or research question from the request.
Use its project and period when given. Ask for the experiment if there is
insufficient context to find it.

## Gather measurements and conditions

Follow the `/mash:history` skill for discovery, live tool help, reading source
messages and source attribution. Search experiment names, compared approaches,
metrics and recorded artifact paths. Read the surrounding messages and later
corrections, including failed runs and retracted conclusions.

For each relevant result, preserve available context such as the date,
revision, dataset, sample size, machine, configuration, units, cache state and
validation procedure. Distinguish a measurement from an estimate, prediction
or assistant summary. Mark missing conditions as unknown.

Inspect referenced artifacts read-only when available and in scope. An old
path in a conversation does not prove the artifact still exists. Keep an
artifact's provenance attached to its result and explain any disagreement
between the artifact and the conversation.

## Present the comparison

Answer the question with a compact comparison of results and sources. Explain
which runs support a direct comparison and where differing conditions limit
one. Calculate derived quantities only from evidenced, compatible inputs;
show the inputs and calculation when material. Never fill gaps with invented
measurements, combine incompatible runs, or infer significance without the
necessary data.

Separate the recorded findings from your interpretation. Include later
corrections and uncertainty that affect the conclusion. Describe the search
scope and material missing evidence. These are historical results; a claim
about present performance requires fresh validation.

Deliver the evidence summary. Run new experiments, change artifacts, publish
results or save memory only when the person also requested that work.
