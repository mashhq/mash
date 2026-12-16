//! Tests that index and search through `mash-app`'s typed core against a real
//! Mash server: disposable PostgreSQL and Qdrant through
//! `mash_server::test_support`, and installed models where a test says so.
//! They live above both crates so that `mash-app` needs no `mash-server` to
//! test, and this crate has no library code.
#![cfg(test)]

mod indexing;
mod observability;
mod relevance;
