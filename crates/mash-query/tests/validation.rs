//! Integration tests for the query validation policy exposed by `mash_query`:
//! `validate`, `has_terms`, `is_stop_word`, and the `Error` contract the
//! backends map into their own error envelopes.

use mash_query::{Error, has_terms, is_stop_word, validate};

fn assert_is_error<T: std::error::Error>(_: &T) {}

#[test]
fn has_terms_requires_at_least_one_letter_or_number() {
    for query in ["", "   ", "!!!", "—–…", "_", "#$%"] {
        assert!(!has_terms(query), "{query:?}");
    }
    for query in ["a", "7", "é", "日", "a!", " x "] {
        assert!(has_terms(query), "{query:?}");
    }
}

#[test]
fn stop_word_list_is_exact_and_case_insensitive() {
    const WORDS: &[&str] = &[
        "a", "an", "about", "and", "are", "as", "at", "by", "can", "could", "did", "does", "for",
        "from", "how", "in", "into", "is", "it", "of", "on", "our", "that", "the", "their",
        "there", "these", "this", "to", "was", "were", "what", "when", "where", "which", "with",
        "would", "you", "your",
    ];
    for word in WORDS {
        assert!(is_stop_word(word), "{word}");
        assert!(is_stop_word(&word.to_uppercase()), "{word}");
    }
    // Near misses are not stop words: membership is exact, not by prefix.
    for word in [
        "", "its", "ours", "they", "them", "we", "has", "cannot", "aboutt", " the", "an-",
    ] {
        assert!(!is_stop_word(word), "{word:?}");
    }
}

#[test]
fn empty_and_punctuation_only_queries_are_invalid() {
    for query in ["", "   ", "!!!", "…", "\"\""] {
        assert_eq!(validate(query), Err(Error::InvalidQuery), "{query:?}");
    }
}

#[test]
fn the_size_limit_is_a_byte_limit() {
    let at_limit = "a".repeat(16_384);
    assert!(validate(&at_limit).is_ok());
    let over_limit = "a".repeat(16_385);
    assert_eq!(validate(&over_limit), Err(Error::InvalidQuery));
    // Multibyte characters count by bytes, not chars: 8192 × é is 16384 bytes.
    assert!(validate(&"é".repeat(8_192)).is_ok());
    assert_eq!(validate(&"é".repeat(8_193)), Err(Error::InvalidQuery));
    // The length check fires before the script check.
    assert_eq!(validate(&"日".repeat(6_000)), Err(Error::InvalidQuery));
}

#[test]
fn common_word_only_queries_are_rejected_unless_quoted() {
    for query in [
        "the and of",
        "what is the",
        "The And Of",
        "the, and, of",
        "the",
    ] {
        assert_eq!(validate(query), Err(Error::CommonWords), "{query:?}");
    }
    // A quoted phrase is a literal constraint, exempt from the common-word rule.
    assert!(validate("\"the and of\"").is_ok());
    // One content word is enough.
    for query in [
        "the shared index",
        "what is the index",
        "index of the shared",
    ] {
        assert!(validate(query).is_ok(), "{query:?}");
    }
}

#[test]
fn non_latin_scripts_are_rejected() {
    for query in [
        "日本語の検索",
        "поиск по истории",
        "بحث في المحادثات",
        "αναζήτηση συνομιλιών",
        "חיפוש בהיסטוריה",
        "한국어 검색 기록",
        "shared index 日本語",
    ] {
        assert_eq!(validate(query), Err(Error::UnsupportedScript), "{query:?}");
    }
    // Latin and Latin Extended scripts stay usable.
    for query in ["café caching", "résumé", "naïve vector search"] {
        assert!(validate(query).is_ok(), "{query:?}");
    }
}

#[test]
fn confident_non_english_queries_name_the_language() {
    for (query, language) in [
        ("wie konfiguriere ich den gemeinsamen Suchindex", "German"),
        (
            "je voudrais retrouver les conversations récentes sur notre moteur de recherche partagé",
            "French",
        ),
        (
            "quiero encontrar las conversaciones recientes sobre el índice de búsqueda compartido",
            "Spanish",
        ),
        ("come configurare l'indice condiviso di ricerca", "Italian"),
        ("jak skonfigurować wspólny indeks wyszukiwania", "Polish"),
    ] {
        assert_eq!(
            validate(query),
            Err(Error::UnsupportedLanguage(language)),
            "{query:?}"
        );
    }
}

#[test]
fn short_and_technical_queries_are_not_language_rejected() {
    for query in [
        "cBioPortal",
        "voyage-code-4",
        "café caching",
        "PR 180",
        "123",
        "rust tokio-postgres redis-rs axum",
        "https://github.com/acme/widgets/pull/180",
    ] {
        assert!(validate(query).is_ok(), "{query:?}");
    }
}

#[test]
fn error_messages_are_the_user_facing_contract() {
    assert_eq!(
        Error::InvalidQuery.to_string(),
        "search query must contain letters or numbers and be at most 16384 bytes"
    );
    assert_eq!(
        Error::CommonWords.to_string(),
        "enter a more specific search query; common words alone do not identify a topic"
    );
    assert_eq!(
        Error::UnsupportedScript.to_string(),
        "Search by meaning uses English queries. \
         For other languages, use word search (exact-mention) with words from the original chat."
    );
    assert_eq!(
        Error::UnsupportedLanguage("German").to_string(),
        "Search by meaning uses English queries. The query appears to be in German. \
         For other languages, use word search (exact-mention) with words from the original chat."
    );
    // The variants are distinct values backends can match on.
    assert_ne!(
        Error::UnsupportedLanguage("German"),
        Error::UnsupportedLanguage("French")
    );
    assert_is_error(&Error::InvalidQuery);
}
