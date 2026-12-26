use super::{
    Fixture,
    history::{QUOTE, Source},
    json,
};

pub(super) async fn exercise(fixture: &mut Fixture<'_>, source: &Source) {
    let chat_id = &source.chat_id;
    let scope = json!({"kind":"chat","id":chat_id});
    let inspect = json!({"scope":scope,"chat_id":chat_id});
    let checkpoint = fixture
        .data("get_extraction_checkpoint", inspect.clone())
        .await;
    assert_eq!(checkpoint["up_to_date"], false);
    let fingerprint = &checkpoint["source_fingerprint"];
    assert!(fingerprint.is_string(), "{checkpoint}");
    fixture
        .malformed("get_extraction_checkpoint", json!({"scope":scope}))
        .await;

    let extract = json!({
        "operation_id":"contract-extraction","scope":scope,"chat_id":chat_id,
        "source_fingerprint":fingerprint,"records":[]
    });
    let extracted = fixture.data("extract_records", extract.clone()).await;
    assert_eq!(
        extracted,
        json!({"source_fingerprint":fingerprint,"records":[]})
    );
    let mut invalid = extract;
    invalid["records"] = json!("none");
    fixture.malformed("extract_records", invalid).await;

    let capture = fixture.data("get_record_capture", json!({})).await;
    assert_eq!(capture["enabled"], true);
    assert!(
        capture["current"].is_null() && capture["backfill"].is_null(),
        "{capture}"
    );
    fixture
        .malformed("get_record_capture", json!({"offset":-1}))
        .await;

    let create = json!({
        "operation_id":"contract-record","action":"create","scope":scope,
        "statement":"Use Qdrant","review":"established","recorded_by":"fixture agent",
        "kind":"decision","state":"accepted",
        "evidence":[{"message_id":source.message_id,"quote":QUOTE,"purpose":"endorsement"}]
    });
    let receipt = fixture.data("record", create.clone()).await;
    let record_id = &receipt["record_id"];
    assert!(record_id.is_string(), "{receipt}");
    assert_eq!(receipt["revision"], 1);
    let mut wrong_action = create;
    wrong_action["action"] = json!("replace");
    fixture.malformed("record", wrong_action).await;

    let matches = fixture
        .data(
            "find_record_matches",
            json!({
                "scope":scope,"statement":"Use Qdrant","review":"established",
                "recorded_by":"fixture agent","kind":"decision","state":"accepted"
            }),
        )
        .await;
    assert_eq!(matches["suggestions"][0]["id"], *record_id);
    assert_eq!(matches["suggestions"][0]["exact"], true);
    fixture
        .malformed("find_record_matches", json!({"scope":"chat"}))
        .await;

    let listed = fixture.data("list_records", json!({})).await;
    assert_eq!(listed["records"][0]["statement"], "Use Qdrant");
    fixture
        .usage(
            "list_records",
            json!({"needs_review":true,"kind":"decision"}),
            "whole queue",
        )
        .await;

    let recalled = fixture
        .data("recall_records", json!({"scope":scope,"query":"Qdrant"}))
        .await;
    assert_eq!(recalled["records"][0]["id"], *record_id);
    assert_eq!(recalled["records"][0]["status"], "current");
    fixture
        .malformed("recall_records", json!({"scope":scope,"format":true}))
        .await;

    let get = fixture
        .data(
            "get_record",
            json!({"id":record_id,"history":true,"limit":1}),
        )
        .await;
    assert_eq!(get["revisions"][0]["revision"], 1);
    assert!(get["next_before_revision"].is_null(), "{get}");
    fixture
        .malformed("get_record", json!({"id":record_id,"limit":-1}))
        .await;
}
