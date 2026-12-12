//! Summarize against a real configured model service and history service,
//! for judging the prompt by hand: never run by default. The input names
//! chats and their chapters; the output holds only what Mashy wrote.
use super::{excerpts, writing};
use mash_app::shared::protocol::chapters::{
    Chapter, ChapterBasis, ChapterBoundary, ChapterUnit, ChatChapters,
};
use serde_json::{Value, json};

#[tokio::test]
#[ignore = "calls the configured model service: set MASH_SUMMARY_EVAL (input), MASH_SUMMARY_EVAL_OUTPUT and MASH_SUMMARY_EVAL_CONFIG"]
async fn summarize_labelled_chats_with_the_configured_service() {
    let var = |name: &str| std::env::var(name).unwrap();
    let input: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(var("MASH_SUMMARY_EVAL")).unwrap()).unwrap();
    let state = super::tests::dash(crate::core::Paths {
        config: Some(var("MASH_SUMMARY_EVAL_CONFIG").into()),
        models_dir: None,
    });
    // Without a configured service the output still says what would be sent.
    let assistant = crate::insights::assistant(&state).await;
    let mut written = Vec::new();
    for chat in input {
        let chapters = chat["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chapter| Chapter {
                message_id: chapter["message_id"].as_str().unwrap().to_owned(),
                first_ordinal: chapter["first_ordinal"].as_i64().unwrap(),
                last_ordinal: chapter["last_ordinal"].as_i64().unwrap(),
                messages: chapter["messages"].as_u64().unwrap(),
                turns: None,
                started_at: None,
                boundary: ChapterBoundary::Shift,
                opening: None,
                title: None,
                description: None,
            })
            .collect();
        let found = ChatChapters {
            chat_id: chat["chat_id"].as_str().unwrap().to_owned(),
            unit: if chat["unit"] == "messages" {
                ChapterUnit::Messages
            } else {
                ChapterUnit::Turns
            },
            basis: ChapterBasis::Similarity,
            notice: None,
            summary: None,
            chapters,
        };
        let node = chat["node"].as_str().map(str::to_owned);
        let read = excerpts::read(&state, &found.chat_id, node, &found)
            .await
            .unwrap();
        let sent = writing::input(&found, &read).len();
        eprintln!("{}: {} chapters, {sent} bytes", found.chat_id, read.len());
        let answer = match &assistant {
            Ok((_, assistant, token)) => {
                match writing::write(assistant, token, &found, &read).await {
                    Ok(names) => json!({"summary": names.summary, "titles": names.titles}),
                    Err(error) => json!({"error": error.error.message}),
                }
            }
            Err(error) => json!({"error": error.error.message}),
        };
        written.push(json!({"chat_id": found.chat_id, "input_bytes": sent, "written": answer}));
    }
    std::fs::write(
        var("MASH_SUMMARY_EVAL_OUTPUT"),
        serde_json::to_string_pretty(&written).unwrap(),
    )
    .unwrap();
}
