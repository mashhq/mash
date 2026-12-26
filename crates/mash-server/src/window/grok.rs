//! Protocols before 8 cannot decode the grok provider alternative. These
//! fittings compose with the custom ones, so a client is sent only history
//! from the providers it reads.
use super::Client;
use super::custom::{self, reads_custom};
use mash_model::{AppError, provider::Provider};

pub(crate) fn reads_grok(client: Option<&Client>) -> bool {
    client.is_none_or(|client| client.protocol >= 8)
}

/// The providers a client's reads are narrowed to, or `None` for a client
/// that reads them all.
pub(crate) fn readable_providers(client: Option<&Client>) -> Option<Vec<Provider>> {
    let (custom, grok) = (reads_custom(client), reads_grok(client));
    if custom && grok {
        return None;
    }
    let mut providers = if custom {
        Provider::ALL.to_vec()
    } else {
        custom::native_providers()
    };
    if !grok {
        providers.retain(|provider| *provider != Provider::Grok);
    }
    Some(providers)
}

/// Apply before retrieval and paging, so old clients still get full pages of
/// the history they read.
pub(crate) fn fit_search(
    client: Option<&Client>,
    input: &mut mash_protocol::shared::protocol::Search,
) {
    if let Some(readable) = readable_providers(client) {
        let readable = mash_storage::search_filter::Filter::Provider(readable);
        input.filter = Some(match input.filter.take() {
            Some(filter) => mash_storage::search_filter::Filter::All(vec![readable, filter]),
            None => readable,
        });
    }
}

/// A grok provider value in a complete analytical dataset cannot be represented
/// to an older client. Refuse clearly instead of sending an unknown enum or
/// claiming that a filtered dataset is a complete one.
pub(crate) fn require_grok(client: Option<&Client>, grok: bool) -> Result<(), AppError> {
    if grok && !reads_grok(client) {
        return Err(AppError::new(
            14,
            mash_model::ErrorKind::SchemaIncompatible,
            "Upgrade Mash on this machine to read Grok Build history.",
            false,
        ));
    }
    Ok(())
}

pub(crate) fn fit_builder_catalog(
    client: Option<&Client>,
    catalog: &mut mash_history::history::analytics::builder::Catalog,
) {
    custom::fit_builder_catalog(client, catalog);
    if !reads_grok(client) {
        catalog.examples.retain(|example| {
            example.request.selection.as_ref().is_none_or(|selection| {
                selection
                    .agents
                    .as_ref()
                    .is_none_or(|agents| !agents.contains(&Provider::Grok))
            })
        });
    }
}

/// A machine's sources awaiting a reread are counted by agent, and an older
/// client refuses an agent it does not know, so it is sent no grok count.
pub(crate) fn fit_freshness(
    client: Option<&Client>,
    freshness: &mut mash_protocol::shared::Freshness,
) {
    fit_rereads(
        client,
        freshness
            .nodes
            .iter_mut()
            .filter_map(|node| node.reread.as_mut()),
    );
}

fn fit_rereads<'a>(
    client: Option<&Client>,
    rereads: impl IntoIterator<Item = &'a mut mash_protocol::shared::Reread>,
) {
    if !reads_grok(client) {
        for reread in rereads {
            reread.agents.remove(&Provider::Grok);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(protocol: u32) -> Client {
        Client {
            protocol,
            version: None,
        }
    }

    #[test]
    fn old_clients_read_the_providers_they_know_and_receive_upgrade_guidance_for_grok_history() {
        let (old, current) = (client(7), client(8));
        assert!(require_grok(Some(&old), false).is_ok());
        let error = require_grok(Some(&old), true).unwrap_err();
        assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
        assert!(error.error.message.contains("Upgrade Mash"));
        assert!(require_grok(Some(&current), true).is_ok());
        assert!(require_grok(None, true).is_ok());
        assert_eq!(readable_providers(Some(&current)), None);
        assert_eq!(readable_providers(None), None);
        // A client below 8 still reads custom agents; one below 4 reads neither.
        let readable = readable_providers(Some(&old)).unwrap();
        assert!(!readable.contains(&Provider::Grok));
        assert!(readable.contains(&Provider::Custom));
        assert_eq!(readable.len(), Provider::ALL.len() - 1);
        let native = readable_providers(Some(&client(3))).unwrap();
        assert!(!native.contains(&Provider::Grok));
        assert!(!native.contains(&Provider::Custom));
        assert_eq!(native.len(), Provider::ALL.len() - 2);
    }

    #[test]
    fn old_searches_are_narrowed_to_readable_providers_before_paging() {
        use mash_storage::search_filter::Filter;
        let search = || -> mash_protocol::shared::protocol::Search {
            serde_json::from_value(serde_json::json!({"query": "hello"})).unwrap()
        };
        let mut input = search();
        fit_search(Some(&client(8)), &mut input);
        assert!(input.filter.is_none());
        fit_search(Some(&client(7)), &mut input);
        let readable = readable_providers(Some(&client(7))).unwrap();
        assert!(matches!(&input.filter, Some(Filter::Provider(sent)) if *sent == readable));
        // The caller's own filter is kept beside the narrowing.
        let mut input = search();
        input.filter = Some(Filter::Chat(vec!["chat".into()]));
        fit_search(Some(&client(7)), &mut input);
        let Some(Filter::All(parts)) = &input.filter else {
            panic!("the narrowing and the caller's filter both apply");
        };
        assert!(matches!(&parts[0], Filter::Provider(sent) if *sent == readable));
        assert!(matches!(&parts[1], Filter::Chat(_)));
    }

    #[test]
    fn old_builder_examples_never_emit_the_grok_provider() {
        let mut catalog = mash_history::history::analytics::builder::catalog();
        let mut example = catalog.examples[0].clone();
        example.request.selection = Some(mash_history::history::analytics::QueryScope {
            agents: Some(vec![Provider::Cursor, Provider::Grok]),
            ..mash_history::history::analytics::QueryScope::default()
        });
        catalog.examples.push(example);
        let count = catalog.examples.len();
        let mut current = catalog.clone();
        fit_builder_catalog(Some(&client(8)), &mut current);
        assert_eq!(current.examples.len(), count);
        fit_builder_catalog(Some(&client(7)), &mut catalog);
        assert_eq!(catalog.examples.len(), count - 1);
        assert!(
            !serde_json::to_string(&catalog)
                .unwrap()
                .contains("\"grok\"")
        );
    }

    #[test]
    fn old_freshness_never_counts_rereads_for_the_grok_provider() {
        let reread = || mash_protocol::shared::Reread {
            sources: 3,
            total: 5,
            agents: [(Provider::Codex, 1), (Provider::Grok, 2)].into(),
        };
        let mut sent = reread();
        fit_rereads(Some(&client(8)), [&mut sent]);
        assert_eq!(sent, reread());
        fit_rereads(None, [&mut sent]);
        assert_eq!(sent, reread());
        fit_rereads(Some(&client(7)), [&mut sent]);
        assert_eq!(sent.agents, [(Provider::Codex, 1)].into());
        assert_eq!((sent.sources, sent.total), (3, 5));
    }
}
