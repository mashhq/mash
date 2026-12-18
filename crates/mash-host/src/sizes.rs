//! What the service's downloads weigh, as every message, help text and
//! question states them, so the figures cannot differ from one place to the
//! next. A test holds the command line's help to them.
//!
//! The service itself, measured on Linux `x86_64` on 2026-12-10 with
//! `PostgreSQL` 19.0: the two archives are 138 MB (`PostgreSQL` 105 MB,
//! Qdrant 34 MB; 134 MB on arm64) and unpack to 373 MB. The macOS figures
//! are not measured with 19.0: 119 MB is the sum of the release assets'
//! sizes and 340 MB the sum of the files in them.
pub const SERVICE_DOWNLOAD: &str = "about 140 MB on Linux and 120 MB on macOS";
pub const SERVICE_DISK: &str = "about 370 MB on Linux and 340 MB on macOS";
