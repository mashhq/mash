//! Every protocol the service still serves keeps its contract: the API only
//! grows inside the window. `compatibility/protocol-N.json` is the contract of
//! the latest release at protocol N, and the current routes are checked
//! against each served one, so a client of any of them still finds every
//! route, field and value it knew, and is sent nothing it would refuse.
//!
//! Write the current contract as this protocol's with
//! `MASH_WRITE_PROTOCOL_FIXTURE=1` before a release (`tools/release.sh`
//! refuses one whose fixture differs); see "Protocol versions" in
//! `docs/internal/shared-api.md`.
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashSet};

/// Problems the service avoids by answering older clients differently: each
/// names a field it leaves out for clients below the protocol that added it,
/// reading their protocol from `window::Client`.
const SENT_ONLY_TO_NEWER_CLIENTS: &[&str] = &[
    // Protocol 6's runtime document.question_periods opt-in is inside the
    // opaque runtime body, outside this OpenAPI comparison. The runtime's
    // test_report_question_periods.py verifies the legacy shape, upgrade
    // errors and refusal to overwrite all-history definitions.
    // Delivery metadata is stripped for protocol 4 by window::fit_chats.
    "GET /v1/catalog 200[items].delivery: added where older clients refuse unknown fields",
    // Protocol 4's custom provider and exporter selector are excluded from
    // examples for older clients by window::fit_builder_catalog. The same
    // protocol branch filters search/catalogue reads before paging and refuses
    // analytical datasets rather than emitting the new provider variant.
    "GET /v1/analytics/builder/catalog 200.examples[items].request.selection<anyOf 0>.exporters: added where older clients refuse unknown fields",
    "GET /v1/analytics/builder/catalog 200.examples[items].request.selection<anyOf 0>.agents[items]: values changed from {\"\\\"antigravity\\\"\", \"\\\"claude-code\\\"\", \"\\\"codex\\\"\", \"\\\"copilot\\\"\", \"\\\"cursor\\\"\", \"\\\"opencode\\\"\"} to {\"\\\"antigravity\\\"\", \"\\\"claude-code\\\"\", \"\\\"codex\\\"\", \"\\\"copilot\\\"\", \"\\\"cursor\\\"\", \"\\\"custom\\\"\", \"\\\"opencode\\\"\"}",
    // A record's topic icon, from protocol 2 (`window::fit_records`).
    "POST /v1/record 200.revisions[items].body.icon: added where older clients refuse unknown fields",
    // A chat's resolved project, from protocol 2 (`window::fit_chats`).
    "GET /v1/catalog 200[items].project_key: added where older clients refuse unknown fields",
    "GET /v1/catalog 200[items].project_name: added where older clients refuse unknown fields",
    // Typed references also use `window::fit_chats` from protocol 2.
    "GET /v1/catalog 200[items].references: added where older clients refuse unknown fields",
    "POST /v1/analytics/source 200.chats[items].project_key: added where older clients refuse unknown fields",
    "POST /v1/analytics/source 200.chats[items].project_name: added where older clients refuse unknown fields",
    "POST /v1/analytics/catalog 200.chats[items].project_key: added where older clients refuse unknown fields",
    "POST /v1/analytics/catalog 200.chats[items].project_name: added where older clients refuse unknown fields",
    // A selection by topics or subjects, from protocol 5: examples with one are left
    // out for older clients by window::fit_builder_catalog.
    "GET /v1/analytics/builder/catalog 200.examples[items].request.selection<anyOf 0>.topics: added where older clients refuse unknown fields",
    "GET /v1/analytics/builder/catalog 200.examples[items].request.selection<anyOf 0>.subjects: added where older clients refuse unknown fields",
    // Coverage of derived fields in a result, from protocol 5
    // (`window::fit_result`).
    "POST /v1/analytics/builder/query 200.result.provenance.coverage: added where older clients refuse unknown fields",
    // Protocol 8's grok provider is excluded from examples for older clients
    // by window::fit_builder_catalog and from a machine's reread counts by
    // window::fit_freshness. The same protocol branch filters search/catalogue
    // reads before paging and refuses analytical datasets containing it.
    "GET /v1/analytics/builder/catalog 200.examples[items].request.selection<anyOf 0>.agents[items]: values changed from {\"\\\"antigravity\\\"\", \"\\\"claude-code\\\"\", \"\\\"codex\\\"\", \"\\\"copilot\\\"\", \"\\\"cursor\\\"\", \"\\\"custom\\\"\", \"\\\"opencode\\\"\"} to {\"\\\"antigravity\\\"\", \"\\\"claude-code\\\"\", \"\\\"codex\\\"\", \"\\\"copilot\\\"\", \"\\\"cursor\\\"\", \"\\\"custom\\\"\", \"\\\"grok\\\"\", \"\\\"opencode\\\"\"}",
    "GET /v1/freshness 200.nodes[items].reread<anyOf 0>.agents.grok: added where older clients refuse unknown fields",
];

/// Problems the service avoids by answering older clients with earlier
/// names: canonical history was called "silver" before protocol 5, and
/// `window::Named` answers clients before it with those names.
const RENAMED_FOR_NEWER_CLIENTS: &[&str] = &[
    "POST /v1/coverage 200[items].source_silver: removed",
    "GET /v1/freshness 200.activity<anyOf 0>.active[items].phase: values changed from {\"\\\"applying_silver\\\"\", \"\\\"attachment\\\"\", \"\\\"certifying_views\\\"\", \"\\\"checking_search\\\"\", \"\\\"checking_views\\\"\", \"\\\"committing_silver\\\"\", \"\\\"finalizing_silver\\\"\", \"\\\"optimizing_views\\\"\", \"\\\"receiving\\\"\", \"\\\"waiting_for_capacity\\\"\", \"\\\"waiting_for_node\\\"\", \"\\\"writing_views\\\"\"} to {\"\\\"applying_history\\\"\", \"\\\"attachment\\\"\", \"\\\"certifying_views\\\"\", \"\\\"checking_search\\\"\", \"\\\"checking_views\\\"\", \"\\\"committing_history\\\"\", \"\\\"finalizing_history\\\"\", \"\\\"optimizing_views\\\"\", \"\\\"receiving\\\"\", \"\\\"waiting_for_capacity\\\"\", \"\\\"waiting_for_node\\\"\", \"\\\"writing_views\\\"\"}",
    "GET /v1/freshness 200.nodes[items].lexical_manifest<anyOf 0>.silver: removed",
    "GET /v1/freshness 200.nodes[items].lexical_manifest<anyOf 0>.silver: is no longer always sent",
    "GET /v1/freshness 200.nodes[items].lexical_manifest<anyOf 0>.history: added where older clients refuse unknown fields",
    "GET /v1/freshness 200.nodes[items].silver_revision: removed",
    "GET /v1/freshness 200.nodes[items].source_silver: removed",
    "GET /v1/freshness 200.nodes[items].views_manifest<anyOf 0>.silver: removed",
    "GET /v1/freshness 200.nodes[items].views_manifest<anyOf 0>.silver: is no longer always sent",
    "GET /v1/freshness 200.nodes[items].views_manifest<anyOf 0>.history: added where older clients refuse unknown fields",
];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    /// What a client sends: the service must still accept all of it.
    Request,
    /// What the service answers: a client must still read all of it.
    Response,
}

/// What clients of the `old` contract could not do against the `new` one.
fn breaks(old: &Value, new: &Value) -> Vec<String> {
    let mut walk = Walk {
        old,
        new,
        seen: HashSet::new(),
        problems: Vec::new(),
    };
    let empty = Map::new();
    let paths = |document: &'_ Value| document["paths"].as_object().cloned().unwrap_or_default();
    let (old_paths, new_paths) = (paths(old), paths(new));
    for (path, operations) in &old_paths {
        for (method, operation) in operations.as_object().unwrap_or(&empty) {
            let at = format!("{} {path}", method.to_uppercase());
            let Some(current) = new_paths.get(path).and_then(|ops| ops.get(method)) else {
                walk.problems.push(format!("{at}: route removed"));
                continue;
            };
            walk.parameters(operation, current, &at);
            walk.media(
                &operation["requestBody"]["content"],
                &current["requestBody"]["content"],
                Side::Request,
                &format!("{at} request"),
            );
            for (status, answer) in operation["responses"].as_object().unwrap_or(&empty) {
                if status.starts_with('2') {
                    walk.media(
                        &answer["content"],
                        &current["responses"][status]["content"],
                        Side::Response,
                        &format!("{at} {status}"),
                    );
                }
            }
        }
    }
    walk.problems
}

struct Walk<'a> {
    old: &'a Value,
    new: &'a Value,
    seen: HashSet<(String, String, Side)>,
    problems: Vec<String>,
}

fn resolve<'a>(document: &'a Value, mut schema: &'a Value) -> (&'a Value, Option<&'a str>) {
    let mut name = None;
    while let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        name = Some(reference);
        schema = document
            .pointer(reference.trim_start_matches('#'))
            .unwrap_or(&Value::Null);
    }
    (schema, name)
}

fn types(schema: &Value) -> BTreeSet<String> {
    match &schema["type"] {
        Value::String(one) => BTreeSet::from([one.clone()]),
        Value::Array(many) => many.iter().map(ToString::to_string).collect(),
        _ => BTreeSet::new(),
    }
}

fn values(schema: &Value) -> Option<BTreeSet<String>> {
    match (schema.get("enum"), schema.get("const")) {
        (Some(Value::Array(values)), _) => Some(values.iter().map(ToString::to_string).collect()),
        (_, Some(value)) => Some(BTreeSet::from([value.to_string()])),
        _ => None,
    }
}

fn names(schema: &Value, key: &str) -> BTreeSet<String> {
    schema[key].as_array().map_or_default(|names| {
        names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

impl Walk<'_> {
    fn problem(&mut self, at: &str, what: &str) {
        self.problems.push(format!("{at}: {what}"));
    }

    fn parameters(&mut self, old: &Value, new: &Value, at: &str) {
        let key = |parameter: &Value| format!("{} {}", parameter["in"], parameter["name"]);
        let list = |operation: &Value| {
            operation["parameters"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        };
        let known: BTreeSet<String> = list(old).iter().map(key).collect();
        let current = list(new);
        for name in &known {
            if !current.iter().any(|parameter| &key(parameter) == name) {
                self.problem(at, &format!("parameter {name} removed"));
            }
        }
        for parameter in current {
            if parameter["required"] == true && !known.contains(&key(&parameter)) {
                self.problem(at, &format!("new required parameter {}", key(&parameter)));
            }
        }
    }

    fn media(&mut self, old: &Value, new: &Value, side: Side, at: &str) {
        let Some(old) = old.as_object() else {
            return;
        };
        for (kind, media) in old {
            match new.get(kind) {
                Some(current) => self.compare(&media["schema"], &current["schema"], side, at),
                None => self.problem(at, &format!("{kind} body removed")),
            }
        }
    }

    fn compare(&mut self, old: &Value, new: &Value, side: Side, at: &str) {
        let (old, old_name) = resolve(self.old, old);
        let (new, new_name) = resolve(self.new, new);
        if let (Some(a), Some(b)) = (old_name, new_name)
            && !self.seen.insert((a.to_owned(), b.to_owned(), side))
        {
            return;
        }
        // What the reading side accepts must cover what the other may send.
        let covers = |reader: &BTreeSet<String>, sent: &BTreeSet<String>| sent.is_subset(reader);
        let (before, after) = (types(old), types(new));
        if !before.is_empty() && !after.is_empty() {
            let fits = match side {
                Side::Request => covers(&after, &before),
                Side::Response => covers(&before, &after),
            };
            if !fits {
                self.problem(at, &format!("type changed from {before:?} to {after:?}"));
            }
        }
        if let (Some(before), Some(after)) = (values(old), values(new)) {
            let fits = match side {
                Side::Request => covers(&after, &before),
                Side::Response => covers(&before, &after),
            };
            if !fits {
                self.problem(at, &format!("values changed from {before:?} to {after:?}"));
            }
        }
        self.properties(old, new, side, at);
        for key in ["items", "additionalProperties"] {
            if let (Some(a), Some(b)) = (old.get(key), new.get(key))
                && a.is_object()
                && b.is_object()
            {
                self.compare(a, b, side, &format!("{at}[{key}]"));
            }
        }
        for key in ["allOf", "anyOf", "oneOf"] {
            self.alternatives(old, new, key, side, at);
        }
    }

    fn properties(&mut self, old: &Value, new: &Value, side: Side, at: &str) {
        let Some(before) = old["properties"].as_object() else {
            return;
        };
        let empty = Map::new();
        let after = new["properties"].as_object().unwrap_or(&empty);
        for (name, schema) in before {
            match after.get(name) {
                Some(current) => self.compare(schema, current, side, &format!("{at}.{name}")),
                None => self.problem(&format!("{at}.{name}"), "removed"),
            }
        }
        let (required, now_required) = (names(old, "required"), names(new, "required"));
        match side {
            Side::Request => {
                for name in now_required.difference(&required) {
                    self.problem(&format!("{at}.{name}"), "became required");
                }
            }
            Side::Response => {
                for name in required.difference(&now_required) {
                    self.problem(&format!("{at}.{name}"), "is no longer always sent");
                }
                if old["additionalProperties"] == false {
                    for name in after.keys().filter(|name| !before.contains_key(*name)) {
                        self.problem(
                            &format!("{at}.{name}"),
                            "added where older clients refuse unknown fields",
                        );
                    }
                }
            }
        }
    }

    fn alternatives(&mut self, old: &Value, new: &Value, key: &str, side: Side, at: &str) {
        let list = |schema: &Value| schema[key].as_array().cloned().unwrap_or_default();
        let (before, after) = (list(old), list(new));
        if before.is_empty() {
            return;
        }
        for (index, (a, b)) in before.iter().zip(&after).enumerate() {
            self.compare(a, b, side, &format!("{at}<{key} {index}>"));
        }
        let grew = after.len() > before.len();
        let shrank = after.len() < before.len();
        if key == "allOf" && (grew || shrank) {
            self.problem(at, "allOf changed");
        } else if grew && side == Side::Response {
            self.problem(
                at,
                &format!("new {key} alternative older clients do not know"),
            );
        } else if shrank && side == Side::Request {
            self.problem(
                at,
                &format!("{key} alternative older clients may send removed"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::breaks;
    use mash_model::service_protocol::{OLDEST_CLIENT, PROTOCOL};
    use serde_json::{Value, json};

    fn contract(request: &Value, response: &Value) -> Value {
        json!({
            "paths": {"/v1/x": {"post": {
                "requestBody": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/In"}}}},
                "responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/Out"}}}}}
            }}},
            "components": {"schemas": {"In": request, "Out": response}}
        })
    }

    fn request(extra: Value, required: &[&str]) -> Value {
        let mut properties =
            json!({"a": {"type": "string"}, "kind": {"type": "string", "enum": ["x", "y"]}});
        if let Value::Object(extra) = extra {
            properties.as_object_mut().unwrap().extend(extra);
        }
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
    }

    fn response(extra: Value, strict: bool, kinds: &[&str]) -> Value {
        let mut properties =
            json!({"b": {"type": "integer"}, "kind": {"type": "string", "enum": kinds}});
        if let Value::Object(extra) = extra {
            properties.as_object_mut().unwrap().extend(extra);
        }
        let mut schema = json!({"type": "object", "properties": properties, "required": ["b"]});
        if strict {
            schema["additionalProperties"] = json!(false);
        }
        schema
    }

    #[test]
    fn additive_changes_pass_and_breaking_ones_are_named() {
        let old = contract(
            &request(json!({}), &["a"]),
            &response(json!({}), true, &["x"]),
        );
        assert_eq!(breaks(&old, &old), Vec::<String>::new());
        // An optional request field, a request value, and a field in an
        // answer older clients read leniently are all additive.
        let lenient = contract(
            &request(json!({}), &["a"]),
            &response(json!({}), false, &["x"]),
        );
        let grown = contract(
            &request(json!({"c": {"type": "string"}}), &["a"]),
            &response(json!({"d": {"type": "string"}}), false, &["x"]),
        );
        assert_eq!(breaks(&lenient, &grown), Vec::<String>::new());
        let cases = [
            (
                contract(
                    &request(json!({"c": {"type": "string"}}), &["a", "c"]),
                    &response(json!({}), true, &["x"]),
                ),
                "became required",
            ),
            (
                contract(
                    &request(json!({}), &["a"]),
                    &response(json!({"d": {"type": "string"}}), true, &["x"]),
                ),
                "refuse unknown fields",
            ),
            (
                contract(
                    &request(json!({}), &["a"]),
                    &response(json!({}), true, &["x", "z"]),
                ),
                "values changed",
            ),
            (
                contract(
                    &request(json!({}), &["a"]),
                    &json!({"type": "object", "properties": {"kind": {"type": "string"}}, "additionalProperties": false}),
                ),
                ".b: removed",
            ),
            (json!({"paths": {}, "components": {}}), "route removed"),
        ];
        for (new, expected) in cases {
            let found = breaks(&old, &new);
            assert!(
                found.iter().any(|problem| problem.contains(expected)),
                "{expected}: {found:?}"
            );
        }
    }

    /// Clients of every protocol the service serves still find what their
    /// release's contract promised.
    #[test]
    fn every_served_protocol_keeps_its_contract() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("compatibility");
        let current = crate::document();
        if std::env::var_os("MASH_WRITE_PROTOCOL_FIXTURE").is_some() {
            let mut text = serde_json::to_string_pretty(&current).unwrap();
            text.push('\n');
            std::fs::write(directory.join(format!("protocol-{PROTOCOL}.json")), text).unwrap();
        }
        let mut kept = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(&directory).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            if let Some(protocol) = name
                .strip_prefix("protocol-")
                .and_then(|rest| rest.strip_suffix(".json"))
            {
                kept.insert(protocol.parse::<u32>().unwrap());
            }
        }
        let served: std::collections::BTreeSet<u32> = (OLDEST_CLIENT..=PROTOCOL).collect();
        assert_eq!(
            kept, served,
            "crates/mash-server/compatibility keeps one contract per served protocol: write this protocol's with MASH_WRITE_PROTOCOL_FIXTURE=1 and delete those below {OLDEST_CLIENT}"
        );
        for protocol in served {
            let path = directory.join(format!("protocol-{protocol}.json"));
            let old: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let problems: Vec<String> = breaks(&old, &current)
                .into_iter()
                .filter(|problem| {
                    let renamed = protocol < 5
                        && super::RENAMED_FOR_NEWER_CLIENTS.contains(&problem.as_str());
                    !renamed && !super::SENT_ONLY_TO_NEWER_CLIENTS.contains(&problem.as_str())
                })
                .collect();
            assert_eq!(
                problems,
                Vec::<String>::new(),
                "clients at protocol {protocol} could not use this service.\nWithin the window the API only grows; see \"Protocol versions\" in docs/internal/shared-api.md"
            );
        }
    }
}
