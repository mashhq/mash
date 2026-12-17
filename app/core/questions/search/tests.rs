use super::pool::Chapter;
use super::sample::wilson;

mod concurrent;

fn chapter(chat: &str, first: i64, seeds: &[&str]) -> Chapter {
    Chapter {
        source_id: "s".into(),
        chat_id: chat.into(),
        node: Some("n".into()),
        message_id: format!("{chat}-{first}"),
        first,
        last: first + 9,
        seeds: seeds.iter().map(|seed| (*seed).to_owned()).collect(),
        score: 0.0,
    }
}

#[test]
fn a_hit_pulls_its_neighbouring_chapters_forward() {
    let mut queue = vec![
        chapter("b", 0, &["search"]),
        chapter("a", 30, &["notes"]),
        chapter("c", 0, &["search"]),
        chapter("a", 10, &["notes"]),
    ];
    super::deepen(&mut queue, &chapter("a", 20, &["search"]));
    let order: Vec<(&str, i64)> = queue
        .iter()
        .map(|c| (c.chat_id.as_str(), c.first))
        .collect();
    assert_eq!(order, [("a", 30), ("a", 10), ("b", 0), ("c", 0)]);
}

#[test]
fn after_misses_other_seeds_come_first() {
    let tried = vec![chapter("x", 0, &["search"])];
    let mut queue = vec![chapter("b", 0, &["search"]), chapter("c", 0, &["topics"])];
    super::move_on(&mut queue, &tried);
    assert_eq!(queue[0].chat_id, "c");
}

#[test]
fn a_sample_reports_its_share_with_an_interval() {
    let (share, low, high) = wilson(12, 60);
    assert!((share - 0.2).abs() < 1e-9);
    assert!(low > 0.11 && low < 0.13, "{low}");
    assert!(high > 0.31 && high < 0.33, "{high}");
    let (_, low, high) = wilson(0, 20);
    assert!(low.abs() < 1e-12 && high < 0.17);
}

#[test]
fn the_coverage_line_names_what_was_tested_read_and_why_it_stopped() {
    let report = crate::core::questions::answer::SearchReport {
        candidates: 230,
        tested: 140,
        relevant: 18,
        relevant_chats: 11,
        read: 18,
        stopped: "budget".into(),
        tests: Vec::new(),
    };
    assert_eq!(
        super::line(&report),
        "Tested 140 of 230 candidate chapters; 18 chapters in 11 chats relevant; read 18; stopped: budget"
    );
}

#[test]
fn read_chats_reads_a_fixed_number_of_chats_and_a_search_reads_wider() {
    use super::super::plan::Method;
    let fixed = Method::ReadChats {
        chats_from: None,
        chats: 12,
    };
    assert_eq!(super::pool::chats_read(&fixed), 12);
    let search = Method::ReadSearch {
        words: vec!["sync".into()],
        facets: Vec::new(),
        chats_from: None,
        focus: "the decision".into(),
        sample: false,
    };
    assert!(super::pool::chats_read(&search) > 12);
}

#[tokio::test]
async fn failed_search_is_not_an_empty_question_reading_pool() {
    use super::super::{plan::Method, run::Run};
    use axum::{Json, Router, routing::post};
    use serde_json::json;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let paths = crate::core::service_tests::paths(directory.path(), listener.local_addr().unwrap());
    let configuration = crate::config::load(paths.config.as_deref()).unwrap();
    let app = Router::new().route(
        "/v1/analytics/query",
        post(|| async {
            Json(json!({
                "columns":[], "rows":[], "truncated":false, "warnings":[],
                "provenance":{
                    "source_revision":"fixture", "sources":[], "sql":"", "parameters":{},
                    "executed_at":"now", "scope":null, "excluded_undated_messages":0
                }
            }))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for method in [
        Method::ReadChats {
            chats_from: None,
            chats: 12,
        },
        Method::ReadSearch {
            words: vec!["host".into()],
            facets: Vec::new(),
            chats_from: None,
            focus: "the host".into(),
            sample: false,
        },
    ] {
        let mut run = Run::new(
            &configuration,
            None,
            crate::analytics::QueryScope::default(),
            "UTC".into(),
        );
        // An invalid query fails before inference, without depending on
        // installed models or an external search service.
        let result = super::pool::build(
            &mut run,
            "",
            &[],
            &method,
            None,
            super::pool::chats_read(&method),
        )
        .await;
        let Err(error) = result else {
            panic!("a search failure was returned as an empty candidate pool");
        };
        assert!(
            error.error.message.contains("query"),
            "{}",
            error.error.message
        );
    }
    server.abort();
}
