use super::*;
use crate::core::questions::{
    lookups,
    plan::{Method, Step},
    steps,
};

pub(in crate::core::questions) fn evidence() -> StepResult {
    let mut found = steps::begun(&Step {
        id: "notes".into(),
        need: "a saved fact".into(),
        proxy: None,
        method: Method::Memory { words: vec![] },
    });
    found.items.push(Item {
        handle: "e1".into(),
        text: "The build passed.".into(),
        source_id: "source".into(),
        chat_id: Some("chat".into()),
        message_id: Some("message".into()),
        ..lookups::blank()
    });
    found
}

fn draft(text: &str, handle: &str) -> Draft {
    serde_json::from_value(serde_json::json!({"parts":[{
        "text":text, "cites":[handle], "figures":[]
    }], "unrecorded":[]}))
    .unwrap()
}

#[test]
fn presentation_repairs_preserve_the_same_source_and_numeric_checks() {
    let steps = [evidence()];
    let expected = check(draft("The build passed.", "e1"), "What happened?", &steps).unwrap();
    for handle in [" e1 ", "E1", "[e1]", "`e1`", "`[E1]`"] {
        let actual = check(draft("The build passed.", handle), "What happened?", &steps).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert!(check(draft("99 builds passed.", handle), "What happened?", &steps).is_err());
    }
    for handle in ["e99", "e01", "e1,e2", "item e1", "[notes]", "ｅ1"] {
        assert!(
            check(draft("The build passed.", handle), "What happened?", &steps).is_err(),
            "{handle}"
        );
    }
}

#[test]
fn exact_evidence_wins_over_a_possible_spelling_repair() {
    let mut found = evidence();
    found.items.push(Item {
        handle: "E1".into(),
        text: "Different source".into(),
        ..lookups::blank()
    });
    let steps = [found];
    let Cited::Items(_, items) = find(&steps, "E1") else {
        panic!("exact item")
    };
    assert_eq!(items[0].text, "Different source");
}
