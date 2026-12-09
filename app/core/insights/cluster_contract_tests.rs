use super::{Chart, ChartLayout, Query, ResultSet, analysis, reports};

#[test]
fn analytics_semantic_clustering_is_explicit_and_automatic() {
    let legacy: analysis::Options =
        serde_json::from_value(serde_json::json!({"action":"clusters"})).unwrap();
    assert_eq!(
        legacy.controls.cluster_algorithm,
        analysis::ClusterAlgorithm::Auto
    );
    assert_eq!(legacy.controls.projection, analysis::ProjectionMethod::Pca);
    assert!(analysis::validate(&legacy).is_ok());

    for (count, valid) in [
        (serde_json::json!("auto"), true),
        (serde_json::json!(5), false),
    ] {
        let request: analysis::Options = serde_json::from_value(serde_json::json!({
            "action":"clusters", "group_count":count,
            "controls":{"cluster_algorithm":"semantic", "projection":"umap",
                "min_cluster_size":5, "min_samples":3}
        }))
        .unwrap();
        assert_eq!(analysis::validate(&request).is_ok(), valid);
        let roundtrip: analysis::Options =
            serde_json::from_value(serde_json::to_value(request).unwrap()).unwrap();
        assert_eq!(
            roundtrip.controls.cluster_algorithm,
            analysis::ClusterAlgorithm::Semantic
        );
        assert_eq!(
            roundtrip.controls.projection,
            analysis::ProjectionMethod::Umap
        );
    }
    for field in ["cluster_algorithm", "projection"] {
        assert!(
            serde_json::from_value::<analysis::Options>(serde_json::json!({
                "action":"clusters", "controls":{field:"unknown"}
            }))
            .is_err()
        );
    }
}

#[test]
fn analytics_projection_fit_metadata_preserves_legacy_results() {
    let legacy: analysis::Projection = serde_json::from_value(serde_json::json!({
        "method":"tsne", "seed":42, "perplexity":12.0
    }))
    .unwrap();
    assert!(legacy.fitted);
    assert!(legacy.reason.is_none());
    assert_eq!(legacy.method, analysis::ProjectionMethod::Tsne);
    assert!(
        serde_json::to_value(legacy)
            .unwrap()
            .get("reason")
            .is_none()
    );
    for reason in ["insufficient_units", "insufficient_variation"] {
        let member_reason: analysis::UngroupedReason =
            serde_json::from_value(serde_json::json!(reason)).unwrap();
        assert_eq!(serde_json::to_value(member_reason).unwrap(), reason);
        let wire = serde_json::json!({
            "method":"umap", "seed":42, "perplexity":null,
            "fitted":false, "reason":reason
        });
        let projection: analysis::Projection = serde_json::from_value(wire.clone()).unwrap();
        assert!(!projection.fitted);
        assert_eq!(serde_json::to_value(projection).unwrap(), wire);
    }
    for invalid in [
        serde_json::json!({"fitted":"false"}),
        serde_json::json!({"fitted":null}),
        serde_json::json!({"reason":"unknown"}),
        serde_json::json!({"unknown":true}),
    ] {
        assert!(serde_json::from_value::<analysis::Projection>(invalid).is_err());
    }
}

#[test]
fn analytics_scatter_facets_are_bounded_and_preserved_in_saved_reports() {
    let legacy = serde_json::json!({
        "type":"scatter", "x":"x", "y":"y",
        "color":null, "color_domain":null, "title":null
    });
    let chart: Chart = serde_json::from_value(legacy.clone()).unwrap();
    assert!(chart.facet.is_none());
    assert!(chart.layout.is_none());
    assert_eq!(serde_json::to_value(chart).unwrap(), legacy);
    let mut definition: reports::Definition = serde_json::from_value(serde_json::json!({
        "name":"Groups", "collection":"", "sql":"SELECT 1", "analysis":null,
        "period":null, "time_zone":"UTC", "chart":legacy,
        "show_legend":true, "refresh":"manual"
    }))
    .unwrap();
    definition.chart.as_mut().unwrap().facet = Some("group".into());
    let roundtrip: reports::Definition =
        serde_json::from_value(serde_json::to_value(definition).unwrap()).unwrap();
    let chart = roundtrip.chart.unwrap();
    assert!(chart.validate().is_ok());
    assert_eq!(chart.facet.as_deref(), Some("group"));

    for (kind, facet, valid) in [
        ("scatter", "界".repeat(256), true),
        ("scatter", "界".repeat(257), false),
        ("scatter", String::new(), false),
        ("bar", "group".into(), false),
    ] {
        let query: Query = serde_json::from_value(serde_json::json!({
            "sql":"SELECT 1", "chart":{"type":kind, "x":"x", "y":"y", "facet":facet}
        }))
        .unwrap();
        assert_eq!(super::validate(&query).is_ok(), valid);
    }
    let schema = serde_json::to_value(schemars::schema_for!(Query)).unwrap();
    let facet = &schema["$defs"]["Chart"]["properties"]["facet"];
    assert_eq!(facet["minLength"], 1);
    assert_eq!(facet["maxLength"], 256);
}

#[test]
fn analytics_cluster_regions_roundtrip_rows_and_native_vega() {
    let wire = serde_json::json!({
        "columns":[{"name":"x","type":"DOUBLE"},{"name":"y","type":"DOUBLE"},
            {"name":"cluster_id","type":"VARCHAR"},{"name":"chat_id","type":"VARCHAR"}],
        "rows":[[1.25,-2.5,"group-1","chat-a"],[7.0,4.0,"group-1","chat-b"]],
        "truncated":false,"warnings":[],
        "provenance":{"source_revision":"revision","sources":[],"sql":"SELECT 1",
            "parameters":{},"executed_at":"2026-12-04T00:00:00Z",
            "scope":null,"excluded_undated_messages":0},
        "visualization":{"type":"scatter","x":"x","y":"y","color":"cluster_id",
            "color_domain":["group-1"],"title":"Related chats","layout":"regions"},
        "vega":{"$schema":"https://vega.github.io/schema/vega/v5.json",
            "data":[{"name":"members","values":[{"__mash_row":0},{"__mash_row":1}]}],
            "marks":[]}
    });
    let result: ResultSet = serde_json::from_value(wire.clone()).unwrap();
    let chart = result.visualization.as_ref().unwrap();
    assert_eq!(chart.layout, Some(ChartLayout::Regions));
    assert!(chart.validate().is_ok());
    assert_eq!(serde_json::to_value(result).unwrap(), wire);

    let definition = serde_json::json!({
        "name":"Groups","collection":"","sql":"SELECT 1","analysis":null,
        "period":null,"time_zone":"UTC","chart":wire["visualization"],
        "show_legend":true,"refresh":"manual"
    });
    let report: reports::Definition = serde_json::from_value(definition).unwrap();
    let roundtrip: reports::Definition =
        serde_json::from_value(serde_json::to_value(report).unwrap()).unwrap();
    assert_eq!(roundtrip.chart.unwrap().layout, Some(ChartLayout::Regions));

    let schema = serde_json::to_value(schemars::schema_for!(Query)).unwrap();
    assert_eq!(
        schema["$defs"]["ChartLayout"]["enum"],
        serde_json::json!(["regions"])
    );
    for invalid in [
        serde_json::json!("unknown"),
        serde_json::json!(1),
        serde_json::json!(false),
    ] {
        let mut chart = wire["visualization"].clone();
        chart["layout"] = invalid;
        assert!(serde_json::from_value::<Chart>(chart).is_err());
    }
}

#[test]
fn analytics_cluster_regions_validate_scatter_color_and_facet() {
    for (kind, color, facet, valid) in [
        ("scatter", Some("group"), None, true),
        ("bar", Some("group"), None, false),
        ("scatter", None, None, false),
        ("scatter", Some("group"), Some("group"), false),
    ] {
        let query: Query = serde_json::from_value(serde_json::json!({
            "sql":"SELECT 1", "chart":{"type":kind, "x":"x", "y":"y",
                "color":color, "facet":facet, "layout":"regions"}
        }))
        .unwrap();
        assert_eq!(super::validate(&query).is_ok(), valid);
    }
}

/// The runtime always sends `warnings` with a preview and with prepared units,
/// even when it is empty. Mash refused both, so every preview and every
/// clustering failed with "an incompatible response".
#[test]
fn analytics_preview_and_prepared_units_accept_the_runtimes_warnings() {
    let coverage = serde_json::json!({
        "selected_units": 2, "empty_units": 0, "eligible_units": 2, "sampled_out_units": 0,
        "attempted_units": 2, "unusable_units": 0, "analysed_units": 0,
        "unknown_time_messages": 0, "selected_messages": 3, "text_bytes": 40, "sampled": false,
        "subagent_excluded_units": 0, "cleaned_empty_units": 0, "focus_excluded_units": 0,
        "unclassified_units": 0, "acknowledgement_excluded_units": 0
    });
    let common = serde_json::json!({
        "source_revision": "revision", "unit": "chat", "text": "user", "coverage": coverage,
        "sources": [{"id": "source", "node": "laptop", "revision": 1, "record_revision": "0",
                     "schema_version": 1, "coverage": "partial"}],
        "scope": {"chats": null, "turns": null, "start": 0, "end": null,
                  "projects": ["/home/ada/project"], "agents": null, "sources": null,
                  "exclude_subagents": true},
        "excluded_undated_messages": 0,
        "preparation_changes": {"removed_paths": 0, "removed_terms": 0,
            "repeated_paragraphs": 0, "runtime_notices": 0, "affected_units": 0,
            "acknowledgement_messages": 0, "contextualized_units": 0,
            "context_unavailable_units": 0}
    });
    for (kind, extra, warnings) in [
        ("preview", serde_json::json!({}), serde_json::json!([])),
        (
            "preview",
            serde_json::json!({}),
            serde_json::json!(["history is partial"]),
        ),
        (
            "prepare",
            serde_json::json!({"units": [], "acknowledgement_excluded": [], "guidance": []}),
            serde_json::json!([]),
        ),
    ] {
        let mut answer = common.clone();
        let object = answer.as_object_mut().unwrap();
        object.insert("kind".into(), kind.into());
        object.insert("warnings".into(), warnings.clone());
        object.extend(extra.as_object().unwrap().clone());
        let result: analysis::Result = serde_json::from_value(answer)
            .unwrap_or_else(|error| panic!("{kind} with {warnings}: {error}"));
        let (analysis::Result::Preview { warnings: kept, .. }
        | analysis::Result::Prepare { warnings: kept, .. }) = result
        else {
            panic!("{kind} read as another result");
        };
        assert_eq!(serde_json::json!(kept), warnings);
    }
}
