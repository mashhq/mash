//! Timeline heap retained by the presented category result.
use super::{Count, Result};
use mash_protocol::insights::analysis::ProjectTimeline;

pub(super) fn count(value: &ProjectTimeline, count: &mut Count<'_, '_>) -> Result<()> {
    count.add(size_of_val(value))?;
    count.text(&value.run_id)?;
    count.vector(&value.phases)?;
    for phase in &value.phases {
        for text in [
            &phase.id,
            &phase.topic_id,
            &phase.signature,
            &phase.label,
            &phase.topic_label,
            &phase.start,
            &phase.end,
        ] {
            count.text(text)?;
        }
        count.vector(&phase.unit_indices)?;
        count.vector(&phase.activity)?;
        for activity in &phase.activity {
            count.text(&activity.period)?;
            count.text(&activity.end)?;
        }
    }
    count.vector(&value.markers)?;
    for marker in &value.markers {
        count.text(&marker.period)?;
        count.text(&marker.from_topic_id)?;
        count.text(&marker.to_topic_id)?;
        count.vector(&marker.unit_indices)?;
    }
    count.vector(&value.gaps)?;
    for gap in &value.gaps {
        count.text(&gap.start)?;
        count.text(&gap.end)?;
    }
    count.vector(&value.activity)?;
    for activity in &value.activity {
        count.text(&activity.period)?;
        count.text(&activity.end)?;
    }
    count.optional(value.coverage.start.as_ref())?;
    count.optional(value.coverage.end.as_ref())?;
    count.strings(&value.warnings)?;
    count.provenance(&value.provenance)
}
