//! Cluster charts preserve fitted coordinates and source-qualified sampling.
#[cfg(test)]
mod tests;

use super::{
    AnalysisPresentation, AnalysisResult, Chart, ChartKind, Error, Member, Provenance, Result,
    ResultProvenance, ResultSet, Scalar, Unit, Work, bounds, charts,
};
use mash_protocol::insights::{ChartLayout, analysis::Cluster};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

struct View<'a> {
    unit: Unit,
    groups: &'a [Cluster],
    members: &'a [Member],
    ungrouped: u64,
    provenance: &'a Provenance,
    charts: &'a BTreeMap<String, ResultSet>,
    fitted: bool,
}

impl<'a> View<'a> {
    fn new(result: &'a AnalysisResult) -> Result<Self> {
        let AnalysisResult::Clusters {
            unit,
            clusters,
            membership,
            ungrouped_count,
            provenance,
            charts,
            projection,
            ..
        } = result
        else {
            return Err(Error::Invalid(
                "cluster presentation requires a clusters result",
            ));
        };
        Ok(Self {
            unit: *unit,
            groups: clusters,
            members: membership,
            ungrouped: *ungrouped_count,
            provenance,
            charts,
            fitted: projection.fitted,
        })
    }

    fn presentation(
        &self,
        requested: Option<&AnalysisPresentation>,
    ) -> Result<AnalysisPresentation> {
        let stored = self
            .charts
            .get("summary")
            .and_then(|summary| match &summary.provenance {
                ResultProvenance::Analysis(provenance) => Some(&provenance.presentation),
                ResultProvenance::Query(_) => None,
            });
        let selected = requested.or(stored).cloned().unwrap_or_default();
        selected
            .validate()
            .map_err(|_| Error::Invalid("invalid analysis presentation"))?;
        if selected
            .labels
            .iter()
            .any(|entry| super::blank(&entry.signature) || super::blank(&entry.label))
            || selected
                .word_colors
                .iter()
                .any(|entry| super::blank(&entry.term))
        {
            return Err(Error::Invalid("blank analysis presentation text"));
        }
        Ok(selected)
    }

    fn label<'b>(group: &'b Cluster, presentation: &'b AnalysisPresentation) -> &'b str {
        group
            .signature
            .as_ref()
            .and_then(|signature| {
                presentation
                    .labels
                    .iter()
                    .find(|entry| entry.signature == *signature)
            })
            .map_or(group.label.as_str(), |entry| entry.label.as_str())
    }

    fn build(
        &self,
        columns: Vec<super::Column>,
        rows: Vec<Vec<Scalar>>,
        chart: Chart,
        presentation: &AnalysisPresentation,
        work: &Work<'_>,
    ) -> Result<ResultSet> {
        work.check()?;
        chart
            .validate_rows(&columns, &rows)
            .map_err(|_| Error::Invalid("invalid derived cluster chart"))?;
        let mut provenance = self.provenance.clone();
        provenance.presentation = presentation.clone();
        let result = ResultSet {
            columns,
            rows,
            truncated: false,
            provenance: ResultProvenance::Analysis(Box::new(provenance)),
            visualization: Some(chart),
            warnings: Vec::new(),
        };
        bounds::response(
            &result,
            self.provenance.request.limits.max_response_bytes,
            work,
        )?;
        Ok(result)
    }
}

fn summary(
    view: &View<'_>,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let mut rows = Vec::new();
    for group in view.groups {
        work.check()?;
        rows.push(vec![
            Scalar::Text(group.id.clone()),
            Scalar::Text(View::label(group, presentation).to_owned()),
            integer(group.unit_count)?,
        ]);
    }
    if view.ungrouped > 0 && presentation.show_ungrouped {
        rows.push(vec![
            Scalar::Null,
            Scalar::Text("Ungrouped".to_owned()),
            integer(view.ungrouped)?,
        ]);
    }
    let domain = rows
        .iter()
        .filter_map(|row| match &row[1] {
            Scalar::Text(label) => Some(label.clone()),
            _ => None,
        })
        .collect();
    let mut chart = charts::hint(
        ChartKind::Bar,
        "label",
        "unit_count",
        "label",
        "Related chats",
        domain,
    );
    chart.y_title = Some(
        match view.unit {
            Unit::Chat => "Chats",
            Unit::Turn => "Turns",
        }
        .to_owned(),
    );
    view.build(
        vec![
            charts::column("cluster_id", "VARCHAR"),
            charts::column("label", "VARCHAR"),
            charts::column("unit_count", "BIGINT"),
        ],
        rows,
        chart,
        presentation,
        work,
    )
}

fn integer(value: u64) -> Result<Scalar> {
    i64::try_from(value)
        .map(Scalar::Integer)
        .map_err(|_| Error::Invalid("cluster count exceeds signed row integer"))
}

#[derive(Clone, Copy)]
enum Layout {
    Map,
    Groups,
}

fn map(
    view: &View<'_>,
    presentation: &AnalysisPresentation,
    maximum: usize,
    seed: u32,
    layout: Layout,
    work: &Work<'_>,
) -> Result<ResultSet> {
    if !(1..=10_000).contains(&maximum) {
        return Err(Error::Invalid("map limit must be 1 through 10000"));
    }
    let regions = matches!(layout, Layout::Groups);
    let mut selected = Vec::new();
    let prefix = format!("{seed}:");
    for member in view.members {
        work.check()?;
        if !regions && !presentation.show_ungrouped && member.cluster_id.is_none() {
            continue;
        }
        let mut hash = Sha256::new();
        hash.update(prefix.as_bytes());
        hash.update(
            serde_json::to_vec(&member.reference)
                .map_err(|_| Error::Invalid("invalid map reference"))?,
        );
        selected.push((<[u8; 32]>::from(hash.finalize()), member));
    }
    // Stable ordering preserves original membership order on identical keys.
    selected.sort_by_key(|(digest, _)| *digest);
    work.check()?;
    let truncated = selected.len() > maximum;
    selected.truncate(maximum);
    let mut rows = Vec::new();
    for (_, member) in selected {
        work.check()?;
        // Groups sample includes noise before hiding it; map samples after.
        if regions && !presentation.show_ungrouped && member.cluster_id.is_none() {
            continue;
        }
        let label = member
            .cluster_id
            .as_ref()
            .and_then(|id| view.groups.iter().find(|group| group.id == *id))
            .map_or("Ungrouped", |group| View::label(group, presentation));
        rows.push(vec![
            number(member.x)?,
            number(member.y)?,
            text(member.cluster_id.as_deref()),
            Scalar::Text(label.to_owned()),
            Scalar::Text(member.reference.source_id.clone()),
            Scalar::Text(member.reference.chat_id.clone()),
            text(member.reference.turn_id.as_deref()),
            Scalar::Text(member.title.clone()),
        ]);
    }
    let mut chart = charts::hint(
        ChartKind::Scatter,
        "x",
        "y",
        "cluster_id",
        "Related chats",
        view.groups.iter().map(|group| group.id.clone()).collect(),
    );
    chart.layout = regions.then_some(ChartLayout::Regions);
    let mut result = view.build(
        [
            ("x", "DOUBLE"),
            ("y", "DOUBLE"),
            ("cluster_id", "VARCHAR"),
            ("label", "VARCHAR"),
            ("source_id", "VARCHAR"),
            ("chat_id", "VARCHAR"),
            ("turn_id", "VARCHAR"),
            ("title", "VARCHAR"),
        ]
        .into_iter()
        .map(|(name, kind)| charts::column(name, kind))
        .collect(),
        rows,
        chart,
        presentation,
        work,
    )?;
    result.truncated = truncated;
    if !regions && !view.fitted {
        result.warnings.push("This selection has too few distinct points for the chosen map. Point positions carry no similarity meaning.".to_owned());
    }
    Ok(result)
}

fn number(value: Option<f64>) -> Result<Scalar> {
    match value {
        Some(value) if value.is_finite() => Ok(Scalar::Number(value)),
        Some(_) => Err(Error::Invalid("nonfinite map coordinate")),
        None => Ok(Scalar::Null),
    }
}
fn text(value: Option<&str>) -> Scalar {
    value.map_or(Scalar::Null, |value| Scalar::Text(value.to_owned()))
}

/// No fitting, membership changes or coordinate recomputation occur here.
pub(in super::super) fn with_presentation(
    result: &AnalysisResult,
    requested: Option<&AnalysisPresentation>,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    let view = View::new(result)?;
    let bytes = bounds::input(result, work)?;
    let presentation = view.presentation(requested)?;
    let display = bounds::presentation(&presentation, work)?;
    // Original, immutable copy, three provenance copies, sorting scratch and
    // both bounded map row buffers coexist. Serialization factors conservatively
    // include row text/labels and owned tree/Vec overhead before any such copies.
    work.allocation(
        bytes
            .saturating_mul(64)
            .saturating_add(display.saturating_mul(64))
            .saturating_add(view.members.len().saturating_mul(128))
            .saturating_add(view.members.len().min(2000).saturating_mul(4096)),
    )?;
    let mut charts = BTreeMap::new();
    charts.insert("summary".to_owned(), summary(&view, &presentation, work)?);
    charts.insert(
        "groups".to_owned(),
        map(
            &view,
            &presentation,
            2000,
            view.provenance.request.seed,
            Layout::Groups,
            work,
        )?,
    );
    charts.insert(
        "map".to_owned(),
        map(
            &view,
            &presentation,
            2000,
            view.provenance.request.seed,
            Layout::Map,
            work,
        )?,
    );
    let mut copy = result.clone();
    if let AnalysisResult::Clusters { charts: target, .. } = &mut copy {
        *target = charts;
    }
    bounds::response(
        &copy,
        view.provenance.request.limits.max_response_bytes,
        work,
    )?;
    Ok(copy)
}
