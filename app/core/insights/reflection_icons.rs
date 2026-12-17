//! The topic icons of a reflection: where a writeup holds one, the check
//! that each is of the fixed list, and the fallback drawn where Mashy chose
//! none (a month written before icons, and the records of a month's memory).
use super::Reflection;
use crate::core::{Paths, icons};
use crate::records::TopicIcon;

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
