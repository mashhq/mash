//! The connector registry: one declaration per provider family.
//!
//! Every place the connector path used to switch on `Provider` by hand
//! — parsing, physical-file acceptance, session expansion, source
//! transforms and decoration, the parse cache — reads its behaviour
//! from the single table here. Each row is the provider module's own
//! declaration, written against its own functions. Adding a provider
//! is a new module plus one row in [`CONNECTORS`]; no dispatch site
//! changes. The `Provider` enum itself stays in `mash-model`: it is
//! the persisted identity of a chat, not registration plumbing.

use std::path::Path;

use mash_model::provider::Provider;

use crate::source::Dependency;
use crate::{AppError, HistorySource, ParsedFile};

/// Parse one discovered source into a chat.
pub type ParseFn = fn(&HistorySource) -> Result<ParsedFile, AppError>;

/// Whether a physical file under a root belongs to a provider; the
/// second argument marks a root the host named explicitly.
pub type AcceptsFn = fn(&Path, bool) -> bool;

/// Expand one physical source into its session sources (the
/// SQLite-store families).
pub type ExpandFn = fn(&Path) -> Result<Vec<HistorySource>, AppError>;

/// Replace the physical source list wholesale (store-backed families
/// whose sources are derived, not walked).
pub type TransformFn = fn(Vec<HistorySource>) -> Result<Vec<HistorySource>, AppError>;

/// Decorate each physical source in place (extra dependencies).
pub type DecorateFn = fn(&mut HistorySource);

/// The provider-class half of `resume::applies`; the per-source
/// conditions (no session, no dependencies) stay there.
pub type ResumeFn = fn(&HistorySource) -> bool;

/// One provider family's connector behaviour, as the dispatch sites
/// consume it. Fields a family does not use stay `None`/`false`.
pub struct ConnectorDef {
    pub provider: Provider,
    pub parse: ParseFn,
    pub accepts: AcceptsFn,
    pub expand: Option<ExpandFn>,
    pub transform: Option<TransformFn>,
    pub decorate: Option<DecorateFn>,
    /// The reader binary may configure its parse cache for this
    /// provider.
    pub parse_cache: bool,
    pub resume_applies: ResumeFn,
}

fn never_resumes(_source: &HistorySource) -> bool {
    false
}

fn always_resumes(_source: &HistorySource) -> bool {
    true
}

fn claude_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::parsers::parse_claude(&source.identity.path)
}

fn claude_accepts(path: &Path, _explicit: bool) -> bool {
    crate::discovery::is_jsonl(path)
}

fn claude_decorate(source: &mut HistorySource) {
    // A subagent transcript's metadata (its task, and whether it
    // finished) changes without the transcript changing.
    if let Some(meta) = crate::subagent::claude_meta_candidate(&source.identity.path) {
        source.dependencies.push(Dependency::Optional(meta));
    }
}

fn codex_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    if source.identity.session.is_some() {
        crate::codex_store::parse(&source.identity)
    } else {
        crate::parsers::parse_codex(&source.identity.path)
    }
}

fn codex_accepts(path: &Path, _explicit: bool) -> bool {
    crate::discovery::is_jsonl(path)
        || path
            .file_name()
            .is_some_and(|name| name == "thread_history_1.sqlite")
}

fn opencode_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::opencode::parse(&source.identity)
}

fn opencode_accepts(path: &Path, explicit: bool) -> bool {
    path.file_name().is_some_and(|name| name == "opencode.db")
        || (explicit && path.extension().is_some_and(|e| e == "db"))
}

fn copilot_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::copilot::parse_source(source)
}

fn copilot_accepts(path: &Path, explicit: bool) -> bool {
    path.file_name().is_some_and(|name| name == "events.jsonl")
        || path.file_name().is_some_and(|name| name == "state.vscdb")
        || (explicit && crate::discovery::is_jsonl(path))
}

fn cursor_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::cursor::parse(&source.identity)
}

fn cursor_accepts(path: &Path, explicit: bool) -> bool {
    path.file_name()
        .is_some_and(|name| name == "store.db" || name == "state.vscdb")
        || (explicit && path.extension().is_some_and(|e| e == "db"))
}

fn grok_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::cursor::grok::parse(&source.identity)
}

fn grok_accepts(path: &Path, explicit: bool) -> bool {
    // `agent-host/sessions/<session>/session.sqlite`
    path.file_name()
        .is_some_and(|name| name == "session.sqlite")
        || (explicit && path.extension().is_some_and(|e| e == "sqlite"))
}

fn antigravity_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::antigravity::parse(&source.identity)
}

fn antigravity_accepts(path: &Path, _explicit: bool) -> bool {
    path.extension().is_some_and(|e| e == "db")
}

fn custom_parse(source: &HistorySource) -> Result<ParsedFile, AppError> {
    crate::inbox::parse(&source.identity.path)
}

fn custom_accepts(path: &Path, _explicit: bool) -> bool {
    matches!(
        path.extension().and_then(|value| value.to_str()),
        Some("json" | "jsonl")
    )
}

fn custom_resumes(source: &HistorySource) -> bool {
    source
        .identity
        .path
        .extension()
        .is_some_and(|value| value == "jsonl")
}

/// Every provider family's declaration, in `Provider::ALL` order.
pub static CONNECTORS: &[ConnectorDef] = &[
    ConnectorDef {
        provider: Provider::ClaudeCode,
        parse: claude_parse,
        accepts: claude_accepts,
        expand: None,
        transform: None,
        decorate: Some(claude_decorate),
        parse_cache: true,
        resume_applies: always_resumes,
    },
    ConnectorDef {
        provider: Provider::Codex,
        parse: codex_parse,
        accepts: codex_accepts,
        expand: None,
        transform: Some(crate::codex_store::sources),
        decorate: None,
        parse_cache: true,
        resume_applies: always_resumes,
    },
    ConnectorDef {
        provider: Provider::Opencode,
        parse: opencode_parse,
        accepts: opencode_accepts,
        expand: Some(crate::opencode::discover),
        transform: None,
        decorate: None,
        parse_cache: false,
        resume_applies: never_resumes,
    },
    ConnectorDef {
        provider: Provider::Copilot,
        parse: copilot_parse,
        accepts: copilot_accepts,
        expand: None,
        transform: Some(crate::copilot::sources),
        decorate: None,
        parse_cache: false,
        resume_applies: never_resumes,
    },
    ConnectorDef {
        provider: Provider::Cursor,
        parse: cursor_parse,
        accepts: cursor_accepts,
        expand: Some(crate::cursor::discover),
        transform: None,
        decorate: None,
        parse_cache: false,
        resume_applies: never_resumes,
    },
    ConnectorDef {
        provider: Provider::Grok,
        parse: grok_parse,
        accepts: grok_accepts,
        expand: Some(crate::cursor::grok::discover),
        transform: None,
        decorate: None,
        parse_cache: false,
        resume_applies: never_resumes,
    },
    ConnectorDef {
        provider: Provider::Antigravity,
        parse: antigravity_parse,
        accepts: antigravity_accepts,
        expand: Some(crate::antigravity::discover),
        transform: None,
        decorate: None,
        parse_cache: false,
        resume_applies: never_resumes,
    },
    ConnectorDef {
        provider: Provider::Custom,
        parse: custom_parse,
        accepts: custom_accepts,
        expand: None,
        transform: None,
        decorate: None,
        parse_cache: true,
        resume_applies: custom_resumes,
    },
];

/// The declaration for one provider. Every `Provider` variant is
/// registered; the test below proves the table cannot drift from the
/// enum.
pub fn for_provider(provider: Provider) -> &'static ConnectorDef {
    CONNECTORS
        .iter()
        .find(|def| def.provider == provider)
        .expect("every provider registers a connector")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_covers_every_provider_exactly_once() {
        assert_eq!(CONNECTORS.len(), Provider::ALL.len());
        for provider in Provider::ALL {
            assert_eq!(for_provider(*provider).provider, *provider);
        }
    }
}
