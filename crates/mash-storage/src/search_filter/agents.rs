//! Alternatives in the dashboard's single agent picker.
use super::{Filter, Provider};
use crate::AppError;
use serde::{Deserialize, Serialize};

/// Native providers and named exporters are alternatives within this choice.
/// The separate `provider` and `exporter` selectors still intersect normally.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Agents {
    pub providers: Vec<Provider>,
    pub exporters: Vec<String>,
}

impl Agents {
    pub fn predicate(&self) -> Filter {
        Filter::Any(vec![
            Filter::Provider(self.providers.clone()),
            Filter::Exporter(self.exporters.clone()),
        ])
    }

    pub fn validate(&self) -> Result<(), AppError> {
        self.predicate().validate()
    }

    pub fn matches(&self, provider: Provider, chat: &str) -> bool {
        self.providers.contains(&provider)
            || provider
                .exporter(chat)
                .is_some_and(|name| self.exporters.iter().any(|wanted| wanted == name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_and_exported_agents_are_alternatives() {
        let agents = Agents {
            providers: vec![Provider::Codex],
            exporters: vec!["reference".into()],
        };
        agents.validate().unwrap();
        assert!(agents.matches(Provider::Codex, "native"));
        assert!(agents.matches(Provider::Custom, "custom:reference:same"));
        assert!(!agents.matches(Provider::Custom, "custom:other:same"));
        assert!(!agents.matches(Provider::ClaudeCode, "native"));
        assert!(!Agents::default().matches(Provider::Codex, "native"));
    }
}
