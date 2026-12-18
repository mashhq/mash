//! Shared canonical selection mapping and non-reflection execution checks.
use super::{AcknowledgementMode, GroupCount, Options, Text, TopicAlgorithm, Unit};
use crate::AppError;

#[cfg(test)]
#[path = "analysis_validation_tests.rs"]
mod tests;

pub fn selection(options: &Options) -> std::result::Result<crate::analytics::Selection, AppError> {
    let input = &options.selection;
    let timestamp = |value: &str| {
        value
            .parse::<jiff::Timestamp>()
            .map(jiff::Timestamp::as_millisecond)
            .map_err(|_| AppError::usage("analysis dates must include a valid time zone"))
    };
    let selection = crate::analytics::Selection {
        text: Some(match options.text {
            Text::User => crate::analytics::Text::User,
            Text::Dialogue => crate::analytics::Text::Dialogue,
        }),
        chats: input.chats.as_ref().map(|items| {
            items
                .iter()
                .map(|item| crate::analytics::ChatRef {
                    source_id: item.source_id.clone(),
                    chat_id: item.chat_id.clone(),
                })
                .collect()
        }),
        turns: input.turns.as_ref().map(|items| {
            items
                .iter()
                .map(|item| crate::analytics::TurnRef {
                    source_id: item.source_id.clone(),
                    chat_id: item.chat_id.clone(),
                    turn_id: item.turn_id.clone(),
                })
                .collect()
        }),
        start: input.start.as_deref().map(timestamp).transpose()?,
        end: input.end.as_deref().map(timestamp).transpose()?,
        projects: input.projects.clone(),
        agents: input.agents.clone(),
        exporters: input.exporters.clone(),
        sources: input.sources.clone(),
        exclude_subagents: input.exclude_subagents || options.controls.exclude_subagents,
        topics: input.topics.clone(),
        subjects: input.subjects.clone(),
    };
    selection.validate()?;
    Ok(selection)
}

pub fn validate(options: &Options) -> std::result::Result<(), AppError> {
    if options
        .time_zone
        .as_deref()
        .is_some_and(|name| !mash_model::platform::time_zone::is_time_zone(name))
    {
        return Err(AppError::usage(
            "time_zone must be an IANA time zone name such as \"Europe/Berlin\" or \"UTC\"",
        ));
    }
    if let Some(timeline) = &options.timeline {
        timeline.validate(options.action)?;
    }
    if !(1..=100_000).contains(&options.limits.max_units)
        || !(1..=64_000_000).contains(&options.limits.max_text_bytes)
        || !(1..=120_000).contains(&options.limits.timeout_ms)
        || !(1024..=16_000_000).contains(&options.limits.max_response_bytes)
        || matches!(options.topic_count, GroupCount::Fixed(value) if !(1..=50).contains(&value))
        || matches!(options.group_count, GroupCount::Fixed(value) if !(1..=50).contains(&value))
        || options
            .sample_size
            .is_some_and(|value| !(1..=100_000).contains(&value))
        || (options.selection.turns.is_some() && options.unit != Unit::Turn)
        || (options.controls.acknowledgement_mode == AcknowledgementMode::Context
            && options.unit != Unit::Turn)
    {
        return Err(AppError::usage("invalid analytical selection or limits"));
    }
    if matches!(options.topic_count, GroupCount::Automatic(_))
        && options.controls.topic_algorithm != TopicAlgorithm::Bertopic
        && options.controls.categories.is_empty()
    {
        return Err(AppError::usage(
            "automatic topic counts require BERTopic or supplied categories",
        ));
    }
    options
        .controls
        .validate(options.action, &options.group_count)?;
    selection(options).map(|_| ())
}
