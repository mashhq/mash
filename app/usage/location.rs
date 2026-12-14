//! Which process keeps the usage log in Mash's own directory.
//!
//! A log beside a configuration the caller named is that caller's to write.
//! The log beside the default configuration, in `~/.mash`, is the person's
//! record of what they and their agents did with Mash, so only the program
//! they run writes it: `mash`, which claims it once as it starts, for its
//! commands and for `mash mcp` and `mash dash`. Any other process built on
//! this library, a test above all, that falls back to the default
//! configuration records nothing and never opens that file: a test that
//! serves a dashboard or an MCP connection without naming a configuration
//! would otherwise write its calls into the developer's real log.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

static CLAIMED: AtomicBool = AtomicBool::new(false);

/// Let this process keep the usage log in Mash's own directory. The `mash`
/// program calls this before anything else; nothing else does.
pub fn claim_home_log() {
    CLAIMED.store(true, Ordering::Relaxed);
}

/// Whether this process may keep a usage log beside `path`, a configuration
/// or the log itself: anywhere but Mash's own directory, and there once the
/// process has claimed it.
pub(super) fn kept(path: &Path) -> bool {
    CLAIMED.load(Ordering::Relaxed) || !inside(path, crate::platform::mash_home().as_deref())
}

/// Whether `path` is a file directly in `home`, however either is spelled.
pub(super) fn inside(path: &Path, home: Option<&Path>) -> bool {
    let (Some(directory), Some(home)) = (path.parent(), home) else {
        return false;
    };
    directory == home
        || matches!(
            (directory.canonicalize(), home.canonicalize()),
            (Ok(directory), Ok(home)) if directory == home
        )
}
