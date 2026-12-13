//! Payload indexes required by search and bookkeeping collections.
pub(super) fn required(search: bool) -> &'static [(&'static str, &'static str)] {
    if search {
        &[
            ("version", "keyword"),
            ("node_id", "keyword"),
            ("provider", "keyword"),
            ("exporter", "keyword"),
            ("role", "keyword"),
            ("chat_id", "keyword"),
            ("unit.anchor", "keyword"),
            ("project", "keyword"),
            ("repository", "keyword"),
            ("tokens", "keyword"),
            ("unit.text", "text"),
            ("created_at", "integer"),
            ("unit.sequence", "integer"),
        ]
    } else {
        &[("kind", "keyword"), ("version", "keyword")]
    }
}
