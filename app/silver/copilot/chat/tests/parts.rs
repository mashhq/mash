//! How a response's parts and a request's attachments become stored messages.
use super::*;

#[test]
fn copilot_chat_only_what_was_typed_and_replied_is_searchable() {
    let f = Fixture::new(false);
    f.write("json", &agentic().to_string());
    let mut storage = Storage::open_writer(&f.dir.path().join("index.sqlite3")).unwrap();
    index(&mut storage, &f.options()).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().searchable_messages, 3);
    for text in ["plan the validation", "Searching", "linter", "AGENTS"] {
        assert!(
            crate::storage::test_support::projections_with_text(&storage, text, None).is_empty(),
            "{text}"
        );
    }
}
