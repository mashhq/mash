//! The node's `[assistant]` in the service on this computer. Whenever the
//! node has one, the service's `[assistant]` gateway sends the dashboard's
//! model requests to that same model service, model and key, for this
//! computer's group and without limits: the dashboard holds no key and asks
//! the service. When it also sets `annotate = true`, the service annotates
//! this computer's chats with them, and with `[assistant.background]` keeps
//! them annotated by itself within its limits. Both runtimes write the same
//! strict tables into the server's configuration; they differ only in the
//! variable the server reads the key from. A service without containers
//! reads the node's own variable, or the copy saved under Mash's own
//! directory; a service in containers is given the key as
//! `MASH_ANNOTATION_KEY` from its private settings file, never from its image.
use super::GROUP;
use crate::{AppError, config::Assistant};

/// The variable the server in containers reads the model service's key from.
pub(super) const CONTAINER_KEY: &str = "MASH_ANNOTATION_KEY";
pub(super) const CONTAINER_DECISIONS_KEY: &str = "MASH_DECISIONS_KEY";

/// The node's assistant, which the service here uses for every model request
/// and, when it sets `annotate = true`, to annotate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeAssistant {
    pub(super) assistant: Assistant,
    decisions: Option<crate::config::Decisions>,
}

impl NodeAssistant {
    /// From the node's configuration file, when it has an `[assistant]`.
    pub fn configured() -> Option<Self> {
        let node = crate::config::load(None).ok()?;
        Some(Self {
            decisions: node.decisions,
            ..Self::from_assistant(node.assistant?)
        })
    }

    pub(super) const fn from_assistant(assistant: Assistant) -> Self {
        Self {
            assistant,
            decisions: None,
        }
    }

    /// The key, as Mash's own configuration finds it: the node's variable or
    /// the copy saved under Mash's own directory.
    pub(super) fn key(&self) -> Option<String> {
        crate::config::secret(&self.assistant.token_env)
    }

    /// The server's `[assistant]` table, and its `[annotation]` table when
    /// the node opted in, each with the key read from `token_env`.
    pub(super) fn table(&self, token_env: &str) -> Result<String, AppError> {
        use std::fmt::Write as _;
        let assistant = &self.assistant;
        let text = |value: &str| toml::Value::String(value.to_owned()).to_string();
        let effort = assistant
            .reasoning_effort
            .and_then(|effort| serde_json::to_value(effort).ok())
            .and_then(|effort| effort.as_str().map(text))
            .map_or_else(String::new, |effort| {
                format!("reasoning_effort = {effort}\n")
            })
            + &assistant
                .max_reasoning_tokens
                .map_or_else(String::new, |tokens| {
                    format!("max_reasoning_tokens = {tokens}\n")
                });
        let reflection = assistant
            .reflection_model
            .as_deref()
            .map_or_else(String::new, |model| {
                format!("reflection_model = {}\n", text(model))
            });
        let mut gateway = format!(
            "\n[assistant]\nbase_url = {}\ntoken_env = {}\nmodel = {}\n{reflection}reflection_max_tokens = {}\n{effort}\n[assistant.groups.{GROUP}]\n",
            text(&assistant.base_url),
            text(token_env),
            text(&assistant.model),
            assistant.reflection_max_tokens(),
        );
        if !assistant.tool_sets.is_empty() {
            let tool_sets = toml::Value::try_from(&assistant.tool_sets).map_err(|error| {
                AppError::configuration(format!("encode Mashy tool sets: {error}"))
            })?;
            writeln!(gateway, "tool_sets = {tool_sets}")
                .map_err(|error| AppError::internal(error.to_string()))?;
        }
        if assistant.annotate {
            gateway.push_str(&self.annotation(token_env));
        }
        Ok(gateway)
    }

    /// The `[annotation]` table, with the key read from `token_env`, and
    /// reasoning off unless `annotation_reasoning_effort` asks for some:
    /// Mashy's reasoning settings never reach it.
    fn annotation(&self, token_env: &str) -> String {
        let assistant = &self.assistant;
        let text = |value: &str| toml::Value::String(value.to_owned()).to_string();
        let effort = serde_json::to_value(
            assistant
                .annotation_reasoning_effort
                .unwrap_or(crate::config::ReasoningEffort::None),
        )
        .ok()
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

    /// The tables a service without containers is configured with: the key
    /// from the node's own variable.
    #[cfg(unix)]
    pub(super) fn native_table(&self) -> Result<String, AppError> {
        Ok(format!(
            "{}{}",
            self.table(&self.assistant.token_env)?,
            self.decisions_table(None)
        ))
    }

    fn decisions_table(&self, token_env: Option<&str>) -> String {
        let Some(decisions) = &self.decisions else {
            return String::new();
        };
        let service = match decisions.service {
            crate::config::DecisionService::Typesafe => "typesafe",
        };
        let text = |value: &str| toml::Value::String(value.to_owned()).to_string();
        format!(
            "\n[assistant.groups.{GROUP}.decisions]\nservice = {service:?}\nmodel = {}\ntoken_env = {}\nmax_prompts_per_month = {}\n",
            text(&decisions.model),
            text(token_env.unwrap_or(&decisions.token_env)),
            decisions.max_prompts_per_month,
        )
    }
}

/// The `[assistant]` and `[annotation]` tables a written server
/// configuration holds; `None` for one it cannot read.
#[cfg(unix)]
fn written(configuration: &str) -> Option<[Option<toml::Value>; 2]> {
    let mut table = configuration.parse::<toml::Table>().ok()?;
    Some([table.remove("assistant"), table.remove("annotation")])
}

/// Whether the server configuration at `path`, which a service without
/// containers writes each time its owner starts, already uses the node's
/// assistant as `wanted` says. A change in the node's `[assistant]` (its
/// service, models, variable or `annotate`) needs the owner started again.
#[cfg(unix)]
pub(super) fn kept(path: &std::path::Path, wanted: Option<&NodeAssistant>) -> bool {
    let Ok(configuration) = std::fs::read_to_string(path) else {
        return false;
    };
    let wanted = wanted
        .map(NodeAssistant::native_table)
        .transpose()
        .map(Option::unwrap_or_default);
    wanted.is_ok_and(|wanted| {
        written(&configuration).is_some_and(|tables| written(&wanted) == Some(tables))
    })
}

/// Changes whenever the Compose stack's `server.toml` does: the server's
/// container is given it, so Compose recreates the server to read the new
/// file, which it would not do for a changed file alone.
pub(super) const CONTAINER_REVISION: &str = "MASH_SERVER_REVISION";

/// The Compose stack's `server.toml`: `base` (`deployment/compose`'s), with
/// the node's assistant's tables when it has one; and the lines of the
/// stack's private settings that go with it: the file's revision, and the
/// key the server reads, when Mash's own configuration finds one.
pub(super) fn compose_files(
    base: &str,
    assistant: Option<&NodeAssistant>,
) -> Result<(String, String), AppError> {
    use std::fmt::Write as _;
    let server = match assistant {
        Some(assistant) => format!(
            "{base}{}{}",
            assistant.table(CONTAINER_KEY)?,
            assistant.decisions_table(Some(CONTAINER_DECISIONS_KEY))
        ),
        None => base.to_owned(),
    };
    let revision = blake3::hash(server.as_bytes()).to_hex();
    let mut settings = format!("{CONTAINER_REVISION}={}\n", &revision[..16]);
    if let Some(key) = assistant.and_then(NodeAssistant::key) {
        let _ = writeln!(settings, "{CONTAINER_KEY}={key}");
    }
    if let Some(key) = assistant
        .and_then(|assistant| assistant.decisions.as_ref())
        .and_then(crate::config::Decisions::token)
        .filter(|key| !key.contains(['\n', '\r']))
    {
        let _ = writeln!(settings, "{CONTAINER_DECISIONS_KEY}={key}");
    }
    Ok((server, settings))
}

#[cfg(all(test, unix))]
mod tests;
