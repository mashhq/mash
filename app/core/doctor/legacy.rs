//! The index Mash 0.3 and earlier kept on this computer. Later releases keep
//! history in the Mash service and never read that file, so an upgrade that
//! stops at installing the new program leaves the chats and memory in it
//! behind. Nothing here opens or changes the file.
use super::{Check, Finding, State};
use std::path::Path;

const GUIDE: &str = "https://ragabond.ai/upgrades/#upgrade-from-mash-03";

/// A finding when `home` (Mash's own directory) still holds that index.
pub(super) fn index(home: &Path) -> Option<Finding> {
    let path = home.join("mash.sqlite3");
    path.is_file().then(|| {
        Finding::found(
            Check::Index,
            State::Warning,
            format!(
                "An index from Mash 0.3 or earlier is at {}. This version keeps history in the Mash service and does not read it.",
                path.display()
            ),
        )
        .cause("Chats whose agent files are gone, forgotten chats and saved memory exist only in that index until it is imported.")
        .repair(format!(
            "Convert and import it once: {GUIDE}. Delete the file afterwards, or now if you do not need what it holds."
        ))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn doctor_names_an_index_left_by_mash_0_3_and_how_to_import_it() {
        let home = tempfile::tempdir().unwrap();
        assert!(super::index(home.path()).is_none());
        std::fs::write(home.path().join("mash.sqlite3"), b"").unwrap();
        let finding = super::index(home.path()).unwrap();
        assert_eq!(finding.state, super::State::Warning);
        assert!(finding.summary.contains("mash.sqlite3"));
        assert!(finding.repair.unwrap().contains("upgrade-from-mash-03"));
    }
}
