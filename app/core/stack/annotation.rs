//! Annotation in the service on this computer: when the node's `[assistant]`
//! sets `annotate = true`, the service annotates this computer's chats with
//! that same model service, model and key, and with `[assistant.background]`
//! keeps them annotated by itself within its limits. Both runtimes write the same
//! strict `[annotation]` table into the server's configuration; they differ
//! only in the variable the server reads the key from. A service without
//! containers reads the node's own variable, or the copy saved under Mash's
//! own directory; a service in containers is given the key as
//! `MASH_ANNOTATION_KEY` from its private settings file, never from its image.
use super::GROUP;
use crate::config::Assistant;

/// The variable the server in containers reads the annotation key from.
pub(super) const CONTAINER_KEY: &str = "MASH_ANNOTATION_KEY";

/// The node's assistant, when it lets the service here annotate with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotating {
    pub(super) assistant: Assistant,
}

impl Annotating {
    /// From the node's configuration file, when it opted in.
    pub fn configured() -> Option<Self> {
        let node = crate::config::load(None).ok()?;
        Self::from_assistant(node.assistant?)
    }

    pub(super) fn from_assistant(assistant: Assistant) -> Option<Self> {
        assistant.annotate.then_some(Self { assistant })
    }

    /// The key, as Mash's own configuration finds it: the node's variable or
    /// the copy saved under Mash's own directory.
    pub(super) fn key(&self) -> Option<String> {
        crate::config::secret(&self.assistant.token_env)
    }

    /// The `[annotation]` table for the server's configuration, with the key
    /// read from `token_env`.
    pub(super) fn table(&self, token_env: &str) -> String {
        let assistant = &self.assistant;
        let text = |value: &str| toml::Value::String(value.to_owned()).to_string();
        let effort = assistant
            .reasoning_effort
            .and_then(|effort| serde_json::to_value(effort).ok())
            .and_then(|effort| effort.as_str().map(text))
            .map_or_else(String::new, |effort| {
                format!("reasoning_effort = {effort}\n")
            });
        // Background annotation, when the node opted in, with its limits.
        let background = assistant.background.map_or_else(String::new, |background| {
            let dollars = |name: &str, limit: Option<f64>| {
                limit.map_or_else(String::new, |limit| {
                    format!("{name} = {}\n", toml::Value::Float(limit))
                })
            };
            format!(
                "\n[annotation.groups.{GROUP}.background]\ndaily_token_limit = {}\nmonthly_token_limit = {}\nidle_minutes = {}\n{}{}",
                background.daily_token_limit,
                background.monthly_token_limit,
                background.idle_minutes,
                dollars("daily_cost_limit_usd", background.daily_cost_limit_usd),
                dollars("monthly_cost_limit_usd", background.monthly_cost_limit_usd),
            )
        });
        format!(
            "\n[annotation]\nbase_url = {}\ntoken_env = {}\nmodel = {}\n{effort}\n[annotation.groups.{GROUP}]\n{background}",
            text(&assistant.base_url),
            text(token_env),
            text(&assistant.model),
        )
    }

    /// The table a service without containers is configured with: the key
    /// from the node's own variable.
    #[cfg(unix)]
    pub(super) fn native_table(&self) -> String {
        self.table(&self.assistant.token_env)
    }
}

/// The `[annotation]` table a written server configuration holds, if any.
#[cfg(unix)]
fn written(configuration: &str) -> Option<toml::Value> {
    configuration
        .parse::<toml::Table>()
        .ok()?
        .remove("annotation")
}

/// Whether the server configuration at `path`, which a service without
/// containers writes each time its owner starts, already annotates as
/// `wanted` says. A change in the node's `annotate` (or its service, model or
/// variable) needs the owner started again.
#[cfg(unix)]
pub(super) fn kept(path: &std::path::Path, wanted: Option<&Annotating>) -> bool {
    let Ok(configuration) = std::fs::read_to_string(path) else {
        return false;
    };
    written(&configuration) == wanted.and_then(|wanted| written(&wanted.native_table()))
}

/// Changes whenever the Compose stack's `server.toml` does: the server's
/// container is given it, so Compose recreates the server to read the new
/// file, which it would not do for a changed file alone.
pub(super) const CONTAINER_REVISION: &str = "MASH_SERVER_REVISION";

/// The Compose stack's `server.toml`: `base` (`deployment/compose`'s), with
/// the `[annotation]` table when the node opted in; and the lines of the
/// stack's private settings that go with it: the file's revision, and the
/// key the server reads, when Mash's own configuration finds one.
pub(super) fn compose_files(base: &str, annotating: Option<&Annotating>) -> (String, String) {
    use std::fmt::Write as _;
    let server = match annotating {
        Some(annotating) => format!("{base}{}", annotating.table(CONTAINER_KEY)),
        None => base.to_owned(),
    };
    let revision = blake3::hash(server.as_bytes()).to_hex();
    let mut settings = format!("{CONTAINER_REVISION}={}\n", &revision[..16]);
    if let Some(key) = annotating.and_then(Annotating::key) {
        let _ = writeln!(settings, "{CONTAINER_KEY}={key}");
    }
    (server, settings)
}

#[cfg(all(test, unix))]
mod tests;
