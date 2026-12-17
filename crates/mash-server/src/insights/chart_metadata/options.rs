use super::{controls::Controls, selection::AnalysisScope};
use mash_protocol::insights::analysis::{self, AcknowledgementMode, Action, GroupCount, Unit};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Options {
    action: Action,
    #[serde(default)]
    unit: Unit,
    #[serde(default)]
    text: analysis::Text,
    #[serde(default, deserialize_with = "super::objects::one")]
    selection: AnalysisScope,
    sample_size: Option<u32>,
    #[serde(default)]
    seed: u32,
    #[serde(default, deserialize_with = "super::objects::one")]
    limits: analysis::Limits,
    #[serde(default = "topics")]
    topic_count: GroupCount,
    #[serde(default)]
    group_count: GroupCount,
    #[serde(default, deserialize_with = "super::objects::one")]
    embeddings: analysis::Embeddings,
    #[serde(default, deserialize_with = "super::objects::one")]
    controls: Controls,
    #[serde(default, deserialize_with = "super::objects::optional")]
    timeline: Option<analysis::TimelineOptions>,
    time_zone: Option<String>,
}

fn topics() -> GroupCount {
    GroupCount::Fixed(8)
}

impl Options {
    pub(super) fn validate(&self) -> Result<(), ()> {
        let controls = &self.controls.0;
        if self.action.reflects()
            || !(1..=100_000).contains(&self.limits.max_units)
            || !(1..=64_000_000).contains(&self.limits.max_text_bytes)
            || !(1..=120_000).contains(&self.limits.timeout_ms)
            || !(1024..=16_000_000).contains(&self.limits.max_response_bytes)
            || self
                .sample_size
                .is_some_and(|count| !(1..=100_000).contains(&count))
            || matches!(self.topic_count, GroupCount::Fixed(count) if !(1..=50).contains(&count))
            || matches!(self.group_count, GroupCount::Fixed(count) if !(1..=50).contains(&count))
            || (self.selection.turns.is_some() && self.unit != Unit::Turn)
            || (controls.acknowledgement_mode == AcknowledgementMode::Context
                && self.unit != Unit::Turn)
            || (matches!(self.topic_count, GroupCount::Automatic(_))
                && controls.topic_algorithm != analysis::TopicAlgorithm::Bertopic
                && controls.categories.is_empty())
            || self.time_zone.as_ref().is_some_and(|name| {
                // Historical ZoneInfo aliases remain descriptive metadata.
                // Never resolve platform files or widen canonical settings.
                let iana = name
                    .strip_prefix("posix/")
                    .or_else(|| name.strip_prefix("right/"))
                    .unwrap_or(name);
                name.chars().count() > 128
                    || (name != "localtime" && !mash_model::platform::time_zone::is_time_zone(iana))
            })
        {
            return Err(());
        }
        self.selection.validate()?;
        self.controls.validate(self.action, &self.group_count)?;
        if let Some(timeline) = &self.timeline {
            timeline.validate(self.action).map_err(|_| ())?;
        }
        Ok(())
    }
}
