//! The fixed statements the lookups run: constant SQL over the analytical
//! views with every word and value bound as a parameter. Each passes the
//! service's SQL validator like any other query (a test checks them all)
//! and runs with its restricted login.
#[cfg(test)]
use std::collections::BTreeMap;

pub(crate) use crate::analytics::evidence::{COVERAGE, SOURCES, Statement, matching};

/// The coverage statement's rows, in the order the reader shows them.
#[cfg(test)]
pub(crate) fn coverage() -> Statement {
    (COVERAGE.to_owned(), BTreeMap::new())
}

#[cfg(test)]
pub(crate) fn all() -> Vec<Statement> {
    let mut all = vec![coverage()];
    for sql in [SOURCES] {
        all.push((sql.to_owned(), BTreeMap::new()));
    }
    all.extend(super::statements_search::all());
    all
}
