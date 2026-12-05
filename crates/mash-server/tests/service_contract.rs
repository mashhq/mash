//! Production HTTP acceptance against disposable PostgreSQL and Qdrant.
//!
//! Requires `MASH_TEST_SERVER_BINARY`, `MASH_TEST_POSTGRES_URL`,
//! `MASH_TEST_ANALYTICS_POSTGRES_URL`, `MASH_TEST_QDRANT_URL` and
//! `MASH_TEST_QDRANT_GRPC_URL`. The database must be owned by this test run.
#[path = "service_contract/mod.rs"]
mod contracts;
