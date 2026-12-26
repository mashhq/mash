//! What remains of the Antigravity module after the Rust readers were
//! removed: the conversation-database fixture writer, shared by this
//! crate's tests and the integration tests above it. Antigravity
//! stores are read by the Python connector (connector-sdk); the
//! protobuf shapes stay because the fixture writes them.

#[cfg(any(test, feature = "test-support"))]
pub mod fixture;
pub mod proto;
