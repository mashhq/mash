//! Shared state for report section generation and paid friction scoring.
#[derive(Default)]
pub(crate) struct Writings {
    pub(in crate::insights) reports: crate::insights::documents::writing::Runs,
    /// Two sections may start together; serialize scoring so the second reuses paid results.
    pub(in crate::insights) scoring: tokio::sync::Mutex<()>,
}
