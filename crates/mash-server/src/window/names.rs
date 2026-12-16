//! Earlier names of canonical history for clients before protocol 5.
//!
//! Mash stopped calling canonical history "silver" during protocol 5: the
//! freshness and coverage answers name a machine's `history_state` and
//! `source_coverage`, a manifest's `history` and the `*_history` activity
//! phases. Clients before protocol 5 read the earlier names, and their
//! manifests and phases refuse what they do not know, so they are answered
//! with those names. Remove this when protocol 4 leaves the window.
use super::Client;
use serde::{Serialize, Serializer};
use serde_json::Value;

/// The first protocol whose clients read canonical history by these names.
const HISTORY_NAMES: u32 = 5;

/// A machine's fields, each with the name clients before protocol 5 read.
const FIELDS: [(&str, &str); 2] = [
    ("history_state", "silver_revision"),
    ("source_coverage", "source_silver"),
];

/// Activity phases, each with the value clients before protocol 5 read.
const PHASES: [(&str, &str); 3] = [
    ("applying_history", "applying_silver"),
    ("finalizing_history", "finalizing_silver"),
    ("committing_history", "committing_silver"),
];

/// An answer that names canonical history as its client reads it. Its
/// schema is the answer's own: the earlier names are kept in the contracts
/// of the protocols that read them (`compatibility::RENAMED_FOR_NEWER_CLIENTS`).
pub(crate) struct Named<T> {
    value: T,
    earlier: bool,
}

impl<T> Named<T> {
    /// A request that named no client is served as this build's own.
    pub(crate) fn new(client: Option<&Client>, value: T) -> Self {
        let earlier = client.is_some_and(|client| client.protocol < HISTORY_NAMES);
        Self { value, earlier }
    }
}

impl<T: Serialize> Serialize for Named<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.earlier {
            return self.value.serialize(serializer);
        }
        let mut value = serde_json::to_value(&self.value).map_err(serde::ser::Error::custom)?;
        earlier(&mut value);
        value.serialize(serializer)
    }
}

impl<T: schemars::JsonSchema> schemars::JsonSchema for Named<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        T::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(generator)
    }

    fn inline_schema() -> bool {
        T::inline_schema()
    }
}

/// Rename canonical history's fields and phases to the earlier names.
fn earlier(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(earlier),
        Value::Object(object) => {
            for (name, before) in FIELDS {
                if let Some(field) = object.remove(name) {
                    object.insert(before.to_owned(), field);
                }
            }
            for manifest in ["lexical_manifest", "views_manifest"] {
                if let Some(Value::Object(manifest)) = object.get_mut(manifest)
                    && let Some(state) = manifest.remove("history")
                {
                    manifest.insert("silver".to_owned(), state);
                }
            }
            if let Some(Value::String(phase)) = object.get_mut("phase")
                && let Some((_, before)) = PHASES.iter().find(|(now, _)| phase == now)
            {
                *phase = (*before).to_owned();
            }
            object.values_mut().for_each(earlier);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{Client, Named};
    use serde_json::{Value, json};

    fn client(protocol: u32) -> Client {
        Client {
            protocol,
            version: None,
        }
    }

    fn answer() -> Value {
        json!({"nodes": [{
            "node_id": "a",
            "history_state": {"revision": 1},
            "source_coverage": {"completeness": "complete"},
            "lexical_manifest": {"schema_version": 1, "history": {"revision": 1}},
            "views_manifest": {"schema_version": 1, "history": {"revision": 1}}
        }], "activity": {"active": [{"phase": "applying_history"}, {"phase": "receiving"}]}})
    }

    #[test]
    fn clients_before_protocol_5_read_history_by_its_earlier_names() {
        let current = serde_json::to_value(Named::new(Some(&client(5)), answer())).unwrap();
        assert_eq!(current, answer());
        assert_eq!(
            serde_json::to_value(Named::new(None, answer())).unwrap(),
            answer()
        );
        for protocol in [0, 4] {
            let earlier = serde_json::to_value(Named::new(Some(&client(protocol)), answer()));
            assert_eq!(
                earlier.unwrap(),
                json!({"nodes": [{
                    "node_id": "a",
                    "silver_revision": {"revision": 1},
                    "source_silver": {"completeness": "complete"},
                    "lexical_manifest": {"schema_version": 1, "silver": {"revision": 1}},
                    "views_manifest": {"schema_version": 1, "silver": {"revision": 1}}
                }], "activity": {"active": [{"phase": "applying_silver"}, {"phase": "receiving"}]}})
            );
        }
        let members = json!([{"node_id": "a", "source_coverage": null}]);
        assert_eq!(
            serde_json::to_value(Named::new(Some(&client(4)), members)).unwrap(),
            json!([{"node_id": "a", "source_silver": null}])
        );
    }
}
