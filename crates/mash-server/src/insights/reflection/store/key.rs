//! Canonical report scope extends, rather than replaces, the paid monthly key.
use super::{Error, Resolved, Result, Work, saved};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(in super::super) struct Scope {
    pub agents: Option<Vec<String>>,
    pub exclude_subagents: bool,
    pub exporters: Option<Vec<String>>,
    pub nodes: Option<Vec<String>>,
    pub projects: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    /// Retired annotation filters, kept only because the canonical key
    /// bytes include them: existing reflection stores are named by these
    /// keys, so the fields stay in the serialization, always empty now
    /// (the reflection input rejects any value for them).
    pub subjects: Option<Vec<String>>,
    pub topics: Option<Vec<String>>,
}
impl Default for Scope {
    fn default() -> Self {
        Self {
            agents: None,
            exclude_subagents: true,
            exporters: None,
            nodes: None,
            projects: None,
            sources: None,
            subjects: None,
            topics: None,
        }
    }
}
impl Scope {
    pub(in super::super) fn canonical(&mut self, work: &Work<'_>) -> Result<()> {
        let mut bytes = size_of::<Self>();
        for values in [
            &mut self.agents,
            &mut self.exporters,
            &mut self.nodes,
            &mut self.projects,
            &mut self.sources,
            &mut self.subjects,
            &mut self.topics,
        ] {
            work.check()?;
            if let Some(values) = values {
                if values.is_empty() || values.len() > 1000 {
                    return Err(Error::InvalidScope);
                }
                bytes = bytes.saturating_add(values.capacity().saturating_mul(size_of::<String>()));
                for value in values.iter() {
                    work.check()?;
                    bytes = bytes.saturating_add(value.capacity());
                    work.allocation(bytes)?;
                    if value
                        .trim_matches(crate::insights::analysis::prepare::python::space)
                        .is_empty()
                    {
                        return Err(Error::InvalidScope);
                    }
                }
                work.allocation(bytes)?;
                values.sort();
                values.dedup();
            }
        }
        Ok(())
    }
}

pub(super) fn key(
    nodes: Option<&[String]>,
    period: &Resolved,
    scope: Option<&Scope>,
    work: &Work<'_>,
) -> Result<String> {
    let base = period.key(nodes, work).map_err(saved::period_error)?;
    let Some(scope) = scope else { return Ok(base) };
    // Machine-only scopes retain the existing key and its paid scores.
    if scope.exclude_subagents
        && scope.agents.is_none()
        && scope.exporters.is_none()
        && scope.projects.is_none()
        && scope.sources.is_none()
        && scope.subjects.is_none()
        && scope.topics.is_none()
        && scope.nodes.as_deref() == nodes
    {
        return Ok(base);
    }
    let mut digest = Sha256::new();
    super::super::hash_json(&mut digest, &(&base, scope), work).map_err(saved::period_error)?;
    Ok(super::super::hex(&digest.finalize()))
}
