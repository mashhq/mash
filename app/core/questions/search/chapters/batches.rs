//! Keep source chapters intact while sharing extraction requests. The text
//! allowance is three full chapters; at most four short chapters share the
//! eight-claim reply, so one tiny chapter cannot admit an unbounded pool.
use super::super::super::{answer::Item, reading::CHAPTER_BUDGET};

const CHARACTERS: usize = CHAPTER_BUDGET * 3;
const CHAPTERS: usize = 4;

#[derive(Default)]
pub(super) struct Batch<'a> {
    pub items: Vec<&'a Item>,
    pub chapters: usize,
    characters: usize,
}

pub(super) fn pack(chapters: &[Vec<Item>]) -> Vec<Batch<'_>> {
    let mut packed = Vec::new();
    let mut batch = Batch::default();
    for chapter in chapters {
        let size = chapter
            .iter()
            .map(|item| item.text.chars().count())
            .sum::<usize>();
        if batch.chapters > 0
            && (batch.characters + size > CHARACTERS || batch.chapters == CHAPTERS)
        {
            packed.push(batch);
            batch = Batch::default();
        }
        batch.items.extend(chapter);
        batch.chapters += 1;
        batch.characters += size;
    }
    if batch.chapters > 0 {
        packed.push(batch);
    }
    packed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(chat: usize, length: usize) -> Item {
        Item {
            handle: format!("e{chat}"),
            chat_id: Some(format!("chat{chat}")),
            text: "é".repeat(length),
            ..crate::core::questions::lookups::blank()
        }
    }

    #[test]
    fn short_chapters_share_requests_without_losing_source_identity_or_order() {
        let chapters: Vec<_> = (0..22).map(|id| vec![line(id, 500)]).collect();
        let packed = pack(&chapters);
        assert_eq!(packed.len(), 6);
        assert_eq!(packed.iter().map(|batch| batch.chapters).sum::<usize>(), 22);
        let items: Vec<_> = packed.iter().flat_map(|batch| &batch.items).collect();
        for (index, item) in items.iter().enumerate() {
            assert_eq!(item.handle, format!("e{index}"));
            assert_eq!(item.chat_id, Some(format!("chat{index}")));
        }
    }

    #[test]
    fn full_chapters_obey_the_character_limit_and_empty_chapters_are_counted() {
        let chapters: Vec<_> = (0..7).map(|id| vec![line(id, CHAPTER_BUDGET)]).collect();
        let packed = pack(&chapters);
        assert_eq!(
            packed
                .iter()
                .map(|batch| batch.chapters)
                .collect::<Vec<_>>(),
            vec![3, 3, 1]
        );
        assert!(packed.iter().all(|batch| batch.characters <= CHARACTERS));
        assert!(pack(&[]).is_empty());
        let empty = vec![vec![], vec![]];
        assert_eq!(pack(&empty)[0].chapters, 2);
    }
}
