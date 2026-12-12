//! The topic icons of a reflection: where a writeup holds one, the check
//! that each is of the fixed list, and the fallback drawn where Mashy chose
//! none (a month written before icons, and the records of a month's memory).
use super::{MemoryFacts, Reflection, Writeup};
use crate::core::{Paths, icons};
use crate::records::TopicIcon;

/// One place a writeup holds an icon: its field, the words the icon stands
/// for, and the icon.
struct Slot<'a> {
    field: String,
    words: String,
    icon: &'a mut Option<TopicIcon>,
}

fn slot<'a>(field: String, words: &[&str], icon: &'a mut Option<TopicIcon>) -> Slot<'a> {
    Slot {
        field,
        words: words.join(". "),
        icon,
    }
}

impl Writeup {
    fn icon_slots(&mut self) -> Vec<Slot<'_>> {
        let mut slots = Vec::new();
        for (index, topic) in self.topics.iter_mut().enumerate() {
            let words = [topic.name.as_str(), topic.description.as_str()];
            slots.push(slot(format!("topics[{index}]"), &words, &mut topic.icon));
        }
        for (index, item) in self.observations.iter_mut().enumerate() {
            let words = [item.title.as_str(), item.detail.as_str()];
            slots.push(slot(
                format!("observations[{index}]"),
                &words,
                &mut item.icon,
            ));
        }
        for (project, habits) in self.projects.iter_mut().enumerate() {
            for (index, item) in habits.tendencies.iter_mut().enumerate() {
                let field = format!("projects[{project}].tendencies[{index}]");
                let words = [item.title.as_str(), item.detail.as_str()];
                slots.push(slot(field, &words, &mut item.icon));
            }
        }
        for (index, friction) in self.frictions.iter_mut().enumerate() {
            let words = [friction.title.as_str(), friction.detail.as_str()];
            slots.push(slot(
                format!("frictions[{index}]"),
                &words,
                &mut friction.icon,
            ));
            let fix = &mut friction.fix;
            let words = [fix.title.as_str(), fix.detail.as_str()];
            slots.push(slot(
                format!("frictions[{index}].fix"),
                &words,
                &mut fix.icon,
            ));
        }
        for (index, item) in self.automations.iter_mut().enumerate() {
            let words = [item.instruction.as_str()];
            slots.push(slot(
                format!("automations[{index}]"),
                &words,
                &mut item.icon,
            ));
        }
        for (index, question) in self.questions.iter_mut().enumerate() {
            let words = [question.text.as_str()];
            slots.push(slot(
                format!("questions[{index}]"),
                &words,
                &mut question.icon,
            ));
        }
        if let Some(pattern) = &self.time_pattern {
            slots.push(Slot {
                field: "time_pattern_icon".to_owned(),
                words: pattern.clone(),
                icon: &mut self.time_pattern_icon,
            });
        }
        slots
    }

    /// Every icon that is not of the list, one `field: problem` line each,
    /// for the writer's correction. An item without an icon is no problem.
    pub fn icon_problems(&mut self) -> Vec<String> {
        let unknown = self
            .icon_slots()
            .into_iter()
            .filter(|slot| slot.icon.is_some_and(|icon| !icon.known()));
        unknown
            .map(|slot| {
                let field = if slot.field.ends_with("_icon") {
                    slot.field
                } else {
                    format!("{}.icon", slot.field)
                };
                format!(
                    "{field}: is not a topic icon; use one of: {}.",
                    TopicIcon::names()
                )
            })
            .collect()
    }
}

impl MemoryFacts {
    fn icon_slots(&mut self) -> Vec<Slot<'_>> {
        let settled = self.settled.iter_mut().map(|project| &mut project.example);
        let changed = self
            .changed_mind
            .iter_mut()
            .flat_map(|change| [&mut change.was, &mut change.now]);
        let ended = self.ended.iter_mut().map(|ended| &mut ended.record);
        let leaned = self.leaned_on.iter_mut().flatten();
        settled
            .chain(changed)
            .chain(ended)
            .chain(leaned.map(|leaned| &mut leaned.record))
            .map(|record| Slot {
                field: String::new(),
                words: record.statement.clone(),
                icon: &mut record.icon,
            })
            .collect()
    }
}

/// Give every item of the reflection without an icon of the list the nearest
/// label to its words, for a reader that draws them. Nothing is saved, and
/// without an installed model the items stay as they are.
pub async fn draw(paths: &Paths, reflection: &mut Reflection) {
    let mut slots = Vec::new();
    if let Some(writeup) = &mut reflection.writeup {
        slots.extend(writeup.icon_slots());
    }
    if let Some(memory) = &mut reflection.context.memory {
        slots.extend(memory.icon_slots());
    }
    slots.retain(|slot| TopicIcon::unset(slot.icon));
    if slots.is_empty() {
        return;
    }
    let words: Vec<&str> = slots.iter().map(|slot| slot.words.as_str()).collect();
    let matched = icons::nearest_labels(paths, &words).await;
    for (slot, icon) in slots.into_iter().zip(matched) {
        *slot.icon = icon;
    }
}
