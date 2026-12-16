//! Native model identities retain their source enum namespace when no ID exists.
use super::proto;
use crate::tools::ModelAttribution;

pub fn model(metadata: Option<&proto::StepMetadata>) -> Option<ModelAttribution> {
    let metadata = metadata?;
    let name = metadata.model_info.as_ref().and_then(|model| {
        ModelAttribution::observed(Some(&model.chat_model_name))
            .or_else(|| ModelAttribution::observed(Some(&model.model_name)))
    });
    let observed = name
        .and_then(|model| model.observed)
        .or_else(|| enum_id("model", metadata.generator_model));
    let requested = metadata
        .requested_model
        .as_ref()
        .and_then(|model| match model.choice {
            Some(proto::ModelChoice::Model(value)) => enum_id("model", value),
            Some(proto::ModelChoice::Alias(value)) => enum_id("alias", value),
            None => None,
        });
    (observed.is_some() || requested.is_some()).then_some(ModelAttribution {
        observed,
        requested,
    })
}

fn enum_id(kind: &str, value: i32) -> Option<String> {
    // Enum zero is UNSPECIFIED. Preserve unknown future values without
    // substituting a friendly display name or a guessed provider model.
    (value > 0).then(|| format!("antigravity:{kind}:{value}"))
}
