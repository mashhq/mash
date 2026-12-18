//! Summary and word-cloud tables keep model evidence and weights unchanged.
use super::{
    AnalysisPresentation, Chart, ChartKind, ChartOrientation, Column, Error, Result,
    ResultProvenance, ResultSet, Scalar, ScoreKind, Unit, View, Work, bounds, label,
};
use mash_protocol::insights::analysis::TermBasis;

pub(super) fn column(name: &str, kind: &str) -> Column {
    Column {
        name: name.to_owned(),
        kind: kind.to_owned(),
    }
}

pub(super) fn hint(
    kind: ChartKind,
    x: &str,
    y: &str,
    color: &str,
    title: &str,
    domain: Vec<String>,
) -> Chart {
    Chart {
        kind,
        x: x.to_owned(),
        y: Some(y.to_owned()),
        color: Some(color.to_owned()),
        color_domain: Some(domain),
        title: Some(title.to_owned()),
        x_end: None,
        facet: None,
        layout: None,
        orientation: Some(ChartOrientation::Vertical),
        tooltip: None,
        bins: None,
        overflow: Some(false),
        normalize: None,
        x_title: None,
        y_title: None,
    }
}

pub(super) fn build(
    view: &View<'_>,
    columns: Vec<Column>,
    rows: Vec<Vec<Scalar>>,
    chart: Chart,
    presentation: &AnalysisPresentation,
    warnings: Vec<String>,
    work: &Work<'_>,
) -> Result<ResultSet> {
    work.check()?;
    chart
        .validate_rows(&columns, &rows)
        .map_err(|_| Error::Invalid("invalid derived chart"))?;
    let mut provenance = view.provenance.clone();
    provenance.presentation = presentation.clone();
    let result = ResultSet {
        columns,
        rows,
        truncated: false,
        provenance: ResultProvenance::Analysis(Box::new(provenance)),
        visualization: Some(chart),
        warnings,
    };
    bounds::response(
        &result,
        view.provenance.request.limits.max_response_bytes,
        work,
    )?;
    Ok(result)
}

pub(super) fn table(
    view: &View<'_>,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let counts = !matches!(view.score_kind, ScoreKind::Mixture);
    let value = if counts {
        "matched_units"
    } else {
        "weighted_units"
    };
    let text_bytes = view
        .visible(presentation)
        .map(|topic| {
            topic
                .id
                .len()
                .saturating_add(label(topic, presentation).len().saturating_mul(2))
        })
        .sum();
    bounds::rows(view, view.topics.len(), text_bytes, presentation, work)?;
    let mut rows = Vec::new();
    let mut domain = Vec::new();
    for topic in view.visible(presentation) {
        work.check()?;
        let label = label(topic, presentation).to_owned();
        domain.push(label.clone());
        let weight = if counts {
            topic
                .matched_units
                .map(|count| {
                    i64::try_from(count)
                        .map(Scalar::Integer)
                        .map_err(|_| Error::Invalid("topic count exceeds signed row integer"))
                })
                .transpose()?
                .unwrap_or(Scalar::Null)
        } else {
            match topic.weighted_units {
                Some(weight) if weight.is_finite() => Scalar::Number(weight),
                Some(_) => return Err(Error::Invalid("nonfinite topic weight")),
                None => Scalar::Null,
            }
        };
        rows.push(vec![
            Scalar::Text(topic.id.clone()),
            Scalar::Text(label),
            weight,
        ]);
    }
    let mut chart = hint(ChartKind::Bar, "label", value, "label", "Themes", domain);
    chart.y_title = Some(
        match (view.unit, counts) {
            (Unit::Chat, true) => "Chats",
            (Unit::Turn, true) => "Turns",
            (Unit::Chat, false) => "Chat contribution",
            (Unit::Turn, false) => "Turn contribution",
        }
        .to_owned(),
    );
    build(
        view,
        vec![
            column("topic_id", "VARCHAR"),
            column("label", "VARCHAR"),
            column(value, if counts { "BIGINT" } else { "DOUBLE" }),
        ],
        rows,
        chart,
        presentation,
        Vec::new(),
        work,
    )
}

pub(super) fn wordcloud(
    view: &View<'_>,
    topic_id: &str,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let topic = view
        .topics
        .iter()
        .find(|topic| topic.id == topic_id)
        .ok_or(Error::UnknownTopic)?;
    if topic.terms.is_empty() {
        return Err(Error::TermsUnavailable {
            filtered: !matches!(view.score_kind, ScoreKind::Mixture)
                || !view
                    .provenance
                    .request
                    .controls
                    .label_exclude_terms
                    .is_empty()
                || view.provenance.request.controls.label_exclude_paths,
        });
    }
    let text_bytes = topic
        .terms
        .iter()
        .map(|term| term.term.len().saturating_add(topic.id.len()))
        .sum();
    bounds::rows(view, topic.terms.len(), text_bytes, presentation, work)?;
    let mut rows = Vec::new();
    for term in &topic.terms {
        work.check()?;
        if !term.weight.is_finite() || !(0.0..=1.0).contains(&term.weight) || term.weight == 0.0 {
            return Err(Error::Invalid("invalid measured topic term"));
        }
        rows.push(vec![
            Scalar::Text(term.term.clone()),
            Scalar::Number(term.weight),
            Scalar::Text(topic.id.clone()),
        ]);
    }
    let chart = hint(
        ChartKind::Wordcloud,
        "term",
        "weight",
        "topic_id",
        label(topic, presentation),
        view.topics.iter().map(|topic| topic.id.clone()).collect(),
    );
    let mut warnings = vec!["Word placement can vary with the renderer and fonts. Terms that do not fit remain available in the table.".to_owned()];
    if matches!(topic.term_basis, TermBasis::MergedStoredTerms) {
        warnings.push("These terms aggregate the stored terms of merged topics, weighted by their support. Full original vocabularies are unavailable.".to_owned());
    }
    build(
        view,
        vec![
            column("term", "VARCHAR"),
            column("weight", "DOUBLE"),
            column("topic_id", "VARCHAR"),
        ],
        rows,
        chart,
        presentation,
        warnings,
        work,
    )
}
