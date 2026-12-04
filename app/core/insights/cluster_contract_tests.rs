use super::{Chart, Query, analysis, reports};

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
