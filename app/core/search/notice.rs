//! Explain an empty first page without repeating the person's query.
use super::SearchResponse;

pub(super) fn empty_notice(search: &SearchResponse) -> Option<String> {
    let empty = match &search.results {
        crate::search_results::Results::Chats(chats) => chats.is_empty(),
        crate::search_results::Results::Messages(messages) => messages.is_empty(),
    };
    if !empty {
        return None;
    }
    let refresh = "For a recent chat on this computer, run `mash index` and search again.";
    if search.intent != crate::views::exact::Intent::ExactMention {
        return Some(refresh.to_owned());
    }
    let query = search.query.trim();
    let words = crate::views::matching::tokens(query).len();
    let reason = if words > 1 && crate::views::exact::quoted(query) {
        "No indexed match for this phrase. Remove the quotes to match the words in any order."
    } else if words > 1 {
        "No indexed message contains all of these words. Try fewer words or the most distinctive one."
    } else {
        "No indexed match for this text. Word search checks message text. Use `--project` for paths or `mash list-chats` for chat IDs."
    };
    Some(format!("{reason} {refresh}"))
}
