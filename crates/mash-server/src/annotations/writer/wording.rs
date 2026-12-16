//! What every model-written statement must be besides its length: in
//! English alone, whole, and never saying who the person is. Some services
//! end a sentence with its translation after a fullwidth comma; that tail is
//! cut off here, and anything else in another language is named for the
//! correction. A sentence missing only its full stop is given one; one
//! that stops on a word no sentence ends with is named.

/// Whether `character` is punctuation of Chinese, Japanese or Korean text,
/// or a fullwidth form, which English never uses.
fn wide_punctuation(character: char) -> bool {
    matches!(character, '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}')
}

/// Whether `character` is a letter of a script other than Latin or Greek
/// (Greek letters stand for units and symbols in technical English).
fn foreign_letter(character: char) -> bool {
    character.is_alphabetic()
        && !matches!(
            character,
            'a'..='z'
                | 'A'..='Z'
                | '\u{aa}'
                | '\u{b5}'
                | '\u{ba}'
                | '\u{c0}'..='\u{24f}'
                | '\u{370}'..='\u{3ff}'
                | '\u{1e00}'..='\u{1eff}'
        )
}

fn foreign(character: char) -> bool {
    wide_punctuation(character) || foreign_letter(character)
}

/// `text` without a translation appended to it: from the first character
/// of another script, when it is a fullwidth mark or what follows is mostly
/// in that script, and what precedes is a sentence's worth, with the
/// separators before it. Text with a word of another script inside an
/// English sentence is left as it is.
pub(crate) fn untranslated(text: &str) -> &str {
    let Some(at) = text.find(foreign) else {
        return text;
    };
    let (kept, tail) = text.split_at(at);
    let tail_foreign = tail.chars().filter(|c| foreign_letter(*c)).count();
    let tail_latin = tail
        .chars()
        .filter(|c| c.is_alphabetic() && !foreign_letter(*c))
        .count();
    let marked = tail.starts_with(wide_punctuation);
    let kept = kept.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '(' | '/')
    });
    if kept.chars().filter(|c| c.is_alphabetic()).count() < 10
        || !(marked || tail_foreign >= tail_latin)
    {
        return text;
    }
    kept
}

/// Function words of other languages written in Latin letters, none of
/// them an English word.
const OTHER_WORDS: &[&str] = &[
    "el", "los", "las", "del", "una", "para", "por", "como", "pero", "fue", "les", "une", "dans",
    "avec", "pour", "est", "sont", "und", "der", "das", "mit", "nicht", "ist", "für", "auf",
    "wurde", "della", "che", "sono", "não", "uma", "foi", "também",
];
/// English function words, to weigh against them.
const ENGLISH_WORDS: &[&str] = &[
    "the", "and", "of", "to", "a", "in", "for", "with", "was", "were", "on", "that", "it",
];

/// What is wrong with text that is not in English alone, if it is not.
pub(crate) fn not_english(field: &str, text: &str) -> Option<String> {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let foreign_letters = text.chars().filter(|c| foreign_letter(*c)).count();
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let other = words
        .iter()
        .filter(|word| OTHER_WORDS.contains(&word.as_str()))
        .count();
    let english = words
        .iter()
        .filter(|word| ENGLISH_WORDS.contains(&word.as_str()))
        .count();
    let wrong = text.chars().any(wide_punctuation)
        || foreign_letters * 4 > letters
        || (other >= 3 && other > english);
    wrong.then(|| {
        format!(
            "{field}: write it in English alone, with no translation or text in another language."
        )
    })
}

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
pub(crate) fn gendered(field: &str, text: &str) -> Option<String> {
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

/// Words no sentence ends with: a sentence stopping on one was cut off.
/// Prepositions and pronouns are left out, as a sentence may end on them
/// ("what the flag was for", "the person approved this").
const DANGLING: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "nor", "their", "its", "our", "your", "my", "whose",
    "than", "because", "whether",
];

/// Whether `text` stops on a word no sentence ends with.
pub(crate) fn dangling(text: &str) -> bool {
    text.trim_end_matches(|c: char| !c.is_alphanumeric())
        .rsplit(|c: char| !c.is_alphanumeric())
        .next()
        .is_some_and(|last| DANGLING.contains(&last.to_lowercase().as_str()))
}

/// A sentence given the full stop it is missing: separators left at its end
/// are taken off first. One that stops on a word no sentence ends with is
/// left as it is, for the check to name.
pub(crate) fn finished(text: &str) -> String {
    let closing = |c: char| matches!(c, ')' | '"' | '\'' | '\u{201d}' | '\u{2019}');
    let bare = text.trim_end_matches(closing);
    if bare.ends_with(['.', '!', '?']) || text.is_empty() || dangling(text) {
        return text.to_owned();
    }
    let trimmed = text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '\u{2014}')
    });
    if trimmed.is_empty() || dangling(trimmed) {
        return text.to_owned();
    }
    format!("{trimmed}.")
}

/// Where to cut one long sentence to at most `longest` characters: before
/// the last clause that starts within it (after a semicolon or dash, or a
/// comma before and, but, so, which or while), when what stays is a
/// sentence's worth. `None` when there is no such clause.
pub(crate) fn clause_cut(sentence: &str, longest: usize) -> Option<String> {
    const BREAKS: &[&str] = &[
        "; ",
        " \u{2014} ",
        " - ",
        ", and ",
        ", but ",
        ", so ",
        ", which ",
        ", while ",
        ", then ",
        ", with ",
    ];
    let limit = sentence
        .char_indices()
        .nth(longest)
        .map_or(sentence.len(), |(at, _)| at);
    let at = BREAKS
        .iter()
        .filter_map(|mark| sentence[..limit].rfind(mark))
        .max()?;
    let kept = sentence[..at].trim_end_matches([',', ';', ' ']);
    (kept.chars().count() >= 60 && !dangling(kept)).then(|| format!("{kept}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_translation_after_a_sentence_is_cut_off_and_other_languages_are_named() {
        let translated = "Configured memory limits for Docker Compose services.\u{ff0c}\u{4e3a}Docker Compose\u{670d}\u{52a1}\u{914d}\u{7f6e}\u{5185}\u{5b58}\u{9650}\u{5236}\u{3002}";
        assert_eq!(
            untranslated(translated),
            "Configured memory limits for Docker Compose services."
        );
        // Without a full stop before it, the cut sentence is finished.
        let bare = "Tuned HNSW index parameters for search\u{ff0c}\u{8c03}\u{4f18}HNSW\u{7d22}\u{5f15}\u{53c2}\u{6570}";
        assert_eq!(
            finished(untranslated(bare)),
            "Tuned HNSW index parameters for search."
        );
        // A word of another script inside an English sentence stays.
        let inside =
            "The person asked for the \u{65e5}\u{672c}\u{8a9e} labels on the settings page.";
        assert_eq!(untranslated(inside), inside);
        assert_eq!(not_english("description", inside), None);
        assert_eq!(
            not_english("description", "Tuned 5 \u{3bc}s timeouts."),
            None
        );
        assert!(not_english("description", translated).is_some());
        assert!(not_english("title", "\u{8c03}\u{4f18}\u{7d22}\u{5f15}\u{53c2}\u{6570}").is_some());
        assert!(
            not_english(
                "description",
                "El agente configur\u{f3} los l\u{ed}mites para los servicios del cl\u{fa}ster."
            )
            .is_some()
        );
        assert!(not_english("description", "Worked on la carte del menu.").is_none());
    }

    #[test]
    fn a_persons_gender_is_named_and_a_man_page_is_not() {
        assert!(gendered("summary[0].statement", "She asked for the export.").is_some());
        assert!(gendered("f", "The person said his build failed.").is_some());
        assert!(gendered("f", "A woman asked the agent to fix the sidebar.").is_some());
        assert_eq!(gendered("f", "The person asked them to fix it."), None);
        assert_eq!(gendered("f", "The agent read the git man page."), None);
        assert_eq!(gendered("f", "The theme reads the shell output."), None);
    }

    #[test]
    fn a_missing_full_stop_is_added_and_a_cut_sentence_is_not_finished() {
        assert_eq!(finished("The build passed"), "The build passed.");
        assert_eq!(finished("The build passed,"), "The build passed.");
        assert_eq!(finished("The build passed."), "The build passed.");
        assert_eq!(
            finished("The person said \"ship it.\""),
            "The person said \"ship it.\""
        );
        assert_eq!(
            finished("The build passed and the"),
            "The build passed and the"
        );
        assert!(dangling("The group examined how versions of the."));
        assert!(!dangling("The group examined the export versions."));
        assert!(!dangling("The person asked what the flag was for."));
    }

    #[test]
    fn a_long_sentence_is_cut_before_its_last_clause() {
        let long = format!(
            "The agent moved the remaining connectors into the blueprints folder and updated {}, and all 116 tests passed afterwards with linting.",
            "the paths in the documentation ".repeat(4)
        );
        let cut = clause_cut(&long, 220).unwrap();
        assert!(cut.chars().count() <= 220, "{cut}");
        assert!(cut.ends_with("documentation."), "{cut}");
        assert_eq!(clause_cut(&"word ".repeat(60), 220), None);
    }
}
