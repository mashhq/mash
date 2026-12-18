//! Stable identities and contiguous observed activity within each real topic.
use super::{
    AnalysisPresentation, Error, Periods, PhaseActivity, ProjectPhase, Result, ScoreKind,
    TimelineOptions, Topic, View, Work, admit, bounded, fsum, label, observe,
};
use sha2::{Digest, Sha256};
const HEX: &[u8; 16] = b"0123456789abcdef";

fn override_label<'a>(
    presentation: &'a AnalysisPresentation,
    signature: &str,
    fallback: &'a str,
) -> &'a str {
    presentation
        .labels
        .iter()
        .find(|item| item.signature == signature)
        .map_or(fallback, |item| item.label.as_str())
}

fn topic(
    view: &View<'_>,
    topic: &Topic,
    periods: &Periods,
    options: &TimelineOptions,
    presentation: &AnalysisPresentation,
    live: &mut usize,
    work: &Work<'_>,
) -> Result<Vec<ProjectPhase>> {
    let mut phases = Vec::<ProjectPhase>::new();
    let weights = &view.weights[&topic.id];
    let threshold = topic.qualification.as_ref().map_or(
        {
            if matches!(view.score_kind, ScoreKind::CosineSimilarity) {
                view.provenance.request.controls.category_threshold
            } else {
                0.0
            }
        },
        |qualification| qualification.threshold,
    );
    if !threshold.is_finite() {
        return Err(Error::InvalidTopics("invalid phase threshold"));
    }
    let signature = topic
        .signature
        .as_deref()
        .filter(|signature| !signature.is_empty())
        .unwrap_or(&topic.id);
    for (period, indices) in periods {
        work.check()?;
        let matched: Vec<_> = indices
            .iter()
            .copied()
            .filter(|index| weights[*index] > 0.0 && weights[*index] >= threshold)
            .collect();
        #[expect(
            clippy::cast_precision_loss,
            reason = "source units are bounded to 100000"
        )]
        let (support, total) = (
            if matches!(view.score_kind, ScoreKind::Mixture) {
                fsum::sum(indices.iter().map(|index| weights[*index]), work)?
            } else {
                matched.len() as f64
            },
            indices.len() as f64,
        );
        let share = (support / total).min(1.0);
        if matched.len() < options.min_units as usize || share < options.min_share {
            continue;
        }
        admit(256 + matched.len().saturating_mul(16), live, work)?;
        let activity = PhaseActivity {
            period: period.to_string(),
            end: observe::end(*period, &options.interval)?.to_string(),
            unit_count: matched.len() as u64,
            support,
            share,
        };
        if let Some(phase) = phases
            .last_mut()
            .filter(|phase| phase.end == activity.period)
        {
            phase.end.clone_from(&activity.end);
            phase.activity.push(activity);
            phase.unit_indices.extend(matched);
            continue;
        }
        bounded(phases.len() + 1)?;
        let mut digest = Sha256::new();
        digest.update(signature.as_bytes());
        digest.update([0]);
        digest.update(topic.id.as_bytes());
        digest.update([0]);
        digest.update(activity.period.as_bytes());
        let mut id = String::from("phase-");
        for byte in &digest.finalize()[..12] {
            id.push(char::from(HEX[usize::from(byte >> 4)]));
            id.push(char::from(HEX[usize::from(byte & 15)]));
        }
        let topic_label = override_label(presentation, signature, label(topic, presentation));
        let phase_label = override_label(presentation, &id, topic_label);
        admit(
            512 + signature.len() + topic.id.len() + topic_label.len() + phase_label.len(),
            live,
            work,
        )?;
        phases.push(ProjectPhase {
            id,
            topic_id: topic.id.clone(),
            signature: signature.to_owned(),
            label: phase_label.to_owned(),
            topic_label: topic_label.to_owned(),
            start: activity.period.clone(),
            end: activity.end.clone(),
            unit_indices: matched,
            activity: vec![activity],
        });
    }
    for phase in &mut phases {
        phase.unit_indices.sort_unstable();
        phase.unit_indices.dedup();
    }
    Ok(phases)
}

pub(super) fn build(
    view: &View<'_>,
    periods: &Periods,
    options: &TimelineOptions,
    presentation: &AnalysisPresentation,
    live: &mut usize,
    work: &Work<'_>,
) -> Result<Vec<ProjectPhase>> {
    let mut phases = Vec::new();
    for item in view.visible(presentation) {
        let current = topic(view, item, periods, options, presentation, live, work)?;
        bounded(phases.len().saturating_add(current.len()))?;
        phases.extend(current);
    }
    phases
        .sort_by(|left, right| (&left.start, &left.topic_id).cmp(&(&right.start, &right.topic_id)));
    Ok(phases)
}
