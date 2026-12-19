use super::*;
use crate::{message_context::MessageContext, role::Role};

#[tokio::test]
async fn connector_stages_short_messages_beyond_the_old_ordinal_cutoff() {
    let mut stage = Stage {
        builder: Builder::default(),
        custom: None,
    };
    let count = 65_538_i64;
    let mut rows = (0..count).map(|ordinal| NormalizedMessage {
        source: None,
        id: format!("message-{ordinal}"),
        ordinal,
        context: MessageContext::Linear,
        role: Role::Assistant,
        content: "short message".into(),
        dialogue_text: None,
        created_at: None,
        attachments: Vec::new(),
        tools: crate::tools::Activity::default(),
        origin: mash_ingest::MessageOrigin::Person,
    });
    loop {
        let batch: Vec<_> = rows.by_ref().take(256).collect();
        if batch.is_empty() {
            break;
        }
        stage = stage.push(None, batch).await.unwrap();
    }
    let retained = stage.builder.storage_bytes();
    let messages = stage.builder.finish().unwrap();
    assert_eq!(messages.len(), usize::try_from(count).unwrap());
    assert!(retained < 64 * 1024 * 1024);
    assert_eq!(
        messages
            .rows_from(messages.len() - 1)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .ordinal,
        count - 1,
    );
}
