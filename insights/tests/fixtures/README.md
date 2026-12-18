# Legacy Python Topics responses

`legacy_python_nmf_report.json` and `legacy_python_lda_report.json` are synthetic
`SavedReport` response bodies from the Python implementation at
`ebe7671dca5864062f2120a25dec1ef915bef66d`. They are not report files from a
person's history. Each was fitted once with one Codex chat containing
`orchard apple fruit harvest`, one topic, seed 42, then passed through the real
`ReportStore.complete_refresh` with a signature-keyed display label.

Generation used the existing Python 3.14.6 development environment and locked
scikit-learn 1.9.1 / NumPy 2.5.5. The original generated run IDs, topic
signatures, software versions, algorithm recipes and weights are frozen in the
fixtures. Consumers must read them without fitting again or relabelling their
provenance as a Rust fit. This is wire compatibility evidence, not proof of
numerical equivalence between implementations or all Python versions.

The actual report store persists definitions and display-label settings only.
It deliberately omits results and marks reopened reports as needing refresh;
these response fixtures must not be used to introduce a result cache. Reading
a manual report does not execute it. A report configured to refresh on opening
has a separate, explicit existing refresh path.

Labels match exact signatures. Preserved label settings do not automatically
apply to a new engine's different signatures; native report-refresh migration
must address that separately without pretending a new fit has the old identity.
