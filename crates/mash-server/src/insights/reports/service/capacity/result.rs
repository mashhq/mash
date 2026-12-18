//! Shared `ResultSet` storage; no owned metadata copies or serialized-size proxy.
use super::{Result, Work};
use mash_protocol::{
    analytics::Scalar,
    insights::{Provenance, ResultSet},
};

fn strings(values: &Vec<String>) -> usize {
    values
        .capacity()
        .saturating_mul(size_of::<String>())
        .saturating_add(values.iter().map(String::capacity).sum::<usize>())
}
fn parameters(values: &std::collections::BTreeMap<String, Scalar>) -> usize {
    values
        .len()
        .saturating_add(1)
        .saturating_mul(12 * size_of::<(String, Scalar)>() + 256)
        .saturating_add(values.iter().fold(0_usize, |bytes, (key, value)| {
            bytes
                .saturating_add(key.capacity())
                .saturating_add(match value {
                    Scalar::Text(text) => text.capacity(),
                    _ => 0,
                })
        }))
}
fn scope(value: &mash_protocol::analytics::QueryScope) -> usize {
    let mut bytes = 0_usize;
    for values in [
        &value.projects,
        &value.exporters,
        &value.sources,
        &value.topics,
        &value.subjects,
    ]
    .into_iter()
    .flatten()
    {
        bytes = bytes.saturating_add(strings(values));
    }
    if let Some(agents) = &value.agents {
        bytes = bytes.saturating_add(
            agents
                .capacity()
                .saturating_mul(size_of::<mash_model::provider::Provider>()),
        );
    }
    if let Some(chats) = &value.chats {
        bytes = bytes.saturating_add(
            chats
                .capacity()
                .saturating_mul(size_of::<mash_protocol::analytics::ChatRef>()),
        );
        for chat in chats {
            bytes = bytes
                .saturating_add(chat.source_id.capacity())
                .saturating_add(chat.chat_id.capacity());
        }
    }
    if let Some(turns) = &value.turns {
        bytes = bytes.saturating_add(
            turns
                .capacity()
                .saturating_mul(size_of::<mash_protocol::analytics::TurnRef>()),
        );
        for turn in turns {
            bytes = bytes
                .saturating_add(turn.source_id.capacity())
                .saturating_add(turn.chat_id.capacity())
                .saturating_add(turn.turn_id.capacity());
        }
    }
    bytes
}
fn sources(values: &Vec<mash_protocol::analytics::Source>) -> usize {
    values
        .capacity()
        .saturating_mul(size_of::<mash_protocol::analytics::Source>())
        .saturating_add(values.iter().fold(0_usize, |bytes, value| {
            bytes
                .saturating_add(value.id.capacity())
                .saturating_add(value.node.capacity())
                .saturating_add(value.record_revision.capacity())
        }))
}

pub(in crate::insights::reports::service) fn result(
    value: &ResultSet,
    work: &Work<'_>,
) -> Result<usize> {
    let mut bytes = size_of_val(value)
        .saturating_add(
            value
                .columns
                .capacity()
                .saturating_mul(size_of::<mash_protocol::analytics::Column>()),
        )
        .saturating_add(
            value
                .rows
                .capacity()
                .saturating_mul(size_of::<Vec<Scalar>>()),
        )
        .saturating_add(strings(&value.warnings));
    for column in &value.columns {
        bytes = bytes
            .saturating_add(column.name.capacity())
            .saturating_add(column.kind.capacity());
    }
    for row in &value.rows {
        work.check()?;
        bytes = bytes.saturating_add(row.capacity().saturating_mul(size_of::<Scalar>()));
        for scalar in row {
            if let Scalar::Text(text) = scalar {
                bytes = bytes.saturating_add(text.capacity());
            }
        }
        work.allocation(bytes)?;
    }
    // Chart ownership is counted with the existing actual Query walker.
    if let Some(chart) = &value.visualization {
        bytes = bytes.saturating_add(chart.x.capacity());
        for text in [
            &chart.y,
            &chart.x_end,
            &chart.color,
            &chart.title,
            &chart.facet,
            &chart.x_title,
            &chart.y_title,
        ]
        .into_iter()
        .flatten()
        {
            bytes = bytes.saturating_add(text.capacity());
        }
        for values in [&chart.color_domain, &chart.tooltip].into_iter().flatten() {
            bytes = bytes.saturating_add(strings(values));
        }
        if let Some(bins) = &chart.bins {
            bytes = bytes.saturating_add(bins.capacity().saturating_mul(size_of::<f64>()));
        }
    }
    bytes = bytes.saturating_add(provenance(&value.provenance, work)?);
    work.allocation(bytes)?;
    Ok(bytes)
}

fn provenance(value: &Provenance, work: &Work<'_>) -> Result<usize> {
    Ok(match value {
        Provenance::Query(query) => size_of_val(query.as_ref())
            .saturating_add(query.source_revision.capacity())
            .saturating_add(sources(&query.sources))
            .saturating_add(query.sql.capacity())
            .saturating_add(parameters(&query.parameters))
            .saturating_add(query.executed_at.capacity())
            .saturating_add(query.scope.as_ref().map_or(0, scope))
            .saturating_add(
                query
                    .coverage
                    .capacity()
                    .saturating_mul(size_of::<mash_protocol::analytics::FieldCoverage>()),
            )
            .saturating_add(
                query
                    .coverage
                    .iter()
                    .map(|row| row.field.capacity())
                    .sum::<usize>(),
            ),
        Provenance::Analysis(analysis) => {
            let mut retained = size_of_val(analysis.as_ref())
                .saturating_add(crate::insights::reports::bounds::options(
                    &analysis.request,
                    work,
                )?)
                .saturating_add(sources(&analysis.sources))
                .saturating_add(analysis.scope.as_ref().map_or(0, scope));
            for value in [
                &analysis.source_revision,
                &analysis.executed_at,
                &analysis.run_id,
                &analysis.input_fingerprint,
                &analysis.algorithm,
                &analysis.recipe,
                &analysis.device,
                &analysis.precision,
            ] {
                retained = retained.saturating_add(value.capacity());
            }
            for value in [&analysis.embedding_model, &analysis.embedding_recipe]
                .into_iter()
                .flatten()
            {
                retained = retained.saturating_add(value.capacity());
            }
            retained = retained.saturating_add(
                analysis
                    .software
                    .len()
                    .saturating_add(1)
                    .saturating_mul(12 * size_of::<(String, String)>() + 256),
            );
            for (key, value) in &analysis.software {
                retained = retained
                    .saturating_add(key.capacity())
                    .saturating_add(value.capacity());
            }
            retained =
                retained
                    .saturating_add(analysis.presentation.labels.capacity().saturating_mul(
                        size_of::<mash_protocol::insights::analysis::DisplayLabel>(),
                    ))
                    .saturating_add(
                        analysis
                            .presentation
                            .word_colors
                            .capacity()
                            .saturating_mul(
                                size_of::<mash_protocol::insights::analysis::WordColor>(),
                            ),
                    );
            for label in &analysis.presentation.labels {
                retained = retained
                    .saturating_add(label.signature.capacity())
                    .saturating_add(label.label.capacity());
            }
            for color in &analysis.presentation.word_colors {
                retained = retained
                    .saturating_add(color.term.capacity())
                    .saturating_add(color.color.capacity());
            }
            retained = retained.saturating_add(
                analysis
                    .topic_merges
                    .capacity()
                    .saturating_mul(size_of::<mash_protocol::insights::analysis::TopicMerge>()),
            );
            for merge in &analysis.topic_merges {
                retained = retained
                    .saturating_add(merge.parent_run_id.capacity())
                    .saturating_add(merge.merged_topic_id.capacity())
                    .saturating_add(merge.label.capacity())
                    .saturating_add(strings(&merge.topic_ids));
            }
            retained
        }
    })
}
