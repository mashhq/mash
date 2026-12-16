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

/// The Insights runtime. Linux `x86_64`: `uv` 19 MB, the Python it installs
/// 35 MB and the 31 locked wheels 177 MB, 231 MB in all (220 MB on arm64);
/// the wheels are summed from the sizes `uv.lock` records for the files `uv`
/// chooses, and a real install's received bytes agreed. On disk, measured:
/// the environment 551 MB, Python 103 MB and `uv` 45 MB. The macOS download
/// is not measured: 166 MB from the same asset and lock sizes. On disk on an
/// Apple-silicon Mac, measured on 2026-12-09: the environment 398 MB, Python
/// 69 MB and `uv` 29 MB. The service's programs measured 352 MB there with
/// `PostgreSQL` 17.12, whose archive holds 1 MB less than 19.0's.
pub const INSIGHTS_DOWNLOAD: &str = "about 230 MB on Linux and 170 MB on macOS";
pub const INSIGHTS_DISK: &str = "about 0.7 GB on Linux and 0.5 GB on macOS";
