//! Uploaded history describes a selection; only service reads supply its data.
use super::analysis::topics::{Error, Work};
use crate::{ApiError, App, Identity, analytics, usage::Asking, window::Client};
use mash_model::{AppError, ErrorKind};
use mash_protocol::analytics::{Coverage, Dataset, QueryScope, RevisionQuery, SourceQuery};
use std::io::{self, Write};

#[derive(Debug)]
pub(super) enum Failure {
    Changed,
    Work(Error),
}

#[cfg(test)]
mod tests;

/// Only bounded selectors and a digest survive decoding the uploaded Dataset.
/// No uploaded text is retained for execution or beside a canonical candidate.
pub(super) struct Claim {
    query: SourceQuery,
    revision: String,
    fingerprint: blake3::Hash,
}

impl Claim {
    /// Header and actual owned selector/revision heap capacities; no history text.
    pub(super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize, Error> {
        let mut bytes = size_of::<Self>();
        let mut add = |amount: usize| -> Result<(), Error> {
            bytes = bytes.checked_add(amount).ok_or(Error::Budget)?;
            work.allocation(bytes)
        };
        add(self.revision.capacity())?;
        for values in [&self.query.nodes].into_iter().flatten() {
            add(values
                .capacity()
                .checked_mul(size_of::<String>())
                .ok_or(Error::Budget)?)?;
            for value in values {
                add(value.capacity())?;
            }
        }
        if let Some(selection) = &self.query.selection {
            for values in [
                &selection.projects,
                &selection.exporters,
                &selection.sources,
                &selection.topics,
                &selection.subjects,
            ]
            .into_iter()
            .flatten()
            {
                add(values
                    .capacity()
                    .checked_mul(size_of::<String>())
                    .ok_or(Error::Budget)?)?;
                for value in values {
                    add(value.capacity())?;
                }
            }
            if let Some(agents) = &selection.agents {
                add(agents
                    .capacity()
                    .checked_mul(size_of::<mash_model::provider::Provider>())
                    .ok_or(Error::Budget)?)?;
            }
            if let Some(chats) = &selection.chats {
                add(chats
                    .capacity()
                    .checked_mul(size_of::<mash_protocol::analytics::ChatRef>())
                    .ok_or(Error::Budget)?)?;
                for chat in chats {
                    add(chat.source_id.capacity())?;
                    add(chat.chat_id.capacity())?;
                }
            }
            if let Some(turns) = &selection.turns {
                add(turns
                    .capacity()
                    .checked_mul(size_of::<mash_protocol::analytics::TurnRef>())
                    .ok_or(Error::Budget)?)?;
                for turn in turns {
                    add(turn.source_id.capacity())?;
                    add(turn.chat_id.capacity())?;
                    add(turn.turn_id.capacity())?;
                }
            }
        }
        Ok(bytes)
    }

    /// Called on the admitted blocking worker; the owned upload is then dropped.
    pub(super) fn new(mut supplied: Dataset, work: &Work<'_>) -> Result<Self, Error> {
        work.check()?;
        if supplied.sources.len() > 1024 {
            return Err(Error::Invalid(
                "analytical machine selection is unavailable",
            ));
        }
        let mut nodes: Vec<_> = supplied
            .sources
            .iter()
            .map(|source| source.node.clone())
            .collect();
        nodes.sort();
        nodes.dedup();
        let fingerprint = fingerprint(&mut supplied, work)?;
        let claim = Self {
            query: SourceQuery {
                nodes: Some(nodes),
                selection: supplied.scope.as_ref().map(QueryScope::selection),
            },
            revision: supplied.source_revision,
            fingerprint,
        };
        claim.retained_bytes(work)?;
        Ok(claim)
    }

    pub(super) fn query(&self) -> SourceQuery {
        SourceQuery {
            nodes: self.query.nodes.clone(),
            selection: self.query.selection.clone(),
        }
    }

    /// A projected source always carries Some(scope), even with no selectors.
    /// None cannot represent a real projected `SourceQuery` response.
    pub(super) fn projected(&self, text: mash_protocol::analytics::Text) -> Option<SourceQuery> {
        let mut query = self.query();
        query.selection.as_mut()?.text = Some(text);
        Some(query)
    }

    /// Run on the blocking worker, with the same retained admission as Prepare.
    pub(super) fn matches(
        &self,
        canonical: &mut Dataset,
        work: &Work<'_>,
    ) -> Result<bool, Failure> {
        if canonical.source_revision != self.revision {
            return Err(Failure::Changed);
        }
        Ok(fingerprint(canonical, work).map_err(Failure::Work)? == self.fingerprint)
    }
}

/// Actual source authorization, protocol fitting and usage logging are shared
/// with /analytics/source. Requested nodes are selectors, never credentials.
pub(super) async fn read(
    app: &App,
    identity: &Identity,
    client: Option<&Client>,
    asking: Asking,
    query: &SourceQuery,
) -> Result<Dataset, ApiError> {
    let allowed = analytics::nodes(app, identity);
    if query
        .nodes
        .as_ref()
        .is_some_and(|nodes| nodes.len() > 1024 || nodes.iter().any(|node| !allowed.contains(node)))
    {
        return Err(AppError::usage("analytical machine selection is unavailable").into());
    }
    analytics::source_data(app, identity, client, asking, query).await
}

pub(super) async fn current(
    app: &App,
    identity: &Identity,
    nodes: Option<Vec<String>>,
    expected: &str,
) -> Result<(), ApiError> {
    let actual = app
        .store
        .history()
        .analytics_revision(
            identity,
            &analytics::nodes(app, identity),
            &RevisionQuery { nodes },
        )
        .await?;
    current_revision(&actual.source_revision, expected)
}

fn current_revision(actual: &str, expected: &str) -> Result<(), ApiError> {
    if actual == expected {
        Ok(())
    } else {
        Err(AppError::new(
            9,
            ErrorKind::SourceChanged,
            "History changed while this analysis was running. Run it again for current results.",
            false,
        )
        .into())
    }
}

/// Hash normalized typed fields without an encoded Dataset or Value tree.
/// Coverage is informational: missing legacy coverage never grants authority.
/// Restore real canonical coverage before the dataset is used or returned.
fn fingerprint(dataset: &mut Dataset, work: &Work<'_>) -> Result<blake3::Hash, Error> {
    struct Digest<'a, 'b> {
        hasher: blake3::Hasher,
        work: &'a Work<'b>,
        bytes: usize,
        failure: Option<Error>,
    }
    impl Write for Digest<'_, '_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let result = self
                .bytes
                .checked_add(bytes.len())
                .ok_or(Error::Budget)
                .and_then(|total| {
                    self.work.allocation(total)?;
                    self.bytes = total;
                    Ok(())
                });
            if let Err(error) = result {
                self.failure = Some(error);
                return Err(io::Error::other("analytical digest interrupted"));
            }
            self.hasher.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let coverage: Vec<_> = dataset
        .sources
        .iter_mut()
        .map(|source| std::mem::replace(&mut source.coverage, Coverage::Unknown))
        .collect();
    let mut digest = Digest {
        hasher: blake3::Hasher::new(),
        work,
        bytes: 0,
        failure: None,
    };
    let result = serde_json::to_writer(&mut digest, &dataset);
    for (source, coverage) in dataset.sources.iter_mut().zip(coverage) {
        source.coverage = coverage;
    }
    result.map_err(|_| {
        digest
            .failure
            .unwrap_or(Error::Invalid("could not qualify analytical dataset"))
    })?;
    Ok(digest.hasher.finalize())
}
