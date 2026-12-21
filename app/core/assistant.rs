//! Access to Mashy's question service and to the models it offers.
//! Every model request goes to the service's gateway with this
//! machine's own credential, and the service sends it on with its own key.
//! No machine holds the model's key. The node's `[assistant]` table, when it
//! has one, still switches Mashy off for this machine; on the person's own
//! computer it is also what the service there is configured from.
use crate::config::{Assistant, ResolvedConfig, SharedConfig};
use crate::shared::protocol::assistant::AssistantStatus;
use crate::{AppError, model::gateway};

mod questions;
pub use questions::{Answer, Outcome, ask};

/// Machine-local, read-only status facts for the service-owned question.
/// Performs no history or model request. Call on the blocking worker.
pub fn local_status(config: &ResolvedConfig) -> crate::shared::protocol::assistant::LocalStatus {
    let queue = config.path.with_file_name("ingestion");
    let pending_sources = mash_protocol::delivery::inspect(&queue)
        .ok()
        .flatten()
        .map(|status| status.pending_sources);
    let watcher_running = crate::watch::service(&config.path)
        .and_then(|watcher| watcher.running)
        .or_else(|| match crate::watch::active(&queue) {
            Ok(running) => Some(running),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        });
    let agents = super::installation::summary(&config.connected_agents).assistant_agents();
    crate::shared::protocol::assistant::LocalStatus {
        watcher_running,
        pending_sources,
        agents,
    }
}

/// The assistant through the service: its gateway's address, this machine's
/// credential and the models the service names. `None` without a service,
/// or when the service makes no model requests for this machine's group.
pub async fn through_service(config: &ResolvedConfig) -> Result<Option<Assistant>, AppError> {
    let Some(shared) = config.shared.as_ref() else {
        return Ok(None);
    };
    let status = crate::shared::client::assistant::status(shared).await?;
    Ok(offered(shared, config.assistant.as_ref(), status))
}

/// The assistant `status` offers, switched off where this machine's own
/// `[assistant]` is.
fn offered(
    shared: &SharedConfig,
    node: Option<&Assistant>,
    status: AssistantStatus,
) -> Option<Assistant> {
    let (Some(model), Some(dialect)) = (status.model, status.dialect) else {
        return None;
    };
    Some(Assistant {
        base_url: gateway::base_url(&shared.api_url, dialect),
        token_env: shared.token_env.clone(),
        model,
        reflection_model: status.reflection_model,
        reflection_max_tokens: status.reflection_max_tokens,
        reasoning_effort: status.reasoning_effort,
        // The service's gateway sets the reasoning it is configured with.
        max_reasoning_tokens: None,
        enabled: status.enabled && node.is_none_or(|node| node.enabled),
        annotate: false,
        annotation_reasoning_effort: None,
        background: None,
        tool_sets: mash_model::assistant_tools::ToolSets::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::protocol::assistant::Dialect;

    fn shared() -> SharedConfig {
        toml::from_str(
            "group_id='personal'\nnode_id='laptop'\napi_url='http://127.0.0.1:8787/'\ntoken_env='MASH_NODE_TOKEN'\n",
        )
        .unwrap()
    }

    fn status(enabled: bool) -> AssistantStatus {
        AssistantStatus {
            enabled,
            model: Some("fixture/chat".into()),
            reflection_model: Some("fixture/writer".into()),
            reflection_max_tokens: Some(30_000),
            reasoning_effort: Some(crate::config::ReasoningEffort::Low),
            dialect: Some(Dialect::Openrouter),
            unavailable: None,
            month: None,
        }
    }

    #[test]
    fn the_service_names_the_models_and_this_machine_sends_only_its_credential() {
        let assistant = offered(&shared(), None, status(true)).unwrap();
        assert_eq!(
            assistant.base_url,
            "http://127.0.0.1:8787/v1/assistant/openrouter"
        );
        assert_eq!(assistant.token_env, "MASH_NODE_TOKEN");
        assert_eq!(assistant.model, "fixture/chat");
        assert_eq!(assistant.reflection_model(), "fixture/writer");
        assert_eq!(assistant.reflection_max_tokens(), 30_000);
        assert!(assistant.enabled && !assistant.annotate);
        assistant.validate().unwrap();
        // The node's own switch still turns it off here, and a service that
        // makes no requests for this group offers none.
        let node: Assistant = toml::from_str(
            "base_url='https://models.example.com/v1'\ntoken_env='MASH_MODEL_KEY'\nmodel='mine'\nenabled=false\n",
        )
        .unwrap();
        assert!(
            !offered(&shared(), Some(&node), status(true))
                .unwrap()
                .enabled
        );
        assert!(!offered(&shared(), None, status(false)).unwrap().enabled);
        let mut unoffered = status(false);
        unoffered.model = None;
        assert!(offered(&shared(), None, unoffered).is_none());
    }
}
