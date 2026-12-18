//! Concrete owned Definition capacities, including unused vector/string space.
use super::{Definition, Result, Saved, Work};
use mash_protocol::{
    analytics::{QueryScope, Scalar},
    insights::{Chart, analysis},
};

struct Count<'a, 'b> {
    bytes: usize,
    work: &'a Work<'b>,
}
impl Count<'_, '_> {
    fn add(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        self.work.allocation(self.bytes)?;
        Ok(())
    }
    fn text(&mut self, value: &String) -> Result<()> {
        self.add(value.capacity())
    }
    fn optional(&mut self, value: Option<&String>) -> Result<()> {
        if let Some(value) = value {
            self.text(value)?;
        }
        Ok(())
    }
    fn vector<T>(&mut self, value: &Vec<T>) -> Result<()> {
        self.add(value.capacity().saturating_mul(size_of::<T>()))
    }
    fn strings(&mut self, values: &Vec<String>) -> Result<()> {
        self.vector(values)?;
        for value in values {
            self.text(value)?;
        }
        Ok(())
    }
    fn list(&mut self, values: Option<&Vec<String>>) -> Result<()> {
        if let Some(values) = values {
            self.strings(values)?;
        }
        Ok(())
    }
}

pub(in crate::insights) fn saved(value: &Saved, work: &Work<'_>) -> Result<usize> {
    // Store outputs always have result=None. Already admitted query results
    // remain the caller's responsibility through refreshed_definition.
    let mut counter = Count {
        bytes: size_of::<Saved>(),
        work,
    };
    counter.text(&value.id)?;
    counter.text(&value.created_at)?;
    counter.text(&value.updated_at)?;
    definition_heap(&value.definition, &mut counter)?;
    Ok(counter.bytes)
}

pub(super) fn definition(value: &Definition, work: &Work<'_>) -> Result<usize> {
    let mut counter = Count {
        bytes: size_of::<Definition>(),
        work,
    };
    definition_heap(value, &mut counter)?;
    Ok(counter.bytes)
}

fn definition_heap(value: &Definition, count: &mut Count<'_, '_>) -> Result<()> {
    count.text(&value.name)?;
    count.text(&value.collection)?;
    count.optional(value.sql.as_ref())?;
    count.text(&value.time_zone)?;
    count.list(value.nodes.as_ref())?;
    if let Some(scope) = &value.selection {
        scope_heap(scope, count)?;
    }
    if let Some(options) = &value.analysis {
        options_heap(options, count)?;
    }
    let parameters = &value.parameters;
    // BTreeMap exposes no capacity; charge an entire maximum-sized node per
    // entry plus an empty root, covering partial node occupancy after edits.
    count.add(
        parameters
            .len()
            .saturating_add(1)
            .saturating_mul(12 * size_of::<(String, Scalar)>() + 256),
    )?;
    for (name, value) in parameters {
        count.text(name)?;
        if let Scalar::Text(text) = value {
            count.text(text)?;
        }
    }
    if let Some(mash_protocol::insights::reports::Period::Fixed { start, end }) = &value.period {
        count.text(start)?;
        count.text(end)?;
    }
    if let Some(chart) = &value.chart {
        chart_heap(chart, count)?;
    }
    let presentation = &value.analysis_presentation;
    count.vector(&presentation.labels)?;
    for label in &presentation.labels {
        count.text(&label.signature)?;
        count.text(&label.label)?;
    }
    count.vector(&presentation.word_colors)?;
    for color in &presentation.word_colors {
        count.text(&color.term)?;
        count.text(&color.color)?;
    }
    Ok(())
}

fn scope_heap(value: &QueryScope, count: &mut Count<'_, '_>) -> Result<()> {
    if let Some(chats) = &value.chats {
        count.vector(chats)?;
        for chat in chats {
            count.text(&chat.source_id)?;
            count.text(&chat.chat_id)?;
        }
    }
    if let Some(turns) = &value.turns {
        count.vector(turns)?;
        for turn in turns {
            count.text(&turn.source_id)?;
            count.text(&turn.chat_id)?;
            count.text(&turn.turn_id)?;
        }
    }
    for values in [
        &value.projects,
        &value.exporters,
        &value.sources,
        &value.topics,
        &value.subjects,
    ] {
        count.list(values.as_ref())?;
    }
    if let Some(agents) = &value.agents {
        count.vector(agents)?;
    }
    Ok(())
}

fn options_heap(value: &analysis::Options, count: &mut Count<'_, '_>) -> Result<()> {
    let scope = &value.selection;
    if let Some(chats) = &scope.chats {
        count.vector(chats)?;
        for chat in chats {
            count.text(&chat.source_id)?;
            count.text(&chat.chat_id)?;
        }
    }
    if let Some(turns) = &scope.turns {
        count.vector(turns)?;
        for turn in turns {
            count.text(&turn.source_id)?;
            count.text(&turn.chat_id)?;
            count.text(&turn.turn_id)?;
        }
    }
    for values in [
        &scope.projects,
        &scope.exporters,
        &scope.sources,
        &scope.topics,
        &scope.subjects,
    ] {
        count.list(values.as_ref())?;
    }
    if let Some(agents) = &scope.agents {
        count.vector(agents)?;
    }
    count.optional(scope.start.as_ref())?;
    count.optional(scope.end.as_ref())?;
    count.optional(value.time_zone.as_ref())?;
    let controls = &value.controls;
    count.strings(&controls.exclude_terms)?;
    count.strings(&controls.label_exclude_terms)?;
    if let Some(focus) = &controls.focus {
        count.text(&focus.description)?;
    }
    count.vector(&controls.categories)?;
    for category in &controls.categories {
        count.text(&category.id)?;
        count.text(&category.name)?;
        count.text(&category.description)?;
        count.strings(&category.examples)?;
    }
    Ok(())
}

fn chart_heap(value: &Chart, count: &mut Count<'_, '_>) -> Result<()> {
    count.text(&value.x)?;
    for text in [
        &value.y,
        &value.x_end,
        &value.color,
        &value.title,
        &value.facet,
        &value.x_title,
        &value.y_title,
    ] {
        count.optional(text.as_ref())?;
    }
    count.list(value.color_domain.as_ref())?;
    count.list(value.tooltip.as_ref())?;
    if let Some(bins) = &value.bins {
        count.vector(bins)?;
    }
    Ok(())
}

pub(in crate::insights) fn options(value: &analysis::Options, work: &Work<'_>) -> Result<usize> {
    let mut counter = Count {
        bytes: size_of_val(value),
        work,
    };
    options_heap(value, &mut counter)?;
    Ok(counter.bytes)
}

pub(super) fn chart(value: &Chart, work: &Work<'_>) -> Result<usize> {
    let mut counter = Count {
        bytes: size_of_val(value),
        work,
    };
    chart_heap(value, &mut counter)?;
    Ok(counter.bytes)
}

pub(super) fn query(value: &mash_protocol::insights::Query, work: &Work<'_>) -> Result<usize> {
    let mut count = Count {
        bytes: size_of_val(value),
        work,
    };
    count.text(&value.sql)?;
    count.list(value.nodes.as_ref())?;
    if let Some(scope) = &value.selection {
        scope_heap(scope, &mut count)?;
    }
    if let Some(chart) = &value.chart {
        chart_heap(chart, &mut count)?;
    }
    count.add(
        value
            .parameters
            .len()
            .saturating_add(1)
            .saturating_mul(12 * size_of::<(String, Scalar)>() + 256),
    )?;
    for (name, value) in &value.parameters {
        count.text(name)?;
        if let Scalar::Text(text) = value {
            count.text(text)?;
        }
    }
    Ok(count.bytes)
}
