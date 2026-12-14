//! Duplicate source contributions retain independent canonical metadata.
use super::*;
use crate::tools::{Activity, ModelAttribution};

fn message(tools: Activity) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: "native-message".into(),
        ordinal: 7,
        context: MessageContext::Root,
        role: crate::role::Role::Assistant,
        content: "answer and activity".into(),
        dialogue_text: Some("answer".into()),
        created_at: Some(123),
        tools,
        attachments: Vec::new(),
        origin: crate::MessageOrigin::Person,
    }
}

#[test]
fn metadata_reconciliation_enriches_independent_components_in_every_order() {
    let observed = Activity {
        model: ModelAttribution::observed(Some("recorded-model")),
        ..Activity::default()
    };
    let requested = Activity {
        model: ModelAttribution::requested(Some("requested-model")),
        ..Activity::default()
    };
    let mut activity = Activity::call(Some("shell"), Some("call-1"), None);
    activity.extend(Activity::result(Some("call-1"), Some(false)));
    let expected = Activity {
        model: Some(ModelAttribution {
            observed: Some("recorded-model".into()),
            requested: Some("requested-model".into()),
        }),
        ..activity.clone()
    };
    let copies = [observed, requested, activity];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let contributions = order
            .into_iter()
            .chain([0, 1, 2])
            .map(|index| Ok((message(copies[index].clone()), None)));
        let (rows, lineage) = reconcile(contributions).unwrap();
        let rows: Vec<_> = rows.into_rows().unwrap().map(Result::unwrap).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tools, expected);
        assert_eq!(rows[0].id, "native-message");
        assert_eq!(rows[0].ordinal, 0);
        assert_eq!(rows[0].created_at, Some(123));
        assert_eq!(rows[0].context, MessageContext::Root);
        assert_eq!(rows[0].content, "answer and activity");
        assert_eq!(rows[0].dialogue_text.as_deref(), Some("answer"));
        assert_eq!(lineage.get("native-message"), Some(&None));
    }
}

#[test]
fn metadata_reconciliation_rejects_conflicting_model_identity_in_both_orders() {
    for observed in [true, false] {
        for names in [["model-a", "model-b"], ["model-b", "model-a"]] {
            let contributions = names.into_iter().map(|name| {
                let model = if observed {
                    ModelAttribution::observed(Some(name))
                } else {
                    ModelAttribution::requested(Some(name))
                };
                Ok((
                    message(Activity {
                        model,
                        ..Activity::default()
                    }),
                    None,
                ))
            });
            let error = reconcile(contributions).err().unwrap();
            assert!(error.error.message.contains("conflicting"));
            assert!(error.error.message.contains("model"));
        }
    }
}
