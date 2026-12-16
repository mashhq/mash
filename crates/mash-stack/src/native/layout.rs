//! Where a service run without containers keeps its files, all under
//! `native` in the service's directory.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(in crate::core::stack) struct Layout {
    pub(super) root: PathBuf,
}

impl Layout {
    pub(in crate::core::stack) fn new(service: &Path) -> Self {
        Self {
            root: service.join("native"),
        }
    }

    /// Mash's models directory beside the service's: `~/.mash/models` for
    /// the service in `~/.mash/service`.
    pub(in crate::core::stack) fn models(&self) -> PathBuf {
        self.root
            .parent()
            .and_then(Path::parent)
            .map_or_else(|| PathBuf::from("models"), |home| home.join("models"))
    }

    /// The pinned programs, one directory for each name and version.
    pub(in crate::core::stack) fn programs(&self) -> PathBuf {
        self.root.join("programs")
    }

    /// The history, the search index and the server's own state.
    pub(in crate::core::stack) fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    pub(super) fn postgres(&self) -> PathBuf {
        self.data().join("postgres")
    }

    pub(super) fn qdrant(&self) -> PathBuf {
        self.data().join("qdrant")
    }

    pub(super) fn server(&self) -> PathBuf {
        self.data().join("server")
    }

    /// The Insights runtime's saved reports and compiled cache.
    pub(super) fn insights_data(&self) -> PathBuf {
        self.data().join("insights")
    }

    /// The Insights runtime as installed: its environment, the package
    /// source it was built from and the record of what is installed.
    pub(super) fn insights(&self) -> PathBuf {
        self.root.join("insights")
    }

    pub(in crate::core::stack) fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub(super) fn log(&self, name: &str) -> PathBuf {
        self.logs().join(format!("{name}.log"))
    }

    /// Held by the owner for as long as it runs.
    pub(super) fn lock(&self) -> PathBuf {
        self.root.join("owner.lock")
    }

    /// What the owner last said about itself and its programs.
    pub(super) fn state(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub(super) fn server_config(&self) -> PathBuf {
        self.root.join("server.toml")
    }

    /// The search settings the server was last started with.
    pub(super) fn search_applied(&self) -> PathBuf {
        self.server().join("search.applied")
    }

    /// Create the directories, each private to this user.
    pub(super) fn create(&self) -> std::io::Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        crate::platform::private_directory(&mut builder);
        for directory in [
            self.programs(),
            self.qdrant(),
            self.server(),
            self.insights_data(),
            self.logs(),
        ] {
            builder.create(directory)?;
        }
        Ok(())
    }
}
