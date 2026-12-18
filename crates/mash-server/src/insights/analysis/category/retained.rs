//! Actual owned category-result capacities beside response encoding.
mod timeline;
use super::super::topics::{Error, Result, Work};
use crate::insights::reports::service;
use mash_protocol::insights::{
    analysis::{Member, UnitRef},
    analysis_result::Result as AnalysisResult,
};

pub(super) struct Count<'a, 'b> {
    bytes: usize,
    work: &'a Work<'b>,
}
impl Count<'_, '_> {
    fn add(&mut self, amount: usize) -> Result<()> {
        self.work.check()?;
        self.bytes = self.bytes.checked_add(amount).ok_or(Error::Budget)?;
        self.work.allocation(self.bytes)
    }
    fn vector<T>(&mut self, value: &Vec<T>) -> Result<()> {
        self.add(value.capacity().saturating_mul(size_of::<T>()))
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
    fn strings(&mut self, values: &Vec<String>) -> Result<()> {
        self.vector(values)?;
        for value in values {
            self.text(value)?;
        }
        Ok(())
    }
    fn reference(&mut self, value: &UnitRef) -> Result<()> {
        self.text(&value.source_id)?;
        self.text(&value.chat_id)?;
        self.optional(value.turn_id.as_ref())
    }
    fn members(&mut self, values: &Vec<Member>) -> Result<()> {
        self.vector(values)?;
        for value in values {
            self.member(value)?;
        }
        Ok(())
    }
    fn member(&mut self, value: &Member) -> Result<()> {
        self.reference(&value.reference)?;
        self.text(&value.title)?;
        self.vector(&value.timestamps)?;
        self.optional(value.first_message_id.as_ref())?;
        self.optional(value.cluster_id.as_ref())?;
        self.optional(value.project.as_ref())?;
        self.vector(&value.context_refs)?;
        for reference in &value.context_refs {
            self.reference(reference)?;
        }
        Ok(())
    }
    fn provenance(&mut self, value: &mash_protocol::insights::analysis::Provenance) -> Result<()> {
        let held =
            service::analysis_provenance_bytes(value, self.work).map_err(|error| match error {
                service::Error::Store(crate::insights::reports::Error::Work(error)) => error,
                _ => Error::Budget,
            })?;
        self.add(held)
    }
}

pub(in super::super) fn bytes(value: &AnalysisResult, work: &Work<'_>) -> Result<usize> {
    let AnalysisResult::Topics {
        run_id,
        topics,
        units,
        topic_weights,
        provenance,
        warnings,
        charts,
        phases,
        unclassified,
        acknowledgement_excluded,
        focus_excluded,
        ..
    } = value
    else {
        return Err(Error::Invalid("expected supplied-category result"));
    };
    let mut count = Count {
        bytes: size_of_val(value),
        work,
    };
    count.text(run_id)?;
    count.vector(topics)?;
    count.members(units)?;
    count.members(unclassified)?;
    count.members(acknowledgement_excluded)?;
    count.vector(focus_excluded)?;
    for excluded in focus_excluded {
        count.member(&excluded.member)?;
    }
    for topic in topics {
        count.text(&topic.id)?;
        count.text(&topic.label)?;
        count.strings(&topic.keywords)?;
        count.optional(topic.signature.as_ref())?;
        count.vector(&topic.terms)?;
        for term in &topic.terms {
            count.text(&term.term)?;
        }
        count.vector(&topic.representative_units)?;
        for reference in &topic.representative_units {
            count.reference(reference)?;
        }
        if let Some(qualification) = &topic.qualification {
            count.vector(&qualification.reasons)?;
        }
    }
    count.add(
        topic_weights
            .len()
            .saturating_add(1)
            .saturating_mul(12 * size_of::<(String, Vec<f64>)>() + 256),
    )?;
    for (key, weights) in topic_weights {
        count.text(key)?;
        count.vector(weights)?;
    }
    count.provenance(provenance)?;
    count.strings(warnings)?;
    count.add(
        charts
            .len()
            .saturating_add(1)
            .saturating_mul(12 * size_of::<(String, mash_protocol::insights::ResultSet)>() + 256),
    )?;
    for (key, chart) in charts {
        count.text(key)?;
        let held = service::result_bytes(chart, work).map_err(|error| match error {
            service::Error::Store(crate::insights::reports::Error::Work(error)) => error,
            _ => Error::Budget,
        })?;
        count.add(held)?;
    }
    if let Some(phases) = phases {
        timeline::count(phases, &mut count)?;
    }
    Ok(count.bytes)
}
