//! The full-text key of a record revision and the queries that rank by it.
//!
//! The key is a function of stored, masked display text alone: the statement
//! (weight A), the rationale (B) and the cited quotes (C). A credential masked
//! there is never matchable. Schema 29 filled the rows it found with the same
//! expression; every write of a revision or its evidence renews it here.
use super::{AppError, Identity, PgConnection, database};
use crate::records::Field;

/// ASCII punctuation becomes spaces before PostgreSQL's parser sees the text,
/// so a path, an address or an identifier splits into its words instead of
/// becoming one token. The same split makes a query's words below.
const PUNCTUATION: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";
const WORDS: usize = 16;

/// Renews one revision's key from its stored display text and quotes.
pub(in crate::history) async fn refresh(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
) -> Result<(), AppError> {
    sqlx::query("UPDATE mash.record_revisions v SET search_text=setweight(to_tsvector('pg_catalog.simple'::regconfig,translate(coalesce(v.display_body->>'statement',''),$5,repeat(' ',length($5)))),'A')||setweight(to_tsvector('pg_catalog.simple'::regconfig,translate(coalesce(v.display_body->>'rationale',''),$5,repeat(' ',length($5)))),'B')||setweight(to_tsvector('pg_catalog.simple'::regconfig,translate(left(coalesce((SELECT string_agg(e.display_quote,' ' ORDER BY e.position) FROM mash.record_evidence e WHERE e.group_id=v.group_id AND e.node_id=v.node_id AND e.record_id=v.record_id AND e.revision=v.revision),''),100000),$5,repeat(' ',length($5)))),'C') WHERE v.group_id=$1 AND v.node_id=$2 AND v.record_id=$3 AND v.revision=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision).bind(PUNCTUATION)
        .execute(connection).await.map_err(database)?;
    Ok(())
}

/// A person's words as `to_tsquery` text for the `simple` configuration.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Query {
    /// Every word must be in the record.
    pub all: String,
    /// At least one word is; also what decides which fields matched.
    pub any: String,
}

/// The words of a query, at most sixteen, each once. `simple` does not stem,
/// so a word of four letters or more also matches as a prefix: "deploy" finds
/// "deploys". None when the text holds no letter or digit.
pub(super) fn query(text: &str) -> Option<Query> {
    let mut words: Vec<String> = Vec::new();
    for word in text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let word = word.to_lowercase();
        let term = if word.chars().count() >= 4 {
            format!("{word}:*")
        } else {
            word
        };
        if !words.contains(&term) {
            words.push(term);
        }
        if words.len() == WORDS {
            break;
        }
    }
    (!words.is_empty()).then(|| Query {
        all: words.join(" & "),
        any: words.join(" | "),
    })
}

/// A record's rank for the query bound as `$query`, read from `v`: cover
/// density scaled into 0..1, raised by at most a tenth for a recent revision
/// in recall's 7, 30 and 90 day steps. `$now` is Unix milliseconds.
pub(super) fn score(query: u8, now: u8) -> String {
    format!(
        "(ts_rank_cd(v.search_text,to_tsquery('pg_catalog.simple'::regconfig,${query}),32)*(1+0.1*CASE WHEN ${now}::bigint-v.recorded_at<=604800000 THEN 1.0 WHEN ${now}::bigint-v.recorded_at<=2592000000 THEN 0.5 WHEN ${now}::bigint-v.recorded_at<=7776000000 THEN 0.25 ELSE 0 END))::float8"
    )
}

/// Whether the key's words of one weight match the query bound as `$query`.
pub(super) fn matches(weight: char, query: u8) -> String {
    format!(
        "coalesce(ts_filter(v.search_text,'{{{weight}}}')@@to_tsquery('pg_catalog.simple'::regconfig,${query}),false)"
    )
}

/// The fields that matched, strongest first.
pub(super) fn fields(statement: bool, rationale: bool, quote: bool) -> Vec<Field> {
    [
        (statement, Field::Statement),
        (rationale, Field::Rationale),
        (quote, Field::Quote),
    ]
    .into_iter()
    .filter_map(|(matched, field)| matched.then_some(field))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::{Query, query};

    #[test]
    fn a_query_is_its_words_once_with_longer_ones_as_prefixes() {
        assert_eq!(
            query("Deploy the search-cache, deploy!"),
            Some(Query {
                all: "deploy:* & the & search:* & cache:*".into(),
                any: "deploy:* | the | search:* | cache:*".into(),
            })
        );
        assert_eq!(query(" :* & | ! ( ) ' \\ "), None);
        let many = (0..40)
            .map(|n| format!("w{n}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(query(&many).unwrap().all.split(" & ").count(), 16);
    }
}
