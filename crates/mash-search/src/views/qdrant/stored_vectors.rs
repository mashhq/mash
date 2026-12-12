//! The vectors the index already stores for a chat's messages, read back for
//! chapters. Nothing here embeds: a message without a current vector simply
//! has none.
use super::{AppError, Scope, Store, collection, document_id};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
struct Stored {
    node_id: String,
    unit: StoredUnit,
    vector: Option<Vec<f64>>,
}

#[derive(Deserialize)]
struct StoredUnit {
    anchor: String,
    generation: Option<String>,
}

impl Store {
    /// Each message's vector from this scope's model generation, keyed by
    /// message ID, for the messages that have one.
    pub async fn message_vectors(
        &self,
        scope: &Scope,
        messages: &[String],
    ) -> Result<HashMap<String, Vec<f64>>, AppError> {
        let mut vectors = HashMap::new();
        for batch in messages.chunks(crate::views::shared::CACHE_ROWS) {
            let ids = batch
                .iter()
                .map(|message| document_id(&scope.node_id, message))
                .collect::<Vec<_>>();
            let points = self
                .api
                .retrieve_fields::<Stored>(
                    &collection(&scope.group_id, false),
                    &ids,
                    &["node_id", "unit.anchor", "unit.generation", "vector"],
                )
                .await?;
            for point in points {
                let stored = point.payload;
                if stored.node_id != scope.node_id
                    || stored.unit.generation.as_deref() != Some(scope.generation.as_str())
                    || point.id != document_id(&scope.node_id, &stored.unit.anchor)
                {
                    continue;
                }
                if let Some(vector) = stored.vector.filter(|vector| {
                    crate::views::retrieval::valid_vector(vector, scope.dimensions)
                }) {
                    vectors.insert(stored.unit.anchor, vector);
                }
            }
        }
        Ok(vectors)
    }
}
