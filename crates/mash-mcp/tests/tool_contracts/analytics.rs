use super::{
    Fixture,
    history::{DAY, START, Source},
    json,
};
use serde_json::Value;

pub(super) async fn exercise(fixture: &mut Fixture<'_>, source: &Source) {
    builder_and_sql(fixture).await;
    evidence(fixture, source).await;
    project_reports(fixture).await;
    derived_reads(fixture).await;
}

async fn builder_and_sql(fixture: &mut Fixture<'_>) {
    let catalogue = fixture
        .no_arguments("describe_analytics_builder", "version")
        .await;
    assert_eq!(catalogue["version"], 1);
    assert!(catalogue["examples"][0].is_object(), "{catalogue}");

    let request = json!({"version":1,"measures":[{"name":"prompts"}]});
    let inspection = fixture
        .data("inspect_analytics_query", request.clone())
        .await;
    assert_eq!(inspection["grain"], "messages");
    assert!(
        inspection["query"]["sql"]
            .as_str()
            .is_some_and(|sql| !sql.is_empty())
    );
    fixture
        .malformed(
            "inspect_analytics_query",
            json!({"version":"1","measures":[]}),
        )
        .await;

    let answer = fixture
        .data("query_analytics_builder", json!({"request":request}))
        .await;
    assert_eq!(answer["version"], 1);
    assert_eq!(answer["result"]["rows"], json!([[1]]));
    assert_eq!(answer["result"]["truncated"], false);
    assert!(answer["timing_ms"]["total"].is_number());
    fixture
        .malformed(
            "query_analytics_builder",
            json!({"request":{"version":1,"measures":"prompts"}}),
        )
        .await;

    let schema = fixture
        .no_arguments("describe_analytics", "format_version")
        .await;
    assert_eq!(schema["format_version"], 1);
    assert!(
        schema["tables"]
            .as_array()
            .unwrap()
            .iter()
            .any(|table| { table["name"] == "chats" && table["columns"].is_array() }),
        "{schema}"
    );

    let sql = fixture
        .data(
            "query_analytics",
            json!({
                "sql":"SELECT count(*) AS chat_count FROM chats"
            }),
        )
        .await;
    assert_eq!(sql["columns"][0]["name"], "chat_count");
    assert_eq!(sql["rows"], json!([[1]]));
    assert!(sql["provenance"]["source_revision"].is_string());
    fixture
        .usage(
            "query_analytics",
            json!({"sql":""}),
            "analytics query exceeds",
        )
        .await;
}

async fn evidence(fixture: &mut Fixture<'_>, source: &Source) {
    let chat = json!({"chat_id":source.chat_id,"node":"machine"});
    let resume = fixture.data("resume_context", json!({"chat":chat})).await;
    assert_eq!(resume["evidence"][0]["chat_id"], source.chat_id);
    assert_eq!(resume["evidence"][0]["lookup"]["view"], source.anchor);
    assert_eq!(resume["provenance"]["nodes"], json!(["machine"]));
    fixture
        .usage("resume_context", json!({}), "Choose a project or one chat")
        .await;

    let failure = fixture.data("explain_failure", json!({"chat":chat})).await;
    assert_eq!(failure["failures"], json!([]));
    assert!(failure["dialogue"].is_array() && failure["provenance"]["coverage"].is_array());
    fixture
        .malformed(
            "explain_failure",
            json!({"chat":{"chat_id":source.chat_id}}),
        )
        .await;

    let decisions = fixture
        .data("decision_history", json!({"chat":chat,"subject":"Qdrant"}))
        .await;
    assert_eq!(decisions["decisions"][0]["basis"], "saved_decision");
    assert_eq!(decisions["decisions"][0]["lookup"]["view"], source.anchor);
    fixture
        .usage(
            "decision_history",
            json!({"chat":chat,"project":"example/fixture"}),
            "Choose a project or one chat",
        )
        .await;

    let traced = fixture
        .data("trace_change", json!({"anchor":source.anchor}))
        .await;
    assert_eq!(traced["anchor"], source.anchor);
    assert_eq!(traced["changes"], json!([]));
    fixture
        .usage(
            "trace_change",
            json!({"anchor":source.anchor,"project":"example/fixture"}),
            "name an artifact",
        )
        .await;
}

async fn project_reports(fixture: &mut Fixture<'_>) {
    let period = json!({"after_ms":START,"before_ms":START+DAY});
    let project = json!({"project":"example/fixture","period":period});
    let brief = fixture.data("project_brief", project.clone()).await;
    assert_report(&brief, &json!([period]));
    fixture
        .usage("project_brief", json!({}), "choose a project")
        .await;

    let follow = fixture
        .data(
            "decision_follow_through",
            json!({"scope":project,"subject":"Qdrant"}),
        )
        .await;
    assert_report(&follow, &json!([period]));
    fixture
        .malformed("decision_follow_through", json!({"scope":project}))
        .await;

    let failures = fixture
        .data("recurring_failures", json!({"scope":{"period":period}}))
        .await;
    assert_report(&failures, &json!([period]));
    assert_eq!(failures["rows"], json!([]));
    fixture
        .malformed("recurring_failures", json!({"scope":[]}))
        .await;

    let baseline = json!({"after_ms":START-DAY,"before_ms":START});
    let comparison = fixture
        .data(
            "compare_periods",
            json!({"baseline":baseline,"current":period}),
        )
        .await;
    assert_report(&comparison, &json!([baseline, period]));
    assert!(comparison["rows"][0].is_object(), "{comparison}");
    fixture
        .usage(
            "compare_periods",
            json!({"baseline":period,"current":period}),
            "baseline must end",
        )
        .await;
}

fn assert_report(answer: &Value, periods: &Value) {
    assert_eq!(answer["periods"], *periods);
    assert!(
        answer["rows"].is_array() && answer["coverage"].is_array(),
        "{answer}"
    );
    assert_eq!(answer["sources"][0]["node"], "machine");
    assert!(answer["truncated"].is_boolean());
}

async fn derived_reads(fixture: &mut Fixture<'_>) {
    // The pilot read stored topics through analyze_history; current main
    // refuses that action at decode (its own lib test is named
    // stored_topics_is_refused) and the stored hierarchy is read through a
    // separate surface. The well-formed analyze_history exercise here is
    // the project timeline, which the seed leaves empty.
    let topics = fixture
        .data(
            "analyze_history",
            json!({"request":{"action":"project_timeline","project":"example/fixture"}}),
        )
        .await;
    assert_eq!(topics["rows"], json!([]));
    assert_eq!(topics["sources"][0]["node"], "machine");
    assert_eq!(topics["truncated"], false);
    fixture
        .usage(
            "analyze_history",
            json!({
                "request":{"action":"project_timeline","project":"example/fixture","days":91}
            }),
            "1 to 90 days",
        )
        .await;

    // The pilot also exercised the annotate tool; the annotation-removal
    // programme deleted that tool, so the fixture set no longer names it.
    // Coverage stays registry-driven: the check in main.rs compares the
    // exercised set against the live catalogue.

    let graph = fixture
        .data("explore_links", json!({"find":"absent-fixture-node"}))
        .await;
    assert_eq!(graph, json!({"nodes":[]}));
    fixture
        .usage("explore_links", json!({}), "exactly one of node or find")
        .await;

    let chart = fixture
        .data(
            "insights_activity_chart",
            json!({"start":START,"end":START+DAY}),
        )
        .await;
    assert_eq!(chart["rows"], json!([["2026-01-01", 1]]));
    assert_eq!(chart["visualization"]["type"], "bar");
    fixture
        .usage(
            "insights_activity_chart",
            json!({"start":START,"end":START}),
            "positive range",
        )
        .await;
}
