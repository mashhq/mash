//! Normalize Claude Code and Codex JSONL histories into canonical records.
use super::json::{Kind, Record};
use super::{NormalizedMessage, ParsedFile};
use crate::AppError;
use crate::provider::Provider;
use std::fs::File;
use std::path::Path;

mod claude;
mod codex;
mod fold;
pub(crate) use fold::Fold;
pub use fold::{Increment, Logged, State};

struct ExtractedMessage {
    attachments: Vec<crate::attachments::Source>,
    tools: crate::tools::Activity,
    source_id: Option<String>,
    role: crate::role::Role,
    content: String,
    dialogue_text: Option<String>,
    created_at: Option<i64>,
    session_id: Option<String>,
    origin: crate::MessageOrigin,
}

impl ExtractedMessage {
    fn normalized(self, id: String, ordinal: i64) -> NormalizedMessage {
        NormalizedMessage {
            source: None,
            attachments: self.attachments,
            id,
            ordinal,
            context: crate::message_context::MessageContext::Linear,
            role: self.role,
            content: self.content,
            dialogue_text: self.dialogue_text,
            created_at: self.created_at,
            tools: self.tools,
            origin: self.origin,
        }
    }
}

pub fn parse_claude(path: &Path) -> Result<ParsedFile, AppError> {
    let file = File::open(path).map_err(AppError::io)?;
    parse_claude_file(path, file)
}

fn parse_claude_file(path: &Path, file: File) -> Result<ParsedFile, AppError> {
    parse_file(path, Provider::ClaudeCode, file)
}

/// One whole pass over a JSONL history.
fn parse_file(path: &Path, provider: Provider, file: File) -> Result<ParsedFile, AppError> {
    let mut fold = Fold::new(path, provider);
    fold.read(file)?;
    fold.finish()
}

/// The dialogue a Claude Code record carries, if any.
fn claude_message(raw: &Record) -> Option<ExtractedMessage> {
    if let Some(prompt) = raw.queued_by_person() {
        return queued_message(raw, prompt);
    }
    if !matches!(raw.kind, Kind::User | Kind::Assistant) {
        return None;
    }
    let message = raw.message.as_ref()?;
    let (content, dialogue_text) = message.content.as_ref()?.projected()?;
    let dialogue_text = if raw.injected() {
        Some(String::new())
    } else {
        dialogue_text
    };
    let origin = raw.message_origin(&content);
    Some(ExtractedMessage {
        attachments: message.content.as_ref()?.attachments(),
        tools: {
            let mut activity = message.content.as_ref()?.tools();
            if raw.kind == Kind::Assistant {
                activity.model = crate::tools::ModelAttribution::observed(message.model.as_deref());
            }
            activity
        },
        source_id: raw.uuid.clone(),
        role: message
            .role
            .clone()
            .unwrap_or_else(|| raw.kind.as_str().into()),
        content,
        dialogue_text,
        created_at: parse_timestamp(raw.timestamp.as_deref()),
        session_id: raw.session_id.clone(),
        origin,
    })
}

/// A message the person sent while the agent was working, where Claude Code
/// delivered it: their message, under the identity of the record that holds
/// it, like any other.
fn queued_message(raw: &Record, prompt: &super::json::Content) -> Option<ExtractedMessage> {
    let (content, dialogue_text) = prompt.projected()?;
    Some(ExtractedMessage {
        attachments: prompt.attachments(),
        tools: crate::tools::Activity::default(),
        source_id: raw.uuid.clone(),
        role: crate::role::Role::User,
        content,
        dialogue_text,
        created_at: parse_timestamp(raw.timestamp.as_deref()),
        session_id: raw.session_id.clone(),
        origin: crate::MessageOrigin::Person,
    })
}

pub fn parse_codex(path: &Path) -> Result<ParsedFile, AppError> {
    let file = File::open(path).map_err(AppError::io)?;
    parse_codex_file(path, file)
}

fn parse_codex_file(path: &Path, file: File) -> Result<ParsedFile, AppError> {
    parse_file(path, Provider::Codex, file)
}

pub fn parse_captured(path: &Path, provider: Provider, file: File) -> Result<ParsedFile, AppError> {
    match provider {
        Provider::ClaudeCode => parse_claude_file(path, file),
        Provider::Codex => parse_codex_file(path, file),
        _ => Err(AppError::internal("invalid captured JSONL provider")),
    }
}

#[derive(Default)]
struct RejectedRecords {
    count: u64,
    first: Option<super::diagnostics::RecordIssue>,
    /// A record decoded after the last corrupt one.
    readable_after: bool,
}

impl RejectedRecords {
    /// Ancestry that skipped records leave unprovable rejects the snapshot,
    /// keeping the previous contribution; without skips the error stands.
    fn unprovable(self, error: AppError) -> Result<ParsedFile, AppError> {
        if self.count == 0 {
            return Err(error);
        }
        Ok(ParsedFile {
            chat: None,
            malformed_records: self.count,
            first_record_issue: self.first,
        })
    }

    fn decode(
        &mut self,
        path: &Path,
        provider: Provider,
        line: usize,
        text: &str,
    ) -> Option<Record> {
        match serde_json::from_str(text) {
            Ok(record) => Some(record),
            Err(error) => {
                self.count += 1;
                self.first.get_or_insert_with(|| {
                    super::diagnostics::RecordIssue::json(provider, path, line, &error)
                });
                None
            }
        }
    }
}

/// A subagent's own chat has no person in it: the agent that started it
/// wrote the user-role dialogue that nothing else accounts for.
fn attribute_to_parent(message: &mut ExtractedMessage) {
    let dialogue = message.dialogue_text.as_deref().unwrap_or(&message.content);
    if message.role == crate::role::Role::User
        && message.origin.is_person()
        && !dialogue.trim().is_empty()
    {
        message.origin = crate::MessageOrigin::Agent;
    }
}

fn clean_projection(message: &mut ExtractedMessage) {
    let projection = message.dialogue_text.as_deref().unwrap_or(&message.content);
    let clean = crate::dialogue::visible(&message.role, projection);
    if clean.as_ref() != projection {
        message.dialogue_text = Some(clean.into_owned());
    }
}

/// A working folder as people write it. Windows programs may record the
/// extended-length form (`\\?\C:\work`), which names the same folder as
/// `C:\work`; kept as written, one project would be listed twice.
pub fn folder(path: &str) -> String {
    match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    }
}

#[test]
fn folder_drops_the_windows_extended_length_prefix_only() {
    assert_eq!(folder(r"\\?\C:\work\disk-report"), r"C:\work\disk-report");
    assert_eq!(folder(r"\\?\UNC\host\share\repo"), r"\\host\share\repo");
    for same in [r"C:\work", r"\\host\share", "/home/me/work", ""] {
        assert_eq!(folder(same), same);
    }
}

pub fn capture_metadata(
    raw: &Record,
    project: &mut Option<String>,
    repository: &mut Option<String>,
) {
    let meta = if raw.kind == Kind::SessionMeta {
        raw.payload
            .as_ref()
            .map_or(&raw.metadata, |payload| &payload.metadata)
    } else {
        &raw.metadata
    };
    if project.is_none() {
        *project = meta
            .cwd
            .as_ref()
            .filter(|value| !value.is_empty())
            .map(|value| folder(value));
    }
    if repository.is_none() {
        *repository = meta
            .git
            .as_ref()
            .and_then(|git| git.repository_url.as_ref())
            .filter(|value| !value.is_empty())
            .cloned();
    }
}

fn repository_origin(project: &str) -> Option<String> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
    > = std::sync::OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    cache
        .entry(project.to_owned())
        .or_insert_with(|| {
            if !Path::new(project).is_absolute() {
                return None;
            }
            let output = std::process::Command::new("git")
                .args(["-C", project, "config", "--get", "remote.origin.url"])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let url = String::from_utf8(output.stdout).ok()?.trim().to_owned();
            (!url.is_empty()).then_some(url)
        })
        .clone()
}

/// The main checkout a chat's folder belongs to, read once per folder.
pub(crate) fn main_project(project: &str) -> Option<String> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
    > = std::sync::OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    cache
        .entry(project.to_owned())
        .or_insert_with(|| mash_model::platform::checkout::main_folder(Path::new(project)))
        .clone()
}

pub fn stable_id(domain: &str, parts: &[&str]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain.as_bytes());
    for part in parts {
        hasher.update(&[0]);
        hasher.update(part.as_bytes());
    }
    hasher.finalize().to_hex()[..24].to_owned()
}

fn parse_timestamp(value: Option<&str>) -> Option<i64> {
    value?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_millisecond)
}

fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

#[cfg(test)]
mod timestamps {
    use super::parse_timestamp;

    #[test]
    fn recorded_times_parse_to_the_same_millisecond_in_every_rfc3339_spelling() {
        let expected = Some(1_794_412_800_500);
        for spelling in [
            "2026-11-11T16:00:00.5Z",
            "2026-11-11t16:00:00.5z",
            "2026-11-11 16:00:00.5Z",
            "2026-11-11T18:00:00.500+02:00",
            "2026-11-11T16:00:00.5-00:00",
            "2026-11-11T16:00:00.500999999Z",
        ] {
            assert_eq!(parse_timestamp(Some(spelling)), expected, "{spelling}");
        }
        // A time without an offset names no instant.
        for unusable in ["2026-11-11T16:00:00.5", "2026-11-11", "yesterday", ""] {
            assert_eq!(parse_timestamp(Some(unusable)), None, "{unusable}");
        }
        assert_eq!(parse_timestamp(None), None);
    }
}

#[cfg(test)]
mod fold_tests;
#[cfg(test)]
mod subagent_tests;
