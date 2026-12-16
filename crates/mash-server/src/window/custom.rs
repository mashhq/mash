//! Protocols before 4 cannot decode the custom provider alternative.
use super::Client;
use mash_model::{AppError, provider::Provider};

pub(crate) fn reads_custom(client: Option<&Client>) -> bool {
    client.is_none_or(|client| client.protocol >= 4)
}

pub(crate) fn native_providers() -> Vec<Provider> {
    Provider::ALL
        .iter()
        .copied()
        .filter(|provider| *provider != Provider::Custom)
        .collect()
}

/// Apply before retrieval and paging, so old clients still get full native pages.
pub(crate) fn fit_search(
    client: Option<&Client>,
    input: &mut mash_protocol::shared::protocol::Search,
) {
    if !reads_custom(client) {
        let native = mash_storage::search_filter::Filter::Provider(native_providers());
        input.filter = Some(match input.filter.take() {
            Some(filter) => mash_storage::search_filter::Filter::All(vec![native, filter]),
            None => native,
        });
    }
}

/// A custom provider value in a complete analytical dataset cannot be represented
/// to an older client. Refuse clearly instead of sending an unknown enum or
/// claiming that a filtered dataset is a complete one.
pub(crate) fn require_custom(client: Option<&Client>, custom: bool) -> Result<(), AppError> {
    if custom && !reads_custom(client) {
        return Err(AppError::new(
            14,
            mash_model::ErrorKind::SchemaIncompatible,
            "Upgrade Mash on this machine to read custom-agent history.",
            false,
        ));
    }
    Ok(())
}

pub(crate) fn fit_builder_catalog(
    client: Option<&Client>,
    catalog: &mut mash_history::history::analytics::builder::Catalog,
) {
    // Protocols before 5 cannot decode the annotation and topic grains, nor
    // a selection by topics.
    if client.is_some_and(|client| client.protocol < 5) {
        use mash_history::history::analytics::builder::Grain;
        let old = |grain: &Grain| {
            !matches!(
                grain,
                Grain::Annotations
                    | Grain::AnnotationFacts
                    | Grain::ChatTopics
                    | Grain::ChatSubjects
            )
        };
        catalog.examples.retain(|example| {
            example
                .request
                .selection
                .as_ref()
                .is_none_or(|selection| selection.topics.is_none() && selection.subjects.is_none())
                && example.request.grain.as_ref().is_none_or(old)
        });
        catalog.grains.retain(old);
        catalog.measures.retain(|measure| old(&measure.grain));
        for field in &mut catalog.fields {
            field.grains.retain(old);
        }
        catalog.fields.retain(|field| !field.grains.is_empty());
    }
    if !reads_custom(client) {
        catalog.examples.retain(|example| {
            example.request.selection.as_ref().is_none_or(|selection| {
                selection.exporters.is_none()
                    && selection
                        .agents
                        .as_ref()
                        .is_none_or(|agents| !agents.contains(&Provider::Custom))
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_clients_read_native_results_and_receive_upgrade_guidance_for_custom_history() {
        let old = Client {
            protocol: 3,
            version: None,
        };
        let current = Client {
            protocol: 4,
            version: None,
        };
        assert!(require_custom(Some(&old), false).is_ok());
        let error = require_custom(Some(&old), true).unwrap_err();
        assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
        assert!(error.error.message.contains("Upgrade Mash"));
        assert!(require_custom(Some(&current), true).is_ok());
        assert!(!native_providers().contains(&Provider::Custom));
        assert_eq!(native_providers().len(), Provider::ALL.len() - 1);
    }

    #[test]
    fn old_builder_examples_never_emit_an_unknown_provider_or_exporter_field() {
        let old = Client {
            protocol: 3,
            version: None,
        };
        let mut catalog = mash_history::history::analytics::builder::catalog();
        let mut example = catalog.examples[0].clone();
        example.request.selection = Some(mash_history::history::analytics::QueryScope {
            exporters: Some(vec!["reference".into()]),
            agents: Some(vec![Provider::Custom]),
            ..mash_history::history::analytics::QueryScope::default()
        });
        catalog.examples.push(example);
        // The examples counting chats by topic and subject are for protocol 5 too.
        let topical = catalog
            .examples
            .iter()
            .filter(|example| {
                matches!(
                    example.request.grain,
                    Some(
                        mash_history::history::analytics::builder::Grain::ChatTopics
                            | mash_history::history::analytics::builder::Grain::ChatSubjects
                    )
                )
            })
            .count();
        assert_eq!(topical, 2);
        let count = catalog.examples.len();
        fit_builder_catalog(Some(&old), &mut catalog);
        assert_eq!(catalog.examples.len(), count - 1 - topical);
        let sent = serde_json::to_string(&catalog).unwrap();
        assert!(!sent.contains("\"exporters\""));
        assert!(!sent.contains("\"custom\""));
        assert!(!sent.contains("chat_topics"));
        assert!(!sent.contains("chat_subjects"));
    }
}
