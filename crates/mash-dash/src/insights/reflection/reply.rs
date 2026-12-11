//! Reading the model's reply as a draft. The reply should be the JSON object
//! alone, but a model sometimes wraps it in a Markdown fence or a sentence;
//! the object inside is read then, and only an object that is a whole draft
//! counts. Unknown top-level keys are ignored, as the draft allows; inside
//! the sections every field is the saved writeup's, so an extra one there is
//! refused, naming where it is. What did not read is told to the model in
//! its one correction, and its shape, never its text, is logged.
use super::model::Draft;

/// The fields a draft has, in the order the instructions name them.
const FIELDS: [&str; 12] = [
    "headline",
    "summary",
    "topics",
    "assignments",
    "areas",
    "observations",
    "projects",
    "frictions",
    "automations",
    "questions",
    "time_pattern",
    "time_pattern_icon",
];
/// Fields a draft may leave out.
const OPTIONAL: [&str; 5] = [
    "areas",
    "projects",
    "automations",
    "time_pattern",
    "time_pattern_icon",
];
/// Extra keys named in the log, each cut to this many characters.
const NAMED_EXTRAS: usize = 8;
const KEY_CHARACTERS: usize = 40;

/// A reply that is not a draft: what to tell the model, and what to log.
#[derive(Debug)]
pub(super) struct Unread {
    /// One `field: problem` line for the correction.
    pub(super) problem: String,
    shape: Box<Shape>,
}

/// What a reply looked like, without its text.
#[derive(Debug, Default)]
struct Shape {
    length: usize,
    fenced: bool,
    /// Text before or after the object.
    surrounded: bool,
    /// Whether an object was found at all.
    object: bool,
    present: Vec<&'static str>,
    missing: Vec<&'static str>,
    extra: Vec<String>,
    /// Where the draft stopped reading, as a field path.
    path: String,
}

/// The reply as a draft, or why it is not one.
pub(super) fn read(reply: &str) -> Result<Draft, Unread> {
    let trimmed = reply.trim();
    let fence = unfenced(trimmed);
    let base = fence.unwrap_or(trimmed);
    let mut shape = Shape {
        length: reply.len(),
        fenced: fence.is_some(),
        ..Shape::default()
    };
    let Some(body) = object(base) else {
        let problem = if trimmed.is_empty() {
            "reply: was empty; return the reflection as one JSON object."
        } else {
            "reply: holds no JSON object; return the reflection as one JSON object, with no other text."
        };
        return Err(Unread {
            problem: problem.to_owned(),
            shape: Box::new(shape),
        });
    };
    shape.surrounded = body.len() != base.len()
        || fence.is_some() && !(trimmed.starts_with("```") && trimmed.ends_with("```"));
    if let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(body) {
        shape.object = true;
        for field in FIELDS {
            if fields.contains_key(field) {
                shape.present.push(field);
            } else if !OPTIONAL.contains(&field) {
                shape.missing.push(field);
            }
        }
        shape.extra = fields
            .keys()
            .filter(|key| !FIELDS.contains(&key.as_str()))
            .take(NAMED_EXTRAS)
            .map(|key| key.chars().take(KEY_CHARACTERS).collect())
            .collect();
    }
    let mut reader = serde_json::Deserializer::from_str(body);
    let read = serde_path_to_error::deserialize::<_, Draft>(&mut reader).map_err(|error| {
        let path = error.path().to_string();
        let field = if path == "." { "reply" } else { path.as_str() };
        (format!("{field}: {}", describe(error.inner())), path)
    });
    let read = read.and_then(|draft| {
        reader.end().map(|()| draft).map_err(|_| {
            (
                "reply: holds more than one JSON object; return only the reflection.".to_owned(),
                String::new(),
            )
        })
    });
    read.map_err(|(problem, path)| {
        shape.path = path;
        Unread {
            problem,
            shape: Box::new(shape),
        }
    })
}

impl Unread {
    /// Log what the reply looked like, at info level and without its text.
    pub(super) fn log(&self, finish_reason: Option<&str>, stage: &str) {
        let shape = &self.shape;
        tracing::info!(
            stage,
            finish_reason = finish_reason.unwrap_or("none"),
            length = shape.length,
            fenced = shape.fenced,
            surrounded = shape.surrounded,
            object = shape.object,
            present = ?shape.present,
            missing = ?shape.missing,
            extra = ?shape.extra,
            path = %shape.path,
            "Mashy's reflection reply was not a draft"
        );
    }
}

/// The JSON object in a reply or a fence's inside: the text from its first
/// `{` to its last `}`.
fn object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then(|| &text[start..=end])
}

/// The inside of the first Markdown code fence in the reply.
fn unfenced(reply: &str) -> Option<&str> {
    let (_, after) = reply.split_once("```")?;
    // The fence's language, if any, runs to the end of its line.
    let body = after
        .strip_prefix("json")
        .or_else(|| after.strip_prefix("JSON"))
        .unwrap_or(after);
    let (inner, _) = body.split_once("```")?;
    Some(inner.trim())
}

/// What serde found wrong, without the reply's own words: a string the
/// draft could not take is described, not quoted, and the position is left
/// out because the path names the field.
fn describe(error: &serde_json::Error) -> String {
    let message = error.to_string();
    let message = message
        .rsplit_once(" at line ")
        .map_or(message.as_str(), |(before, _)| before);
    match message.split_once(": string \"") {
        Some((kind, rest)) => {
            let expected = rest
                .rsplit_once("\", ")
                .map_or("", |(_, expected)| expected);
            format!("{kind}: a string, {expected}")
        }
        None => message.to_owned(),
    }
}
