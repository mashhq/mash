//! What Mash's own written prose may never say, wherever a model writes it
//! (a chat's summary and chapter names, topic names, a reflection's
//! sections): anyone's gender. The chats never say who the person is, so a
//! "he" or "she" is invented; the person is "the person" (they, them).
//! Quotes copied from a chat are the chat's own words and are not checked.

/// What every prompt that writes prose about the person tells the model.
pub const RULE: &str = "Call the person \"the person\" (they, them): never state or imply the person's or anyone's gender, age or other personal attributes the chat does not state.";

/// Words that say or imply a person's gender.
const GENDERED: &[&str] = &[
    "he",
    "she",
    "him",
    "her",
    "his",
    "hers",
    "himself",
    "herself",
    "man",
    "woman",
    "men",
    "women",
    "guy",
    "girl",
    "boy",
    "lady",
    "gentleman",
    "mr",
    "mrs",
    "ms",
];

/// What is wrong with text that calls someone he or she, a man or a woman:
/// the chats never say who the person is, so it is invented. A man page is
/// a manual.
pub fn gendered(field: &str, text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let found = words.iter().enumerate().any(|(at, word)| {
        GENDERED.contains(&word.as_str())
            && !(word == "man"
                && words
                    .get(at + 1)
                    .is_some_and(|next| next.starts_with("page")))
    });
    found.then(|| {
        format!(
            "{field}: call the person \"the person\" (they, them); never state or imply anyone's gender, age or other personal attributes."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::gendered;

    #[test]
    fn a_persons_gender_is_named_and_a_man_page_is_not() {
        assert!(gendered("summary[0].statement", "She asked for the export.").is_some());
        assert!(gendered("f", "The person said his build failed.").is_some());
        assert!(gendered("f", "A woman asked the agent to fix the sidebar.").is_some());
        assert_eq!(gendered("f", "The person asked them to fix it."), None);
        assert_eq!(gendered("f", "The agent read the git man page."), None);
        assert_eq!(gendered("f", "The theme reads the shell output."), None);
    }
}
