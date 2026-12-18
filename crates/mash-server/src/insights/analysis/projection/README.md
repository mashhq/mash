# PCA reference fixtures

`oracles.json` contains synthetic inputs and the actual output of
`mash.insights.analysis.fit.project`, from revision
`9c371343372ca04da3dc50d97f778ed44c08eee8`. That function and `insights/uv.lock`
are unchanged at this core's base, `c91ea87ed6261d53cfefa3616d13146b65638bc1`.
The fixture records Python and package versions, source hashes, captured
warnings, and exact input/output IEEE 754 bits. Generation used the existing
locked Python environment, without fetching packages, models or history.

The 14 cases cover empty, single, identical and signed-zero inputs; one
feature and two rows; rank deficiency; tall and wide matrices; repeated
singular values; tiny and subnormal variation; and a large common offset.
Metadata, insufficient-data reasons and zero padding are checked exactly.
Distinct coordinates use the legacy first-largest-absolute V-row sign
convention and a tolerance scaled to the reference coordinates. Rank-deficient
and repeated retained subspaces compare their Gram matrices. When equal
singular values straddle the two-component cutoff, the retained plane is not
unique: that case checks component energy, orthogonality and membership in the
input column space instead of requiring a particular backend's plane.

This Rust implementation has its own explicit numerical recipe. These checks
do not establish bit-for-bit equivalence between nalgebra and SciPy, or claim
that UMAP and t-SNE have been implemented. The module remains test-gated until
the actual service consumer is integrated.

The ignored `insights_pca_realistic_shape_timing_and_limit_measurement` test
measures one deterministic 512 by 384 full-rank input and checks a larger
shape's memory refusal without allocating it. The finite-iteration SVD cannot
poll cancellation internally. Work is checked before and after the kernel;
its caller must retain admission until that kernel returns. The conservative
numeric-buffer estimate includes the borrowed matrix, centered data, backend
factors, copies and output; it is not a bound on the whole request or process.
