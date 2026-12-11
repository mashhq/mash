//! Shared formatting for textual tool output.
use serde::Serialize;
pub(in crate::core::output) fn line(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

pub(in crate::core) fn safe(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, character| {
        if character.is_control() {
            out.extend(character.escape_debug());
        } else {
            out.push(character);
        }
        out
    })
}

/// A Unix-millisecond time as a UTC date and minute; the structured result keeps the value.
pub(in crate::core::output) fn time(value: Option<i64>) -> String {
    value
        .and_then(|milliseconds| jiff::Timestamp::from_millisecond(milliseconds).ok())
        .map_or_else(
            || "unknown".into(),
            |time| time.strftime("%Y-%m-%dT%H:%MZ").to_string(),
        )
}

/// Characters of a chat title in a heading; the structured result keeps whole first prompts.
const TITLE_CHARS: usize = 160;

pub(super) fn title(value: Option<&str>) -> String {
    let title = safe(value.unwrap_or("Untitled thread"));
    match title.char_indices().nth(TITLE_CHARS) {
        Some((end, _)) => format!("{}…", &title[..end]),
        None => title,
    }
}

/// A value as a reader would write it: text without quotes, a flat object
/// as `key: value` pairs, anything deeper as JSON.
pub(in crate::core::output) fn json(
    out: &mut String,
    name: &str,
    value: &impl Serialize,
) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!("{name}: {}", plain(&serde_json::to_value(value)?)),
    );
    Ok(())
}

pub(super) fn plain(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::String(text) => safe(text),
        Value::Null => "none".to_owned(),
        Value::Object(fields)
            if fields
                .values()
                .all(|field| !field.is_object() && !field.is_array()) =>
        {
            fields
                .iter()
                .map(|(key, field)| format!("{key}: {}", plain(field)))
                .collect::<Vec<_>>()
                .join(" · ")
        }
        other => other.to_string(),
    }
}

/// A value exactly as JSON, for arguments an agent copies into a tool call.
pub(super) fn exact(
    out: &mut String,
    name: &str,
    value: &impl Serialize,
) -> Result<(), serde_json::Error> {
    line(out, &format!("{name}: {}", serde_json::to_string(value)?));
    Ok(())
}

pub(super) fn warning(out: &mut String, name: &str, value: Option<&str>) {
    if let Some(value) = value {
        line(out, &format!("Warning — {name}: {}", safe(value)));
    }
}
