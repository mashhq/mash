//! The commit the running program was built from.
//!
//! The commit is compiled into the package that builds the programs, not
//! into a library. It differs for every commit, and a value compiled in here
//! would recompile this crate and every crate built on it for each one,
//! which is most of a build: only the programs' own package needs to change.

static REVISION: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// The commit the running program was built from, or `unknown` before
/// [`set_revision`] has been called, as in tests.
pub fn revision() -> &'static str {
    REVISION.get().copied().unwrap_or("unknown")
}

/// Records the commit the running program was built from. The first call
/// wins; `mash` and `mash-server` make it before anything else.
pub fn set_revision(revision: &'static str) {
    let _ = REVISION.set(revision);
}

/// The argument both programs answer with their release and the history
/// database schema they read, as JSON.
pub const VERSION_INFO: &str = "--version-info";
/// The line both programs' help shows for [`VERSION_INFO`].
pub const VERSION_INFO_HELP: &str =
    "  --version-info  Print the release and database schema versions as JSON";
