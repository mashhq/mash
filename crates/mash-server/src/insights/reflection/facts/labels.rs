//! Repository display labels stay distinct when projects share a short name.
use super::super::{Result, Work, history::PeriodHistory};
use mash_protocol::analytics::Chat;
use std::collections::BTreeSet;

pub(in super::super) fn repository_of(
    history: &PeriodHistory<'_>,
    chat: &Chat,
    work: &Work<'_>,
) -> Result<Option<String>> {
    work.check()?;
    if let (Some(key), Some(name)) = (&chat.project_key, &chat.project_name) {
        let mut keys = BTreeSet::new();
        for other in history.chats.values() {
            work.check()?;
            if other.project_name.as_ref() == Some(name) {
                keys.insert(other.project_key.as_deref());
            }
        }
        return Ok(Some(if keys.len() > 1 {
            format!("{name} ({key})")
        } else {
            name.clone()
        }));
    }
    Ok(display_name(chat.repository.as_deref()).or_else(|| display_name(chat.project.as_deref())))
}

fn display_name(value: Option<&str>) -> Option<String> {
    let value = value?;
    let value = value.trim_end_matches(['/', '\\']);
    let last = value.rsplit(['/', '\\']).next().unwrap_or("");
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty()).then(|| name.to_owned())
}
