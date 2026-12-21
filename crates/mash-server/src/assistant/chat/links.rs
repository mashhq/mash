//! Stream citations through the same address normalizer used for complete links.
use super::{docs, lookups::Reader};
use std::sync::LazyLock;

/// A memory's short id written out in the text, where it means nothing to
/// the reader.
static SHORT_ID: LazyLock<Option<regex::Regex>> =
    LazyLock::new(|| regex::Regex::new(r" ?\(m\d{1,3}\)").ok());

static LINK: LazyLock<Option<regex::Regex>> =
    LazyLock::new(|| regex::Regex::new(r"\]\((chat|memory|docs):([^)\s]+)\)").ok());

/// Puts right what models get wrong in the links they write: a memory named
/// by its short id gets its real one, and a chat on this machine loses a
/// machine name that would send the browser looking elsewhere.
pub(super) fn mend(text: &str, reader: &Reader) -> String {
    let (Some(link), Some(short_id)) = (LINK.as_ref(), SHORT_ID.as_ref()) else {
        return text.to_owned();
    };
    let text = short_id.replace_all(text, "");
    link.replace_all(&text, |found: &regex::Captures| {
        let target = &found[2];
        if &found[1] == "memory" {
            return reader
                .memory(target)
                .map_or_else(|| "]".to_owned(), |id| format!("](memory:{id})"));
        }
        if &found[1] == "docs" {
            // A guide that does not exist becomes the guides' front page.
            let page = if docs::page(target) { target } else { "guides" };
            return format!("](docs:{page})");
        }
        chat_target(target, reader)
            .map_or_else(|| "]".to_owned(), |address| format!("](chat:{address})"))
    })
    .into_owned()
}

/// A chat link's address as the browser should get it: the chat, another
/// machine's name if it is not this one, and the message to open at when a
/// lookup showed that message. The model names a message by its position
/// (`at=12`) or by an ID from a search (`message=...`).
fn chat_target(target: &str, reader: &Reader) -> Option<String> {
    let (chat, query) = target.split_once('?').unwrap_or((target, ""));
    let pairs = || query.split('&').filter_map(|pair| pair.split_once('='));
    let node = pairs()
        .find(|(key, _)| *key == "node")
        .map(|(_, node)| node)
        .or_else(|| reader.chat_owner(chat))?;
    if !reader.showed_chat(node, chat) {
        return None;
    }
    let mut message = None;
    for (key, value) in pairs() {
        match key {
            "at" => {
                message = value
                    .parse()
                    .ok()
                    .and_then(|ordinal| reader.message_at(node, chat, ordinal));
            }
            "message" if reader.showed(node, chat, value) => message = Some(value),
            _ => {}
        }
    }
    let mut address = chat.to_owned();
    let mut join = '?';
    for (key, value) in [
        ("node", (node != reader.node).then_some(node)),
        ("message", message),
    ] {
        if let Some(value) = value {
            address.push(join);
            address.push_str(key);
            address.push('=');
            address.push_str(value);
            join = '&';
        }
    }
    Some(address)
}

/// Text held back while the address of a link may still be arriving, so a
/// link reaches the browser whole and mended.
#[derive(Default)]
pub(super) struct Links {
    held: String,
}

impl Links {
    pub(super) fn pass(&mut self, delta: &str, reader: &Reader) -> String {
        self.held.push_str(delta);
        let ready = match self.held.rfind("](") {
            Some(start) if !self.held[start..].contains(')') && self.held.len() - start < 400 => {
                start
            }
            _ if self.held.ends_with(']') => self.held.len() - 1,
            _ => self.held.len(),
        };
        let ready: String = self.held.drain(..ready).collect();
        mend(&ready, reader)
    }

    pub(super) fn rest(&mut self, reader: &Reader) -> String {
        mend(&std::mem::take(&mut self.held), reader)
    }
}
