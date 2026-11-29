//! Where each agent keeps its user settings on this machine.
use std::path::PathBuf;

#[derive(Clone)]
pub(super) struct Environment {
    pub(super) home: PathBuf,
    pub(super) codex: PathBuf,
    pub(super) claude: PathBuf,
    pub(super) copilot: PathBuf,
    /// `OpenCode`'s global config directory.
    pub(super) opencode: PathBuf,
    /// The plugin folder Mash writes for `OpenCode`.
    pub(super) bundle: PathBuf,
    pub(super) cwd: PathBuf,
    pub(super) path: std::ffi::OsString,
}

impl Environment {
    pub(super) fn discover() -> Option<Self> {
        let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
        Some(Self {
            codex: std::env::var_os("CODEX_HOME")
                .map_or_else(|| home.join(".codex"), PathBuf::from),
            claude: std::env::var_os("CLAUDE_CONFIG_DIR")
                .map_or_else(|| home.join(".claude"), PathBuf::from),
            copilot: std::env::var_os("COPILOT_HOME")
                .map_or_else(|| home.join(".copilot"), PathBuf::from),
            opencode: std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(".config"))
                .join("opencode"),
            bundle: crate::core::setup::bundle::opencode_directory()
                .unwrap_or_else(|| home.join(".mash/plugin/opencode")),
            home,
            cwd: std::env::current_dir().ok()?,
            path: std::env::var_os("PATH").unwrap_or_default(),
        })
    }
}
