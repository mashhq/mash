use super::{Identity, Store};
use crate::AppError;
use crate::history;

impl Store {
    /// Fingerprint and message count per chat, for duplicate accounting.
    async fn fingerprinted_chats(
        &self,
        identity: &Identity,
    ) -> Result<std::collections::BTreeMap<String, (String, u64)>, AppError> {
        self.history.fingerprinted_chats(identity).await
    }

    /// Count chats another node already holds with the same content.
    pub async fn fingerprint_report(
        &self,
        group: &str,
        dimensions: usize,
    ) -> Result<crate::shared::FingerprintReport, AppError> {
        let nodes = self.nodes(group);
        let mut copies: std::collections::HashMap<(String, String), (u64, u64)> =
            std::collections::HashMap::new();
        let mut per_node = Vec::new();
        for node in &nodes {
            let identity = history::node_identity(group, node);
            let fingerprints = self.fingerprinted_chats(&identity).await?;
            for (id, (fingerprint, messages)) in &fingerprints {
                let copy = copies
                    .entry((id.clone(), fingerprint.clone()))
                    .or_insert((0, *messages));
                copy.0 += 1;
            }
            per_node.push((node.clone(), fingerprints));
        }
        let mut summaries = Vec::new();
        for (node, fingerprints) in per_node {
            let duplicated = fingerprints
                .iter()
                .filter(|(id, (fingerprint, _))| {
                    copies
                        .get(&((*id).clone(), (*fingerprint).clone()))
                        .is_some_and(|(count, _)| *count > 1)
                })
                .count();
            summaries.push(crate::shared::NodeFingerprintSummary {
                node_id: node,
                chats: u64::try_from(fingerprints.len()).unwrap_or(u64::MAX),
                duplicated: u64::try_from(duplicated).unwrap_or(u64::MAX),
            });
        }
        let mut duplicated_chats = 0u64;
        let mut redundant_copies = 0u64;
        let mut redundant_messages = 0u64;
        for (count, messages) in copies.values().filter(|(count, _)| *count > 1) {
            duplicated_chats += 1;
            let extra = count - 1;
            redundant_copies += extra;
            redundant_messages += extra.saturating_mul(*messages);
        }
        let dimensions = u64::try_from(dimensions).unwrap_or(0);
        Ok(crate::shared::FingerprintReport {
            duplicated_chats,
            redundant_copies,
            redundant_messages,
            duplicate_vector_bytes: redundant_messages
                .saturating_mul(dimensions)
                .saturating_mul(4),
            nodes: summaries,
        })
    }
}
